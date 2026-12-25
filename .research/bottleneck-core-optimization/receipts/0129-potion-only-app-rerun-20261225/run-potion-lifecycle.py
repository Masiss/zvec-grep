#!/usr/bin/env python3
"""Fresh Potion-only application lifecycle benchmark on generated scratch data."""
import hashlib
import importlib.util
import json
import os
import pathlib
import subprocess
import sys
import time

sys.dont_write_bytecode = True
R = pathlib.Path('/home/masis/src/zvec-grep-perf-open-20261220')
REC = R / '.research/bottleneck-core-optimization/receipts/0129-potion-only-app-rerun-20261225'
SCR = REC / 'scratch'
HELPER = R / '.research/bottleneck-core-optimization/receipts/0128-production-config-rootcause-20261225/run-mcp-attribution.py'
GENERATOR = R / '.research/bottleneck-core-optimization/receipts/0127-application-level-lifecycle-20261225/generate-workspace.py'
MODEL_SOURCE = pathlib.Path('/home/masis/.zvec-grep-dogfood/models/model2vec')
MODEL = 'local/potion-code-16m-v2'
LABEL = 'potion-rerun-127'
ROOT = SCR / 'workspace-potion'
HOME = SCR / 'apphome-potion'

spec = importlib.util.spec_from_file_location('zg_appperf_helper', HELPER)
helper = importlib.util.module_from_spec(spec)
spec.loader.exec_module(helper)
helper.REC = REC
helper.SCR = SCR
helper.SMALL_MODEL_SRC = MODEL_SOURCE
helper.MODEL2VEC = MODEL
helper.GEMMA_SRC = None
helper.GEMMA = None


def host_snapshot():
    def read(path):
        try:
            return pathlib.Path(path).read_text().strip()
        except OSError:
            return None

    mem = {}
    for line in (read('/proc/meminfo') or '').splitlines():
        if ':' in line:
            key, value = line.split(':', 1)
            if key in {'MemTotal', 'MemAvailable', 'SwapTotal', 'SwapFree'}:
                mem[key] = int(value.split()[0])
    ps = subprocess.run(
        ['ps', '-eo', 'pid,ppid,stat,psr,pcpu,rss,comm', '--sort=-pcpu'],
        capture_output=True, text=True, check=True,
    ).stdout.splitlines()
    try:
        affinity = sorted(os.sched_getaffinity(0))
    except (OSError, AttributeError):
        affinity = []
    return {
        'timestamp_unix_ns': time.time_ns(),
        'loadavg': read('/proc/loadavg'),
        'meminfo_kb': mem,
        'pressure': {key: read('/proc/pressure/' + key) for key in ('cpu', 'io', 'memory')},
        'host_process_affinity_cpus': affinity,
        'top_processes': ps[:11],
        'nproc': os.cpu_count(),
    }

helper.host_snapshot = host_snapshot


def save_json(name, obj):
    (REC / name).write_text(json.dumps(obj, indent=2, sort_keys=True) + '\n')


def query(client, label, text):
    daemon_before = helper.proc_snapshot(client.daemon_pid)
    bridge_before = helper.proc_snapshot(client.p.pid)
    host_before = host_snapshot()
    start = time.perf_counter_ns()
    value = client.tool('zvec_grep_search', {
        'root': str(ROOT), 'query': text, 'limit': 5, 'preview': 'short'
    }, timeout=180)
    wall = (time.perf_counter_ns() - start) / 1e9
    host_after = host_snapshot()
    daemon_after = helper.proc_snapshot(client.daemon_pid)
    bridge_after = helper.proc_snapshot(client.p.pid)
    encoded = json.dumps(value, sort_keys=True, ensure_ascii=False)
    record = {
        'label': label, 'query': text, 'freshness': 'default',
        'index_model': MODEL, 'query_model_override': None, 'wall_seconds': wall,
        'marker_present_in_returned_output': next((marker for marker in (
            'APPPERF_ADD_000', 'APPPERF_MODIFY_NEW_000', 'APPPERF_DELETE_CANARY_000'
        ) if marker in text and marker in encoded), None),
        'result': value,
        'daemon_before': daemon_before, 'daemon_after': daemon_after,
        'bridge_before': bridge_before, 'bridge_after': bridge_after,
        'host_before': host_before, 'host_after': host_after,
    }
    save_json(f'{label}.json', record)
    return record


def index(client, label):
    before = helper.proc_snapshot(client.daemon_pid)
    bridge_before = helper.proc_snapshot(client.p.pid)
    host_before = host_snapshot()
    result = client.index(ROOT, MODEL, label)
    bridge_after = helper.proc_snapshot(client.p.pid)
    result['bridge_before'] = bridge_before
    result['bridge_after'] = bridge_after
    result['host_before_rerun'] = host_before
    result['host_after_rerun'] = host_snapshot()
    save_json(f'{label}.json', result)
    return result


def main():
    before = host_snapshot()
    if ROOT.exists() or HOME.exists():
        raise SystemExit('refusing to reuse non-fresh Potion scratch workspace')
    if not MODEL_SOURCE.is_dir():
        raise SystemExit(f'Potion source artifacts unavailable: {MODEL_SOURCE}')
    HOME.mkdir(parents=True)
    (HOME / 'models').mkdir()
    import shutil
    model_dest = HOME / 'models' / 'model2vec'
    shutil.copytree(MODEL_SOURCE, model_dest)
    model_files = []
    for path in sorted(model_dest.rglob('*')):
        if path.is_file():
            model_files.append({
                'relative_path': path.relative_to(model_dest).as_posix(),
                'bytes': path.stat().st_size,
                'sha256': hashlib.sha256(path.read_bytes()).hexdigest(),
            })
    (REC / 'workload-generation.out').write_text(
        subprocess.run([sys.executable, str(GENERATOR), str(ROOT)], check=True,
                       capture_output=True, text=True).stdout
    )
    source_files = []
    for path in sorted(ROOT.rglob('*')):
        if path.is_file():
            source_files.append({
                'relative_path': path.relative_to(ROOT).as_posix(),
                'bytes': path.stat().st_size,
                'sha256': hashlib.sha256(path.read_bytes()).hexdigest(),
            })
    save_json('run-configuration.json', {
        'model': MODEL, 'device': 'cpu', 'index_request_embedding': MODEL,
        'query_request_has_no_model_override': True,
        'query_model_resolution': 'search request exposes no embedding override; application/index model resolution is captured in status/profile where available',
        'candidate_binary': str(helper.BIN),
        'candidate_binary_sha256': hashlib.sha256(helper.BIN.read_bytes()).hexdigest(),
        'native_sdk': str(helper.SDK),
        'helper_script': str(HELPER),
        'helper_script_sha256': hashlib.sha256(HELPER.read_bytes()).hexdigest(),
        'generator_script': str(GENERATOR),
        'generator_sha256': hashlib.sha256(GENERATOR.read_bytes()).hexdigest(),
        'model_source': str(MODEL_SOURCE), 'model_files': model_files,
        'scratch_root': str(SCR), 'generated_source_file_count': len(source_files),
        'generated_source_bytes': sum(item['bytes'] for item in source_files),
        'generated_source_manifest_sha256': hashlib.sha256(json.dumps(source_files, sort_keys=True).encode()).hexdigest(),
        'model_choice_note': 'Potion only; no Gemma artifact is read, copied, or passed to any index call.',
    })
    save_json('host-before.json', before)

    client = None
    results = []
    queries = []
    try:
        client = helper.Client(HOME, LABEL)
        results.append(index(client, LABEL + '-initial'))
        queries.append(query(client, 'potion-initial-query-1',
            'Find workspace watcher lifecycle, authorization policy validation, and semantic search query routing.'))
        for i in range(2, 7):
            queries.append(query(client, f'potion-warm-query-{i}',
                'Find workspace watcher lifecycle, authorization policy validation, and semantic search query routing.'))

        results.append(index(client, LABEL + '-unchanged'))
        for op, mutate, search_text in [
            ('add', helper.add_files, 'APPPERF_ADD_000 new policy validation path'),
            ('modify', helper.modify_files, 'APPPERF_MODIFY_NEW_000 refresh_after_change'),
            ('delete', helper.delete_files, 'APPPERF_DELETE_CANARY_000 retire obsolete workspace maintenance route'),
        ]:
            mutation_start = time.perf_counter_ns()
            paths = mutate(ROOT)
            mutation_seconds = (time.perf_counter_ns() - mutation_start) / 1e9
            save_json(f'{LABEL}-{op}-mutation.json', {
                'files_mutated': len(paths), 'mutation_seconds': mutation_seconds,
                'paths': [str(path.relative_to(ROOT)) for path in paths],
                'source_manifest_after': helper.manifest(ROOT),
            })
            results.append(index(client, LABEL + '-' + op))
            queries.append(query(client, f'potion-after-{op}-query', search_text))

        tools = client.request('tools/list').get('result', {}).get('tools', [])
        save_json('mcp-tools-list.json', {'tools': tools})
        try:
            status = client.tool('zvec_grep_index_status', {'root': str(ROOT)}, timeout=60)
        except Exception as exc:
            status = {'status_error': str(exc)}
        save_json('final-index-status.json', status)

        idle_before = helper.proc_snapshot(client.daemon_pid)
        idle_host_before = host_snapshot()
        idle_start = time.perf_counter_ns()
        time.sleep(40)
        idle_wall = (time.perf_counter_ns() - idle_start) / 1e9
        idle_after = helper.proc_snapshot(client.daemon_pid)
        idle_host_after = host_snapshot()
        save_json('idle-40s.json', {
            'idle_wall_seconds': idle_wall, 'daemon_before': idle_before,
            'daemon_after': idle_after, 'host_before': idle_host_before,
            'host_after': idle_host_after,
        })
    finally:
        if client is not None:
            client.close()
        helper.stop_server(HOME)

    restart_start = time.perf_counter_ns()
    restart_client = helper.Client(HOME, LABEL + '-restart')
    restart_started = time.perf_counter_ns()
    restart_query = query(restart_client, 'potion-restart-first-query',
        'Find workspace watcher lifecycle, authorization policy validation, and semantic search query routing.')
    restart_query['restart_to_first_query_seconds'] = (time.perf_counter_ns() - restart_start) / 1e9
    restart_query['client_initialized_to_query_seconds'] = (time.perf_counter_ns() - restart_started) / 1e9
    save_json('restart-first-query.json', restart_query)
    restart_client.close()
    helper.stop_server(HOME)

    after = host_snapshot()
    save_json('host-after.json', after)
    summary = {
        'model': MODEL, 'device': 'cpu',
        'index_calls': [{
            'label': item['label'], 'wall_seconds': item['mcp_wall_seconds'],
            'engine_duration_micros': item['result'].get('duration_micros'),
            'files_added': item['result'].get('files_added'),
            'files_modified': item['result'].get('files_modified'),
            'files_deleted': item['result'].get('files_deleted'),
            'entities_created': item['result'].get('entities_created'),
            'write_bytes': item['process_delta'].get('write_bytes'),
        } for item in results],
        'query_calls': [{'label': item['label'], 'wall_seconds': item['wall_seconds']} for item in queries],
        'five_repeat_query_median_seconds': sorted(item['wall_seconds'] for item in queries[1:6])[2],
        'restart_to_first_query_seconds': restart_query['restart_to_first_query_seconds'],
        'idle_seconds': idle_wall,
        'initial_index_debug': results[0]['result'],
        'final_index_status': status,
    }
    save_json('summary.json', summary)
    print(json.dumps(summary, indent=2, sort_keys=True))

if __name__ == '__main__':
    main()
