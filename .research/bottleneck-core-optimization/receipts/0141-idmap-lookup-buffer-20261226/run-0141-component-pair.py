#!/usr/bin/env python3
"""Matched 0123/0124 native preflight + restart/write diagnostic (not E2E acceptance)."""
from __future__ import annotations
import hashlib, importlib.util, json, os, shutil, subprocess, sys, time
from pathlib import Path

ROOT = Path('/home/masis/src/zvec-grep-perf-open-20261220')
REC = Path(os.environ.get(
    'NATIVE_WRITE_0141_REC',
    str(ROOT / '.research/bottleneck-core-optimization/receipts/0141-idmap-lookup-buffer-20261226'),
))
SCR = Path(os.environ.get('NATIVE_WRITE_0141_SCR', str(ROOT / '.tmp/native-write-0124-component-pair')))
ORDER = os.environ.get('NATIVE_WRITE_0141_ORDER', 'candidate-0124,baseline-0123').split(',')
HELPER_PATH = ROOT / '.research/bottleneck-core-optimization/receipts/0128-production-config-rootcause-20261225/run-mcp-attribution.py'
GENERATOR = ROOT / '.research/bottleneck-core-optimization/receipts/0128-production-config-rootcause-20261225/generate-large-workspace.py'
BIN = ROOT / '.tmp/build/cargo-target/release/zg'
SDK_0123 = ROOT / '.tmp/build/round70-native-0123-sdk'
SDK_0124 = ROOT / '.tmp/build/round71-native-0124-sdk'
RUNTIME_COMPAT = ROOT / '.tmp/native-write-0123-runtime-compat'
MODEL_SRC = Path('/home/masis/.zvec-grep-dogfood/models/model2vec')
MODEL = 'local/potion-code-16m-v2'

spec = importlib.util.spec_from_file_location('mcp_attribution_helper', HELPER_PATH)
helper = importlib.util.module_from_spec(spec)
assert spec and spec.loader
spec.loader.exec_module(helper)
helper.REC, helper.SCR, helper.BIN = REC, SCR, BIN
helper.SDK = SDK_0123
helper.SMALL_MODEL_SRC = MODEL_SRC
helper.MODEL2VEC = MODEL
base_env_for = helper.env_for
def env_for(home, profile, resource):
    env = base_env_for(home, profile, resource)
    env['ZVEC_LIB_DIR'] = str(helper.SDK)
    # Candidate was built in the pinned Ubuntu 20.04 image and needs its OpenSSL 1.1 runtime.
    # Keep the candidate SDK ahead of Cargo/old SDK paths so the mapped library is unambiguous.
    env['LD_LIBRARY_PATH'] = os.pathsep.join((str(helper.SDK), str(RUNTIME_COMPAT)))
    return env
helper.env_for = env_for

# Explicit attribution switches. Host PSI/process state is recorded, never gated.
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
        'side': side, 'phase': phase, 'time_unix': time.time(),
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
    return {'profile_lines': raw, 'stages': stages}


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


def run_once(side: str, sdk: Path, root: Path, op: str, model_manifest: dict) -> dict:
    label = f'0141-{side}-{op}'
    home = SCR / f'app-home-{side}-{op}'
    model_copy(home, model_manifest, label)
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
        'storage_opened': opened[0], 'resource_profile_path': str(resource_path),
        'sdk_sha256': sha(sdk / 'libzvec_c_api.so'),
    }


def main() -> None:
    if SCR.exists():
        raise SystemExit(f'refusing to reuse scratch root: {SCR}')
    if not MODEL_SRC.is_dir() or not BIN.is_file():
        raise SystemExit('local production model or release binary is missing')
    for sdk in (SDK_0123, SDK_0124):
        if not (sdk / 'libzvec_c_api.so').is_file() or not (sdk / '.stamp').is_file():
            raise SystemExit(f'missing stamped SDK: {sdk}')
    baseline_hash = sha(SDK_0123 / 'libzvec_c_api.so')
    if baseline_hash != '4404788131a018ed302c8c431366ac77b81e8020a95661006bd1dd28f80c5fc9':
        raise SystemExit('0123 baseline SDK identity differs from its prior verified receipt')
    candidate_hash = sha(SDK_0124 / 'libzvec_c_api.so')
    if candidate_hash != '49c382f09a81b04300569d7f1d33c9b4e98bccdc47a9ac19325cebdd4e24d7fd':
        raise SystemExit('0124 candidate SDK identity differs from its targeted relink receipt')

    if set(ORDER) != {'candidate-0124', 'baseline-0123'} or len(ORDER) != 2:
        raise SystemExit(f'invalid order {ORDER}')
    SCR.mkdir(parents=True)
    REC.mkdir(parents=True, exist_ok=True)
    (REC / 'profiles').mkdir(parents=True, exist_ok=True)
    source = SCR / 'source-template'
    generated = subprocess.run([sys.executable, str(GENERATOR), str(source), '4300'], cwd=ROOT,
                               check=True, capture_output=True, text=True)
    manifest = helper.manifest(source)
    model_manifest = helper.manifest(MODEL_SRC)
    (REC / 'source-manifest.json').write_text(json.dumps(manifest, indent=2) + '\n')
    (REC / 'model-source-manifest.json').write_text(json.dumps(model_manifest, indent=2) + '\n')
    (REC / 'generator.out').write_text(generated.stdout + generated.stderr)
    roots = {}
    for side in ('candidate-0124', 'baseline-0123'):
        root = SCR / f'workspace-{side}'
        shutil.copytree(source, root)
        roots[side] = root
        if helper.manifest(root)['sha256'] != manifest['sha256']:
            raise RuntimeError(f'synthetic source copy differs for {side}')

    config = {
        'purpose': 'matched staging_id_preflight profile plus process-restart/subsequent-write and storage-open diagnosis; not clean E2E acceptance',
        'order': ORDER,
        'operations_per_sdk': ['initial index', 'graceful daemon stop', 'one synthetic file add after restart'],
        'source_file_count': manifest['file_count'], 'source_bytes': manifest['source_bytes'],
        'source_manifest_sha256': manifest['sha256'],
        'binary': str(BIN), 'binary_sha256': sha(BIN),
        'model': MODEL, 'device': 'cpu', 'model_source': str(MODEL_SRC),
        'model_tree_file_count': model_manifest['file_count'],
        'model_tree_bytes': model_manifest['source_bytes'],
        'model_tree_sha256': model_manifest['sha256'],
        'sdks': {
            'baseline_0123': {'path': str(SDK_0123), 'sha256': baseline_hash,
                              'stamp': (SDK_0123 / '.stamp').read_text().strip()},
            'candidate_0124': {'path': str(SDK_0124), 'sha256': sha(SDK_0124 / 'libzvec_c_api.so'),
                               'stamp': (SDK_0124 / '.stamp').read_text().strip()},
        },
        'runtime_compat': {'path': str(RUNTIME_COMPAT / 'libcrypto.so.1.1'),
                           'sha256': sha(RUNTIME_COMPAT / 'libcrypto.so.1.1'),
                           'source_image': (RUNTIME_COMPAT / 'source.txt').read_text()},
        'quiet_window_gate': False,
        'canonical_data_or_index_copied': False,
    }
    (REC / 'config.json').write_text(json.dumps(config, indent=2) + '\n')

    results = {}
    for side in ORDER:
        sdk = SDK_0124 if side == 'candidate-0124' else SDK_0123
        helper.SDK = sdk
        initial = run_once(side, sdk, roots[side], 'initial-large-4300', model_manifest)
        if initial['result'].get('files_added') != manifest['file_count'] or initial['result'].get('files_failed') != 0:
            raise RuntimeError(f'{side}: initial indexing did not process every synthetic source: {initial["result"]}')
        if 'staging_id_preflight' not in initial['profile']:
            raise RuntimeError(f'{side}: missing staging_id_preflight in native profile')

        added = roots[side] / 'incremental-diagnostic-0141.md'
        added.write_text(
            '# Incremental diagnostic 0141\n\n'
            'This synthetic record verifies the subsequent write after a clean daemon restart.\n'
            'Its contents are generated for this receipt and do not come from user or canonical data.\n'
        )
        add_manifest = helper.manifest(roots[side])
        (REC / f'{side}.post-add-source-manifest.json').write_text(json.dumps(add_manifest, indent=2) + '\n')
        incremental = run_once(side, sdk, roots[side], 'incremental-add-after-restart', model_manifest)
        if incremental['result'].get('files_added') != 1 or incremental['result'].get('files_failed') != 0:
            raise RuntimeError(f'{side}: restart add did not index exactly one new file: {incremental["result"]}')
        if incremental['result'].get('files_unchanged') != manifest['file_count']:
            raise RuntimeError(f'{side}: restart add changed unchanged-file accounting: {incremental["result"]}')
        results[side] = {'initial': initial, 'incremental_after_restart': incremental}

    (REC / 'results.json').write_text(json.dumps(results, indent=2) + '\n')
    a = results['candidate-0124']['initial']['profile']['staging_id_preflight']
    b = results['baseline-0123']['initial']['profile']['staging_id_preflight']
    summary = {
        'candidate_preflight': a, 'baseline_preflight': b,
        'wall_delta_ns_candidate_minus_baseline': a['wall_ns'] - b['wall_ns'],
        'thread_cpu_delta_ns_candidate_minus_baseline': a['thread_cpu_ns'] - b['thread_cpu_ns'],
        'calls_equal': a['calls'] == b['calls'],
        'candidate_initial_storage_open_elapsed_us': results['candidate-0124']['initial']['storage_opened'].get('elapsed_us'),
        'baseline_initial_storage_open_elapsed_us': results['baseline-0123']['initial']['storage_opened'].get('elapsed_us'),
        'candidate_incremental_storage_open_elapsed_us': results['candidate-0124']['incremental_after_restart']['storage_opened'].get('elapsed_us'),
        'baseline_incremental_storage_open_elapsed_us': results['baseline-0123']['incremental_after_restart']['storage_opened'].get('elapsed_us'),
        'claim': 'single paired component and restart/write diagnostic; not a clean end-to-end latency claim',
    }
    if not summary['calls_equal']:
        raise RuntimeError(f'preflight call counts differ: {summary}')
    (REC / 'component-comparison.json').write_text(json.dumps(summary, indent=2) + '\n')
    print(json.dumps(summary, indent=2))

if __name__ == '__main__':
    main()
