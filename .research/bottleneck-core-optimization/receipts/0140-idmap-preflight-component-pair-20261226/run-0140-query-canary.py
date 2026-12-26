#!/usr/bin/env python3
"""Post-restart FTS canaries for the 0140 incremental-write workspaces."""
from __future__ import annotations
import importlib.util, json, os, sys
from pathlib import Path

ROOT = Path('/home/masis/src/zvec-grep-perf-open-20261220')
REC = ROOT / '.research/bottleneck-core-optimization/receipts/0140-idmap-preflight-component-pair-20261226'
PAIR = REC / 'pair2'
SCR = ROOT / '.tmp/native-write-0123-component-pair-2'
HELPER_PATH = REC.parent / '0128-production-config-rootcause-20261225' / 'run-mcp-attribution.py'
BIN = ROOT / '.tmp/build/cargo-target/release/zg'
SDK = {
    'candidate-0123': ROOT / '.tmp/build/round70-native-0123-sdk',
    'baseline-0122': ROOT / '.tmp/build/round68-native-writer-preserve-clean-sdk',
}
RUNTIME_COMPAT = ROOT / '.tmp/native-write-0123-runtime-compat'

spec = importlib.util.spec_from_file_location('mcp_attribution_helper', HELPER_PATH)
helper = importlib.util.module_from_spec(spec)
assert spec and spec.loader
spec.loader.exec_module(helper)
helper.REC, helper.SCR, helper.BIN = PAIR, SCR, BIN
base_env_for = helper.env_for

def env_for(home, profile, resource):
    env = base_env_for(home, profile, resource)
    env['ZVEC_LIB_DIR'] = str(SDK[current_side])
    env['LD_LIBRARY_PATH'] = os.pathsep.join((str(SDK[current_side]), str(RUNTIME_COMPAT)))
    return env

helper.env_for = env_for

results = {}
for current_side in ('candidate-0123', 'baseline-0122'):
    home = SCR / f'app-home-{current_side}-incremental-add-after-restart'
    root = SCR / f'workspace-{current_side}'
    profile = f'0140-query-{current_side}'
    client = None
    try:
        client = helper.Client(home, profile)
        pid = helper.find_daemon_pid(home)
        maps = [line for line in Path(f'/proc/{pid}/maps').read_text(errors='replace').splitlines()
                if 'libzvec_c_api.so' in line]
        expected = str(SDK[current_side] / 'libzvec_c_api.so')
        if not any(expected in line for line in maps):
            raise RuntimeError(f'{current_side}: wrong native SDK mapping: {maps}')
        msg = client.request('tools/call', {
            'name': 'zvec_grep_search',
            'arguments': {
                'root': str(root),
                'fts': 'diagnostic 0140',
                'autoUpdate': False,
                'limit': 5,
                'preview': 'full',
            },
        }, timeout=120)
        result = msg.get('result', {})
        text = '\n'.join(item.get('text', '') for item in result.get('content', []) if item.get('type') == 'text')
        ok = not result.get('isError') and 'incremental-diagnostic-0140.md' in text
        results[current_side] = {
            'ok': ok,
            'workspace': str(root),
            'native_sdk_mapping': maps,
            'response': msg,
        }
        if not ok:
            raise RuntimeError(f'{current_side}: post-restart search did not return the added file: {text[:2000]}')
    finally:
        if client is not None:
            client.close()
            helper.stop_server(home)

(PAIR / 'query-canaries.json').write_text(json.dumps(results, indent=2) + '\n')
print(json.dumps({k: {'ok': v['ok'], 'workspace': v['workspace']} for k, v in results.items()}, indent=2))
