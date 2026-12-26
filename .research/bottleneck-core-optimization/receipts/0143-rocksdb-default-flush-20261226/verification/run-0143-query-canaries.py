#!/usr/bin/env python3
"""Post-restart FTS canaries over both 0143 pair workspaces and exact native SDKs."""
from __future__ import annotations
import hashlib, importlib.util, json, os
from pathlib import Path
ROOT=Path('/home/masis/src/zvec-grep-perf-open-20261220')
REC_ROOT=ROOT/'.research/bottleneck-core-optimization/receipts/0143-rocksdb-default-flush-20261226'
HELPER_PATH=ROOT/'.research/bottleneck-core-optimization/receipts/0128-production-config-rootcause-20261225/run-mcp-attribution.py'
BIN=ROOT/'.tmp/build/cargo-target/release/zg'
RUNTIME_COMPAT=ROOT/'.tmp/native-write-0123-runtime-compat'
SDK={'candidate-0125':ROOT/'.tmp/build/round74-native-0125-ubuntu20-sdk','baseline-0124':ROOT/'.tmp/build/round73-native-0124-ubuntu20-sdk'}
SCRATCH={'qualified-pair1':ROOT/'.tmp/native-write-0143-qualified-pair1','qualified-pair2':ROOT/'.tmp/native-write-0143-qualified-pair2'}
spec=importlib.util.spec_from_file_location('mcp_attribution_helper_0143_query',HELPER_PATH)
helper=importlib.util.module_from_spec(spec); assert spec and spec.loader; spec.loader.exec_module(helper)
base_env_for=helper.env_for
current_sdk=SDK['baseline-0124']
def env_for(home,profile,resource):
    env=base_env_for(home,profile,resource)
    env['ZVEC_LIB_DIR']=str(current_sdk)
    env['LD_LIBRARY_PATH']=os.pathsep.join((str(current_sdk),str(RUNTIME_COMPAT)))
    env['TMPDIR']='/home/masis/.cache/zvec-grep/mission-0143-tmp'
    return env
helper.env_for=env_for
results={}
for pair_name,scratch in SCRATCH.items():
    pair_rec=REC_ROOT/'pairs'/pair_name
    helper.REC,helper.SCR,helper.BIN=pair_rec,scratch,BIN
    pair_results={}
    for side in ('candidate-0125','baseline-0124'):
        current_sdk=SDK[side]
        home=scratch/f'app-home-{side}-incremental-add-after-restart'
        root=scratch/f'workspace-{side}'
        profile=f'0143-query-{pair_name}-{side}'
        client=None
        try:
            client=helper.Client(home,profile)
            pid=helper.find_daemon_pid(home)
            maps=[line for line in Path(f'/proc/{pid}/maps').read_text(errors='replace').splitlines() if 'libzvec_c_api.so' in line]
            expected=str(current_sdk/'libzvec_c_api.so')
            if not any(expected in line for line in maps): raise RuntimeError(f'{side}: wrong SDK mapping: {maps}')
            msg=client.request('tools/call',{'name':'zvec_grep_search','arguments':{'root':str(root),'fts':'diagnostic 0143','autoUpdate':False,'limit':5,'preview':'full'}},timeout=120)
            result=msg.get('result',{})
            text='\n'.join(item.get('text','') for item in result.get('content',[]) if item.get('type')=='text')
            ok=not result.get('isError') and 'incremental-diagnostic-0143.md' in text
            pair_results[side]={'ok':ok,'workspace':str(root),'native_sdk':str(current_sdk),'native_sdk_sha256':hashlib.sha256((current_sdk/'libzvec_c_api.so').read_bytes()).hexdigest(),'native_sdk_mapping':maps,'response':msg}
            if not ok: raise RuntimeError(f'{pair_name}/{side}: query canary failed: {text[:2000]}')
        finally:
            if client is not None:
                client.close(); helper.stop_server(home)
    (pair_rec/'query-canaries.json').write_text(json.dumps(pair_results,indent=2)+'\n')
    results[pair_name]={side:entry['ok'] for side,entry in pair_results.items()}
(REC_ROOT/'verification/query-canary-summary.json').write_text(json.dumps(results,indent=2)+'\n')
print(json.dumps(results,indent=2))
