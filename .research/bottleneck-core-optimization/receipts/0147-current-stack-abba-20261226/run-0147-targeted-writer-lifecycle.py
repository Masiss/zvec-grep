#!/usr/bin/env python3
"""Run disposable Potion/CPU lifecycle workloads with labeled native spans."""
from __future__ import annotations
import importlib.util
import json
import os
from pathlib import Path
import shutil
import threading
import time

ROOT = Path('/home/masis/src/zvec-grep-perf-open-20261220')
PARENT = ROOT / '.research/bottleneck-core-optimization/receipts/0130-native-write-campaign-20261225'
REC = Path(os.environ['ZG_RECEIPT'])
SCR = Path(os.environ['ZG_SCRATCH'])
SDK = Path(os.environ['ZG_NATIVE_SDK'])
BIN = Path(os.environ.get('ZG_RUN_BINARY', ROOT / '.tmp/build/cargo-target/release/zg'))
RUNNER = PARENT / 'run-e1-native-profile.py'
MODEL = 'local/potion-code-16m-v2'
MODEL_SRC = Path('/home/masis/.zvec-grep-dogfood/models/model2vec')

spec = importlib.util.spec_from_file_location('e1_native', RUNNER)
m = importlib.util.module_from_spec(spec)
assert spec and spec.loader
spec.loader.exec_module(m)
m.REC = REC
m.SCR = SCR
m.SDK = SDK
m.BIN = BIN
m.helper.REC = REC
m.helper.SCR = SCR
m.helper.SDK = SDK
m.helper.BIN = BIN


def configure_instrumentation(enabled: bool) -> None:
    if enabled:
        return
    for key in ('M4_NATIVE_WRITE_PROFILE', 'M4_NATIVE_FLUSH_TIMELINE'):
        os.environ.pop(key, None)
    original_env_for = m.helper.env_for
    def unprofiled_env_for(home, profile, resource):
        env = original_env_for(home, profile, resource)
        for key in ('ZG_PROFILE_MODE', 'ZG_PROFILE_PATH', 'ZG_PROFILE_RUN_ID',
                    'ZG_INDEX_RESOURCE_PROFILE'):
            env.pop(key, None)
        return env
    m.helper.env_for = unprofiled_env_for


def sha256(path: Path) -> str:
    import hashlib
    h = hashlib.sha256()
    with path.open('rb') as f:
        for block in iter(lambda: f.read(1024 * 1024), b''):
            h.update(block)
    return h.hexdigest()


def wait_for_write_quiescence(pid: int, stable_seconds: float = 2.0,
                              max_seconds: float = 15.0) -> tuple[dict, float, list[dict]]:
    start = time.monotonic()
    last = m.helper.proc_snapshot(pid)
    last_write = last.get('io', {}).get('write_bytes', 0)
    stable_since = time.monotonic()
    samples = [last]
    while time.monotonic() - start < max_seconds:
        time.sleep(0.5)
        current = m.helper.proc_snapshot(pid)
        samples.append(current)
        write_bytes = current.get('io', {}).get('write_bytes', 0)
        if write_bytes != last_write:
            stable_since = time.monotonic()
            last_write = write_bytes
        elif time.monotonic() - stable_since >= stable_seconds:
            return current, time.monotonic() - start, samples
    return samples[-1], time.monotonic() - start, samples


def loaded_native_libraries(pid: int) -> list[str]:
    maps = Path(f'/proc/{pid}/maps').read_text(errors='replace').splitlines()
    return [line for line in maps if 'libzvec_c_api.so' in line]


def run_workload(label: str, count: int) -> None:
    root = m.generate(label, count)
    home = SCR / f'home-{label}'
    (home / 'models').mkdir(parents=True)
    shutil.copytree(MODEL_SRC, home / 'models' / 'model2vec')
    client = m.helper.Client(home, f'cxx-{label}')
    loaded = loaded_native_libraries(client.daemon_pid)
    if not loaded or not any(str(SDK) in line for line in loaded):
        raise RuntimeError(f'daemon did not load requested SDK {SDK}: {loaded}')
    (REC / f'{label}.loaded-native-libraries.txt').write_text('\n'.join(loaded) + '\n')
    operations = []
    mutation_fns = {
        'initial': None,
        'add': m.helper.add_files,
        'modify': m.helper.modify_files,
        'delete': m.helper.delete_files,
    }
    try:
        for operation, mutate in mutation_fns.items():
            run_id = f'cxx-{label}-{operation}'
            # Start accounting before touching source files: the daemon watcher
            # can index changes before the explicit MCP index request begins.
            m.host_state(run_id, 'before-mutation-and-index')
            operation_start_ns = time.monotonic_ns()
            process_before_mutation = m.helper.proc_snapshot(client.daemon_pid)
            sampler = m.ThreadSampler(client.daemon_pid)
            sampler.start()
            mutation_record = None
            if mutate is not None:
                t0 = time.perf_counter_ns()
                paths = mutate(root)
                mutation_record = {
                    'files': [p.relative_to(root).as_posix() for p in paths],
                    'mutation_wall_ns': time.perf_counter_ns() - t0,
                    'source_manifest': m.helper.manifest(root),
                }
            result = client.index(root, MODEL, run_id)
            call_end_ns = time.monotonic_ns()
            call_snapshot = m.helper.proc_snapshot(client.daemon_pid)
            quiet_snapshot, quiet_wall_s, quiet_samples = wait_for_write_quiescence(
                client.daemon_pid)
            quiet_end_ns = time.monotonic_ns()
            thread_profile = sampler.finish()
            m.host_state(run_id, 'after-write-quiescence')
            (REC / f'{run_id}.thread-cpu.json').write_text(
                json.dumps(thread_profile, indent=2) + '\n')
            before_io = process_before_mutation.get('io', {})
            call_io = call_snapshot.get('io', {})
            quiet_io = quiet_snapshot.get('io', {})
            operations.append({
                'operation': operation,
                'operation_start_monotonic_ns': operation_start_ns,
                'mcp_reply_monotonic_ns': call_end_ns,
                'accounting_end_monotonic_ns': quiet_end_ns,
                'mutation_to_mcp_reply_wall_ms': (call_end_ns - operation_start_ns) / 1e6,
                'mutation_to_write_quiet_wall_ms': (quiet_end_ns - operation_start_ns) / 1e6,
                'write_quiescence': {
                    'stable_seconds': 2.0, 'max_seconds': 15.0,
                    'idle_drain_wall_seconds': quiet_wall_s,
                    'sample_count': len(quiet_samples),
                    'write_bytes_during_explicit_mcp_call': call_io.get('write_bytes', 0) - result['process_before'].get('io', {}).get('write_bytes', 0),
                    'write_bytes_after_mcp_reply_until_quiet': quiet_io.get('write_bytes', 0) - call_io.get('write_bytes', 0),
                    'write_bytes_from_mutation_through_quiet': quiet_io.get('write_bytes', 0) - before_io.get('write_bytes', 0),
                    'wchar_from_mutation_through_quiet': quiet_io.get('wchar', 0) - before_io.get('wchar', 0),
                    'reached_quiet': quiet_wall_s < 15.0,
                },
                'process_before_mutation': process_before_mutation,
                'process_after_quiet': quiet_snapshot,
                'mutation': mutation_record,
                'result_file': f'{run_id}.json',
                'result': result,
                'thread_profile_file': f'{run_id}.thread-cpu.json',
            })
            (REC / f'{label}.operations.json').write_text(
                json.dumps(operations, indent=2) + '\n')
        query_canaries(client, root, label, 'live')
    finally:
        shutdown_start_ns = time.monotonic_ns()
        shutdown_before = m.helper.proc_snapshot(client.daemon_pid)
        samples = []
        stop_sampling = threading.Event()
        def sample_shutdown_io():
            while not stop_sampling.is_set():
                try:
                    snap = m.helper.proc_snapshot(client.daemon_pid)
                except (FileNotFoundError, ProcessLookupError):
                    break
                if snap:
                    samples.append(snap)
                stop_sampling.wait(0.02)
        io_thread = threading.Thread(target=sample_shutdown_io, daemon=True)
        io_thread.start()
        bridge_close_start_ns = time.monotonic_ns()
        try:
            client.close()
        finally:
            bridge_close_end_ns = time.monotonic_ns()
            server_stop_start_ns = time.monotonic_ns()
            try:
                m.helper.stop_server(home)
            finally:
                server_stop_end_ns = time.monotonic_ns()
                stop_sampling.set()
                io_thread.join(timeout=2)
        shutdown_record = {
            'daemon_pid': client.daemon_pid,
            'shutdown_before': shutdown_before,
            'last_observed_process_snapshot': samples[-1] if samples else None,
            'sample_count': len(samples),
            'client_bridge_close_wall_ms': (bridge_close_end_ns - bridge_close_start_ns) / 1e6,
            'server_shutdown_wall_ms': (server_stop_end_ns - server_stop_start_ns) / 1e6,
            'shutdown_total_wall_ms': (server_stop_end_ns - shutdown_start_ns) / 1e6,
            'observed_write_bytes_through_shutdown': (
                samples[-1].get('io', {}).get('write_bytes', 0) - shutdown_before.get('io', {}).get('write_bytes', 0)
                if samples and shutdown_before else None
            ),
            'observed_wchar_through_shutdown': (
                samples[-1].get('io', {}).get('wchar', 0) - shutdown_before.get('io', {}).get('wchar', 0)
                if samples and shutdown_before else None
            ),
        }
        (REC / f'{label}.shutdown.json').write_text(
            json.dumps(shutdown_record, indent=2) + '\n')
        m.host_state(label, 'after-shutdown')

    log = home / 'daemon' / 'bootstrap.log'
    lines = [line for line in log.read_text(errors='replace').splitlines()
             if 'NATIVE_PROFILE event=' in line or 'NATIVE_WRITE_PROFILE' in line
             or 'NATIVE_WRITER_DECISION' in line]
    (REC / f'{label}.native-profile.log').write_text('\n'.join(lines) + '\n')


def query_canaries(client, root: Path, label: str, phase: str) -> dict:
    modified_path = root / 'src' / 'daemon' / 'component_003.rs'
    if not modified_path.exists():
        modified_path = root / 'src' / 'daemon' / 'component_00003.rs'
    if not modified_path.is_file():
        raise RuntimeError(f'modified canary path is missing: {modified_path}')
    modified_path_text = modified_path.relative_to(root).as_posix()
    cases = {
        'added': ('APPPERF_ADD_003', 'src/added/added_003.rs', True),
        'modified_new': ('APPPERF_MODIFY_NEW_003', modified_path_text, True),
        'modified_old': ('APPPERF_MODIFY_OLD_003', 'APPPERF_MODIFY_OLD_003', False),
        'deleted': ('APPPERF_DELETE_CANARY_003', 'APPPERF_DELETE_CANARY_003', False),
    }
    results = {}
    for name, (query, expected_text, expected_present) in cases.items():
        start = time.perf_counter_ns()
        message = client.request('tools/call', {
            'name': 'zvec_grep_search',
            'arguments': {
                'root': str(root), 'query': query, 'limit': 5,
                'preview': 'short', 'freshness': 'wait_for_fresh',
            },
        }, timeout=180)
        wall_ms = (time.perf_counter_ns() - start) / 1e6
        tool_result = message.get('result', {})
        if message.get('error') or tool_result.get('isError'):
            raise RuntimeError(f'{phase} {name} query failed: {message}')
        text = '\n'.join(
            item.get('text', '') for item in tool_result.get('content', [])
            if item.get('type') == 'text'
        )
        value = {'structured': tool_result.get('structuredContent'), 'text': text}
        encoded = json.dumps(value, sort_keys=True, ensure_ascii=False)
        present = expected_text in encoded
        results[name] = {
            'query': query, 'expected_text': expected_text,
            'expected_present': expected_present, 'expected_text_present': present,
            'wall_ms': wall_ms, 'result': value,
        }
        if present != expected_present:
            raise RuntimeError(f'{phase} {name} query freshness mismatch: {query}')
    warm = []
    for _ in range(3):
        start = time.perf_counter_ns()
        message = client.request('tools/call', {
            'name': 'zvec_grep_search',
            'arguments': {
                'root': str(root), 'query': 'APPPERF_ADD_003', 'limit': 5,
                'preview': 'short', 'freshness': 'wait_for_fresh',
            },
        }, timeout=180)
        warm.append((time.perf_counter_ns() - start) / 1e6)
        tool_result = message.get('result', {})
        text = '\n'.join(
            item.get('text', '') for item in tool_result.get('content', [])
            if item.get('type') == 'text'
        )
        if message.get('error') or tool_result.get('isError') or 'src/added/added_003.rs' not in text:
            raise RuntimeError(f'{phase} repeated query lost the added file: {message}')
    results['warm_added_query_ms'] = warm
    (REC / f'{label}.{phase}-query-canaries.json').write_text(
        json.dumps(results, indent=2) + '\n')
    return results


def post_restart_query_canaries(label: str) -> dict:
    root = SCR / f'workspace-{label}'
    home = SCR / f'home-{label}'
    client = m.helper.Client(home, f'post-restart-{label}')
    loaded = loaded_native_libraries(client.daemon_pid)
    if not loaded or not any(str(SDK) in line for line in loaded):
        raise RuntimeError(f'post-restart daemon did not load requested SDK {SDK}: {loaded}')
    (REC / f'{label}.post-restart-loaded-native-libraries.txt').write_text('\n'.join(loaded) + '\n')
    try:
        return query_canaries(client, root, label, 'post-restart')
    finally:
        client.close()
        m.helper.stop_server(home)


def main() -> None:
    instrumented = os.environ.get('ZG_INSTRUMENTED', '1') == '1'
    configure_instrumentation(instrumented)
    if SCR.exists():
        raise SystemExit(f'refusing existing scratch root: {SCR}')
    if not (SDK / 'libzvec_c_api.so').is_file():
        raise SystemExit(f'missing diagnostic SDK: {SDK / "libzvec_c_api.so"}')
    REC.mkdir(parents=True, exist_ok=True)
    SCR.mkdir(parents=True)
    label = os.environ['ZG_WORKLOAD']
    count = int(os.environ['ZG_COUNT'])
    config = {
        'run_label': os.environ.get('ZG_RUN_LABEL', 'unspecified'),
        'binary': str(BIN), 'binary_sha256': sha256(BIN),
        'sdk': str(SDK / 'libzvec_c_api.so'), 'sdk_sha256': sha256(SDK / 'libzvec_c_api.so'),
        'model': MODEL, 'device': 'cpu', 'model_source': str(MODEL_SRC),
        'instrumented': instrumented, 'm4_native_write_profile': instrumented, 'm4_native_flush_timeline': instrumented,
        'preserve_unselected_writer': os.environ.get('ZG_NATIVE_PRESERVE_UNSELECTED_WRITER') == '1',
        'workloads': [{'label': label, 'generator_count': count}],
        'operations': ['initial', 'add', 'modify', 'delete'],
        'purpose': 'Potion/CPU lifecycle measurement for unselected-writer preservation; process accounting starts before source mutation and includes graceful shutdown',
        'scratch_root': str(SCR),
    }
    (REC / 'config.json').write_text(json.dumps(config, indent=2) + '\n')
    run_workload(label, count)
    post_restart_query_canaries(label)
    print(json.dumps({'receipt': str(REC), 'scratch': str(SCR), 'model': MODEL,
                      'device': 'cpu', 'run_label': config['run_label'],
                      'sdk_sha256': config['sdk_sha256']}, indent=2))

if __name__ == '__main__':
    main()
