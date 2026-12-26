#!/usr/bin/env python3
"""Matched 0124-vs-0125 native flush pair; no host-quiet/PSI execution gate."""
from __future__ import annotations
import hashlib
import importlib.util
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path('/home/masis/src/zvec-grep-perf-open-20261220')
REC = Path(os.environ['NATIVE_WRITE_0143_REC'])
SCR = Path(os.environ['NATIVE_WRITE_0143_SCR'])
PAIR_ID = os.environ['NATIVE_WRITE_0143_PAIR_ID']
ORDER = os.environ['NATIVE_WRITE_0143_ORDER'].split(',')
HELPER_PATH = ROOT / '.research/bottleneck-core-optimization/receipts/0128-production-config-rootcause-20261225/run-mcp-attribution.py'
GENERATOR = ROOT / '.research/bottleneck-core-optimization/receipts/0128-production-config-rootcause-20261225/generate-large-workspace.py'
BIN = ROOT / '.tmp/build/cargo-target/release/zg'
SDK_BASELINE = ROOT / '.tmp/build/round73-native-0124-ubuntu20-sdk'
SDK_CANDIDATE = ROOT / '.tmp/build/round74-native-0125-ubuntu20-sdk'
SDK_BY_SIDE = {'baseline-0124': SDK_BASELINE, 'candidate-0125': SDK_CANDIDATE}
SDK_HASHES = {
    'baseline-0124': '43af095885fe0c8a85e47211651d68d0ab7b651960f0718483687fe4ccaefe31',
    'candidate-0125': 'db7eb58fb704ac221d0745b11c749fe7687b436f9cf734b01274b7dda2969e11',
}
RUNTIME_COMPAT = ROOT / '.tmp/native-write-0123-runtime-compat'
MODEL_SRC = Path('/home/masis/.zvec-grep-dogfood/models/model2vec')
MODEL = 'local/potion-code-16m-v2'

spec = importlib.util.spec_from_file_location('mcp_attribution_helper_0143', HELPER_PATH)
helper = importlib.util.module_from_spec(spec)
assert spec and spec.loader
spec.loader.exec_module(helper)
helper.REC, helper.SCR, helper.BIN = REC, SCR, BIN
helper.SDK = SDK_BASELINE
helper.SMALL_MODEL_SRC = MODEL_SRC
helper.MODEL2VEC = MODEL
base_env_for = helper.env_for

def env_for(home, profile, resource):
    env = base_env_for(home, profile, resource)
    sdk = helper.SDK
    env['ZVEC_LIB_DIR'] = str(sdk)
    env['LD_LIBRARY_PATH'] = os.pathsep.join((str(sdk), str(RUNTIME_COMPAT)))
    env['TMPDIR'] = '/home/masis/.cache/zvec-grep/mission-0143-tmp'
    return env

helper.env_for = env_for
for key in list(os.environ):
    if key.startswith(('ZVEC_RESEARCH_', 'ZG_RESEARCH_', 'ZG_PROFILE_')):
        os.environ.pop(key, None)
os.environ['M4_NATIVE_WRITE_PROFILE'] = '1'
os.environ['M4_NATIVE_FLUSH_TIMELINE'] = '1'


def sha(path: Path) -> str:
    h = hashlib.sha256()
    with path.open('rb') as f:
        for block in iter(lambda: f.read(1024 * 1024), b''):
            h.update(block)
    return h.hexdigest()


def mapped_sdk(pid: int) -> list[str]:
    text = Path(f'/proc/{pid}/maps').read_text(errors='replace')
    return [line for line in text.splitlines() if 'libzvec_c_api.so' in line]


def host_state(side: str, phase: str) -> None:
    ps = subprocess.run(
        ['ps', '-eo', 'pid,ppid,stat,etimes,pcpu,pmem,rss,comm,args', '--sort=-pcpu'],
        check=True, text=True, capture_output=True,
    ).stdout.splitlines()
    mem = {}
    for line in Path('/proc/meminfo').read_text().splitlines():
        if line.startswith(('MemTotal:', 'MemAvailable:', 'SwapTotal:', 'SwapFree:')):
            key, value = line.split(':', 1)
            mem[key] = value.strip()
    payload = {
        'side': side, 'phase': phase, 'time_unix': __import__('time').time(),
        'loadavg': Path('/proc/loadavg').read_text().strip(),
        'pressure': {k: Path(f'/proc/pressure/{k}').read_text().strip() for k in ('cpu', 'io', 'memory')},
        'meminfo': mem, 'top_processes': ps[:31],
    }
    (REC / f'{side}.host-{phase}.json').write_text(json.dumps(payload, indent=2) + '\n')


def parse_profile(log: Path) -> dict:
    lines = log.read_text(errors='replace').splitlines() if log.exists() else []
    raw = [line for line in lines if 'NATIVE_WRITE_PROFILE ' in line or 'NATIVE_PROFILE event=' in line]
    stages = {}
    for line in raw:
        if 'NATIVE_WRITE_PROFILE stage=' not in line:
            continue
        fields = dict(item.split('=', 1) for item in line.split() if '=' in item)
        stage = fields['stage']
        stages[stage] = {k: int(fields[k]) for k in ('calls', 'wall_ns', 'thread_cpu_ns') if k in fields}
    flush = {}
    for name in ('id_map', 'inverted_indexers'):
        rows = []
        for line in raw:
            if 'event=segment_flush_stage' not in line or f'stage={name} ' not in line:
                continue
            fields = dict(item.split('=', 1) for item in line.split() if '=' in item)
            rows.append(fields)
        flush[name] = {
            'calls': len(rows),
            'wall_ns': sum(int(row.get('wall_ns', 0)) for row in rows),
            'thread_cpu_ns': sum(int(row.get('thread_cpu_ns', 0)) for row in rows),
        }
    return {'profile_lines': raw, 'stages': stages, 'segment_flush_stages': flush}


def resource_events(profile: str) -> tuple[Path, list[dict]]:
    path = REC / 'profiles' / f'{profile}-index-resources.jsonl'
    rows = [json.loads(line) for line in path.read_text().splitlines() if line.strip()] if path.exists() else []
    return path, rows


def model_copy(home: Path, model_manifest: dict, label: str) -> None:
    target = home / 'models' / 'model2vec'
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copytree(MODEL_SRC, target)
    copied = helper.manifest(target)
    if copied['sha256'] != model_manifest['sha256']:
        raise RuntimeError(f'{label}: scratch model copy differs from installed source')
    (REC / f'{label}.model-copy-manifest.json').write_text(json.dumps(copied, indent=2) + '\n')


def run_once(side: str, root: Path, op: str, model_manifest: dict) -> dict:
    sdk = SDK_BY_SIDE[side]
    label = f'0143-{PAIR_ID}-{side}-{op}'
    home = SCR / f'app-home-{side}-{op}'
    model_copy(home, model_manifest, label)
    helper.SDK = sdk
    client = None
    try:
        client = helper.Client(home, label)
        maps = mapped_sdk(client.daemon_pid)
        if not any(str(sdk) in line for line in maps):
            raise RuntimeError(f'{label} loaded wrong SDK: {maps}')
        (REC / f'{label}.runtime-maps.txt').write_text('\n'.join(maps) + '\n')
        host_state(side, f'before-{op}')
        result = client.index(root, MODEL, label)
        host_state(side, f'after-{op}')
    finally:
        if client is not None:
            client.close()
        helper.stop_server(home)
    bootstrap = home / 'daemon' / 'bootstrap.log'
    if not bootstrap.exists():
        raise RuntimeError(f'{label}: missing daemon bootstrap log')
    shutil.copy2(bootstrap, REC / f'{label}.bootstrap.log')
    profile = parse_profile(bootstrap)
    (REC / f'{label}.native-profile.json').write_text(json.dumps(profile, indent=2) + '\n')
    resource_path, events = resource_events(label)
    if not events:
        raise RuntimeError(f'{label}: missing index resource events at {resource_path}')
    shutil.copy2(resource_path, REC / f'{label}.index-resources.jsonl')
    opened = [event for event in events if event.get('event') == 'storage_opened']
    if len(opened) != 1:
        raise RuntimeError(f'{label}: expected one storage_opened event, got {opened}')
    return {
        'result': result['result'], 'mcp_wall_seconds': result['mcp_wall_seconds'],
        'process_delta': result['process_delta'], 'profile': profile['stages'],
        'segment_flush_stages': profile['segment_flush_stages'],
        'storage_opened': opened[0], 'resource_profile_path': str(resource_path),
        'sdk_path': str(sdk), 'sdk_sha256': sha(sdk / 'libzvec_c_api.so'),
        'binary_path': str(BIN), 'binary_sha256': sha(BIN),
    }


def main() -> None:
    if not REC.is_absolute() or not SCR.is_absolute():
        raise SystemExit('receipt and scratch paths must be absolute for resource-profile attribution')
    if SCR.exists():
        raise SystemExit(f'refusing to reuse scratch root: {SCR}')
    if REC.exists() and any(REC.iterdir()):
        raise SystemExit(f'refusing to reuse receipt pair directory: {REC}')
    if not MODEL_SRC.is_dir() or not BIN.is_file():
        raise SystemExit('production model or exact release binary is missing')
    if set(ORDER) != set(SDK_BY_SIDE) or len(ORDER) != 2:
        raise SystemExit(f'invalid order: {ORDER}')
    for side, sdk in SDK_BY_SIDE.items():
        if not (sdk / 'libzvec_c_api.so').is_file() or sha(sdk / 'libzvec_c_api.so') != SDK_HASHES[side]:
            raise SystemExit(f'{side}: SDK identity mismatch at {sdk}')
    SCR.mkdir(parents=True)
    REC.mkdir(parents=True, exist_ok=True)
    (REC / 'profiles').mkdir(parents=True, exist_ok=True)
    source = SCR / 'source-template'
    generated = subprocess.run([sys.executable, str(GENERATOR), str(source), '4300'], cwd=ROOT,
                               check=True, capture_output=True, text=True)
    manifest = helper.manifest(source)
    model_manifest = helper.manifest(MODEL_SRC)
    if manifest['file_count'] != 4307:
        raise RuntimeError(f'unexpected generated source size: {manifest}')
    (REC / 'source-manifest.json').write_text(json.dumps(manifest, indent=2) + '\n')
    (REC / 'model-source-manifest.json').write_text(json.dumps(model_manifest, indent=2) + '\n')
    (REC / 'generator.out').write_text(generated.stdout + generated.stderr)
    roots = {}
    for side in SDK_BY_SIDE:
        root = SCR / f'workspace-{side}'
        shutil.copytree(source, root)
        roots[side] = root
        if helper.manifest(root)['sha256'] != manifest['sha256']:
            raise RuntimeError(f'synthetic source copy differs for {side}')
    binary_hash = sha(BIN)
    config = {
        'purpose': 'counterbalanced native-only comparison of default-CF flush-once (0125) vs duplicate default-CF flush (0124), plus restart/subsequent-write diagnostics; not clean-host E2E acceptance',
        'order': ORDER, 'pair_id': PAIR_ID,
        'operations_per_sdk': ['initial index', 'graceful daemon stop', 'one synthetic file add after restart'],
        'source_file_count': manifest['file_count'], 'source_bytes': manifest['source_bytes'],
        'source_manifest_sha256': manifest['sha256'],
        'same_release_binary': {'path': str(BIN), 'sha256': binary_hash},
        'native_sdks': {side: {'path': str(sdk), 'sha256': SDK_HASHES[side], 'stamp': (sdk / '.stamp').read_text().strip()} for side, sdk in SDK_BY_SIDE.items()},
        'model': MODEL, 'device': 'cpu', 'model_source': str(MODEL_SRC),
        'model_tree_file_count': model_manifest['file_count'], 'model_tree_bytes': model_manifest['source_bytes'],
        'model_tree_sha256': model_manifest['sha256'],
        'runtime_compat': {'path': str(RUNTIME_COMPAT / 'libcrypto.so.1.1'), 'sha256': sha(RUNTIME_COMPAT / 'libcrypto.so.1.1')},
        'host_psi_and_load': 'recorded before/after each operation; no execution gate',
        'canonical_data_or_index_copied': False,
    }
    (REC / 'config.json').write_text(json.dumps(config, indent=2) + '\n')
    results = {}
    for side in ORDER:
        initial = run_once(side, roots[side], 'initial-large-4300', model_manifest)
        if initial['result'].get('files_added') != manifest['file_count'] or initial['result'].get('files_failed') != 0:
            raise RuntimeError(f'{side}: initial indexing failed: {initial["result"]}')
        if 'staging_id_preflight' not in initial['profile']:
            raise RuntimeError(f'{side}: missing staging_id_preflight profile')
        added = roots[side] / 'incremental-diagnostic-0143.md'
        added.write_text('# Incremental diagnostic 0143\n\nSynthetic restart-follow-up record for native flush validation.\n')
        post_manifest = helper.manifest(roots[side])
        (REC / f'{side}.post-add-source-manifest.json').write_text(json.dumps(post_manifest, indent=2) + '\n')
        incremental = run_once(side, roots[side], 'incremental-add-after-restart', model_manifest)
        if incremental['result'].get('files_added') != 1 or incremental['result'].get('files_failed') != 0:
            raise RuntimeError(f'{side}: restart add failed: {incremental["result"]}')
        if incremental['result'].get('files_unchanged') != manifest['file_count']:
            raise RuntimeError(f'{side}: unchanged-file accounting changed: {incremental["result"]}')
        results[side] = {'initial': initial, 'incremental_after_restart': incremental}
    (REC / 'results.json').write_text(json.dumps(results, indent=2) + '\n')
    c, b = results['candidate-0125']['initial'], results['baseline-0124']['initial']
    if c['profile']['staging_id_preflight']['calls'] != b['profile']['staging_id_preflight']['calls']:
        raise RuntimeError('baseline/candidate preflight call counts differ')
    stages = {}
    for name in ('id_map', 'inverted_indexers'):
        cs, bs = c['segment_flush_stages'][name], b['segment_flush_stages'][name]
        stages[name] = {
            'candidate': cs, 'baseline': bs,
            'delta_wall_ns_candidate_minus_baseline': cs['wall_ns'] - bs['wall_ns'],
            'delta_thread_cpu_ns_candidate_minus_baseline': cs['thread_cpu_ns'] - bs['thread_cpu_ns'],
            'calls_equal': cs['calls'] == bs['calls'],
        }
    summary = {
        'pair_id': PAIR_ID, 'order': ORDER, 'same_rust_binary_sha256': binary_hash,
        'candidate_sdk_sha256': c['sdk_sha256'], 'baseline_sdk_sha256': b['sdk_sha256'],
        'candidate_initial_mcp_wall_seconds': c['mcp_wall_seconds'],
        'baseline_initial_mcp_wall_seconds': b['mcp_wall_seconds'],
        'mcp_wall_delta_seconds_candidate_minus_baseline': c['mcp_wall_seconds'] - b['mcp_wall_seconds'],
        'native_flush_stages': stages,
        'candidate_preflight': c['profile']['staging_id_preflight'],
        'baseline_preflight': b['profile']['staging_id_preflight'],
        'incremental_after_restart_mcp_seconds': {
            'candidate': results['candidate-0125']['incremental_after_restart']['mcp_wall_seconds'],
            'baseline': results['baseline-0124']['incremental_after_restart']['mcp_wall_seconds'],
        },
        'claim': 'one counterbalanced native-only pair; internal flush stages are causal indicators, while host-sensitive wall times are diagnostic, not standalone clean E2E qualification',
    }
    (REC / 'component-comparison.json').write_text(json.dumps(summary, indent=2) + '\n')
    print(json.dumps(summary, indent=2))

if __name__ == '__main__':
    main()
