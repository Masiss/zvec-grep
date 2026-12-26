#!/usr/bin/env python3
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent
SIDES = ('candidate-cached-accounting', 'baseline-recompute')
PAIRS = ('pair1', 'pair2')
all_runs = {}
for pair in PAIRS:
    root = ROOT / pair
    results = json.loads((root / 'results.json').read_text())
    cfg = json.loads((root / 'config.json').read_text())
    if cfg['pair_id'] != pair:
        raise SystemExit(f'{pair}: pair id mismatch')
    if cfg['source_file_count'] != 4307:
        raise SystemExit(f'{pair}: source size mismatch')
    if cfg['shared_native_sdk']['sha256'] != '49c382f09a81b04300569d7f1d33c9b4e98bccdc47a9ac19325cebdd4e24d7fd':
        raise SystemExit(f'{pair}: native SDK mismatch')
    for side in SIDES:
        run = results[side]
        initial = run['initial']
        incremental = run['incremental_after_restart']
        if initial['result'].get('files_added') != 4307 or initial['result'].get('files_failed') != 0:
            raise SystemExit(f'{pair}/{side}: initial indexing result mismatch')
        if incremental['result'].get('files_added') != 1 or incremental['result'].get('files_unchanged') != 4307 or incremental['result'].get('files_failed') != 0:
            raise SystemExit(f'{pair}/{side}: post-restart incremental result mismatch')
        if initial['sdk_sha256'] != cfg['shared_native_sdk']['sha256'] or incremental['sdk_sha256'] != cfg['shared_native_sdk']['sha256']:
            raise SystemExit(f'{pair}/{side}: reported SDK mismatch')
        expected_binary = cfg['binaries'][side]['sha256']
        if initial['binary_sha256'] != expected_binary or incremental['binary_sha256'] != expected_binary:
            raise SystemExit(f'{pair}/{side}: reported binary mismatch')
    if results['candidate-cached-accounting']['initial']['profile']['staging_id_preflight']['calls'] != results['baseline-recompute']['initial']['profile']['staging_id_preflight']['calls']:
        raise SystemExit(f'{pair}: native preflight call count mismatch')
    all_runs[pair] = results

# Profile-level batch counts prove both binaries executed the same fresh-build workload.
flush = {}
for pair in PAIRS:
    flush[pair] = {}
    for side in SIDES:
        path = ROOT / pair / f'0142-{pair}-{side}-initial-large-4300.index-resources.jsonl'
        events = [json.loads(line) for line in path.read_text().splitlines() if line.strip()]
        starts = [e['details'] for e in events if e.get('event') == 'bulk_commit_start']
        flush[pair][side] = {
            'flushes': len(starts),
            'files': sum(e.get('files', 0) for e in starts),
            'native_rows': sum(e.get('native_rows', 0) for e in starts),
            'reasons': {reason: sum(e.get('reason') == reason for e in starts) for reason in sorted({e.get('reason') for e in starts})},
        }
        if flush[pair][side]['files'] != 4307:
            raise SystemExit(f'{pair}/{side}: expected 4307 native committed file records, got {flush[pair][side]}')
    if flush[pair][SIDES[0]] != flush[pair][SIDES[1]]:
        raise SystemExit(f'{pair}: bulk flush shape differs: {flush[pair]}')

# Pair deltas, candidate minus baseline.
deltas = {}
for pair in PAIRS:
    c = all_runs[pair]['candidate-cached-accounting']['initial']
    b = all_runs[pair]['baseline-recompute']['initial']
    cproc, bproc = c['process_delta'], b['process_delta']
    deltas[pair] = {
        'order': json.loads((ROOT / pair / 'config.json').read_text())['order'],
        'mcp_wall_seconds': c['mcp_wall_seconds'] - b['mcp_wall_seconds'],
        'process_cpu_ticks': (cproc.get('cpu_user_ticks', 0) + cproc.get('cpu_sys_ticks', 0)) - (bproc.get('cpu_user_ticks', 0) + bproc.get('cpu_sys_ticks', 0)),
        'write_bytes': cproc.get('write_bytes', 0) - bproc.get('write_bytes', 0),
        'native_preflight_wall_ns': c['profile']['staging_id_preflight']['wall_ns'] - b['profile']['staging_id_preflight']['wall_ns'],
        'native_preflight_thread_cpu_ns': c['profile']['staging_id_preflight']['thread_cpu_ns'] - b['profile']['staging_id_preflight']['thread_cpu_ns'],
    }

result = {
    'workload': {'files': 4307, 'native_committed_file_records': 4307, 'native_rows_per_pair': flush['pair1']['candidate-cached-accounting']['native_rows'], 'bulk_flushes_per_run': flush['pair1']['candidate-cached-accounting']['flushes']},
    'flush_shapes': flush,
    'pair_deltas_candidate_minus_baseline': deltas,
    'mean_mcp_wall_delta_seconds': sum(d['mcp_wall_seconds'] for d in deltas.values()) / len(deltas),
    'mean_process_cpu_ticks_delta': sum(d['process_cpu_ticks'] for d in deltas.values()) / len(deltas),
    'latency_verdict': 'No causal end-to-end latency improvement demonstrated: AB and BA wall/process-CPU deltas change sign; the native preflight control also varies by order. This is expected to be a small Rust-side scan elimination under inference/native I/O workload.',
    'source_work_verdict': 'Release candidate removes one full row-count and payload-accounting traversal of every queued PendingFileCommit at flush; admission still performs one required traversal. Debug assertions intentionally recompute to verify the invariant in debug/test builds.',
    'durability_verdict': 'Both binaries indexed all 4307 generated files, then after daemon restart each added one file with 4307 unchanged and zero failed; exact full zg-engine suite separately passed with round71 SDK.',
}
(ROOT / 'analysis.json').write_text(json.dumps(result, indent=2) + '\n')
print(json.dumps(result, indent=2))
