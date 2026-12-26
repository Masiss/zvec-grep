#!/usr/bin/env python3
"""Aggregate paired 0122/0123 component profiles; no E2E acceptance inference."""
from __future__ import annotations
import json
from pathlib import Path

R = Path(__file__).resolve().parent
pairs = []
for name in ('.', 'pair2'):
    root = R if name == '.' else R / name
    cfg = json.loads((root / 'config.json').read_text())
    raw = json.loads((root / 'results.json').read_text())
    sides = {}
    for side in ('baseline-0122', 'candidate-0123'):
        initial = raw[side]['initial']
        add = raw[side]['incremental_after_restart']
        timing = {row['name']: row['duration_micros'] for row in initial['result']['timings']}
        sides[side] = {
            'initial_mcp_wall_seconds': initial['mcp_wall_seconds'],
            'staging_id_preflight': initial['profile']['staging_id_preflight'],
            'initial_index_stages_us': {key: timing.get(key, 0) for key in (
                'index_commit', 'index_streaming', 'index_optimize',
                'index_flush_fragments', 'index_flush_scalars',
                'index_forced_seal_fragments', 'index_forced_seal_scalars')},
            'initial_storage_open_event_us': initial['storage_opened'].get('elapsed_us'),
            'initial_storage_open_detail_us': initial['storage_opened'].get('details', {}).get('elapsed_us'),
            'incremental_mcp_wall_seconds': add['mcp_wall_seconds'],
            'incremental_files_added': add['result'].get('files_added'),
            'incremental_files_unchanged': add['result'].get('files_unchanged'),
            'incremental_files_failed': add['result'].get('files_failed'),
            'incremental_staging_id_preflight': add['profile'].get('staging_id_preflight'),
            'incremental_storage_open_event_us': add['storage_opened'].get('elapsed_us'),
            'incremental_storage_open_detail_us': add['storage_opened'].get('details', {}).get('elapsed_us'),
            'sdk_sha256': initial.get('sdk_sha256'),
        }
    a = sides['candidate-0123']['staging_id_preflight']
    b = sides['baseline-0122']['staging_id_preflight']
    pairs.append({
        'receipt_subdir': name,
        'order': cfg['order'],
        'source_manifest_sha256': cfg['source_manifest_sha256'],
        'source_file_count': cfg['source_file_count'],
        'sides': sides,
        'candidate_minus_baseline_preflight_wall_ns': a['wall_ns'] - b['wall_ns'],
        'candidate_minus_baseline_preflight_cpu_ns': a['thread_cpu_ns'] - b['thread_cpu_ns'],
        'preflight_wall_reduction_percent': 100 * (1 - a['wall_ns'] / b['wall_ns']),
        'preflight_cpu_reduction_percent': 100 * (1 - a['thread_cpu_ns'] / b['thread_cpu_ns']),
        'calls_equal': a['calls'] == b['calls'],
    })

cand_wall = [p['sides']['candidate-0123']['staging_id_preflight']['wall_ns'] for p in pairs]
base_wall = [p['sides']['baseline-0122']['staging_id_preflight']['wall_ns'] for p in pairs]
cand_cpu = [p['sides']['candidate-0123']['staging_id_preflight']['thread_cpu_ns'] for p in pairs]
base_cpu = [p['sides']['baseline-0122']['staging_id_preflight']['thread_cpu_ns'] for p in pairs]
mean = lambda xs: sum(xs) / len(xs)
summary = {
    'pairs': pairs,
    'aggregate': {
        'candidate_mean_preflight_wall_ms': mean(cand_wall) / 1e6,
        'baseline_mean_preflight_wall_ms': mean(base_wall) / 1e6,
        'mean_preflight_wall_saved_ms': (mean(base_wall) - mean(cand_wall)) / 1e6,
        'mean_preflight_wall_reduction_percent': 100 * (1 - mean(cand_wall) / mean(base_wall)),
        'candidate_mean_preflight_thread_cpu_ms': mean(cand_cpu) / 1e6,
        'baseline_mean_preflight_thread_cpu_ms': mean(base_cpu) / 1e6,
        'mean_preflight_thread_cpu_saved_ms': (mean(base_cpu) - mean(cand_cpu)) / 1e6,
        'mean_preflight_thread_cpu_reduction_percent': 100 * (1 - mean(cand_cpu) / mean(base_cpu)),
        'preflight_call_counts': [p['sides']['candidate-0123']['staging_id_preflight']['calls'] for p in pairs],
    },
    'interpretation': 'Component-only diagnostic. Candidate omits RocksDB read probes on a known-empty fresh IDMap while retaining pending-overlay checks. Whole-operation timings are observed but are not clean E2E acceptance evidence.',
}
(R / 'aggregate-comparison.json').write_text(json.dumps(summary, indent=2) + '\n')
print(json.dumps(summary['aggregate'], indent=2))
