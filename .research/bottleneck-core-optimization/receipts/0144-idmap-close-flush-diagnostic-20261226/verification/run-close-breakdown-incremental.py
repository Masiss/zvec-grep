from __future__ import annotations
import importlib.util
import json
import os
from pathlib import Path
ROOT=Path('/home/masis/src/zvec-grep-perf-open-20261220')
REC=ROOT/'.research/bottleneck-core-optimization/receipts/0144-idmap-close-flush-diagnostic-20261226/close-breakdown'
SCR=ROOT/'.tmp/native-write-0144-close-breakdown'
PAIR=REC/'candidate-0125-instrumented'
SDK=ROOT/'.tmp/build/round76-native-close-breakdown-diagnostic-sdk'
ROOT_INDEX=ROOT/'.tmp/native-write-0144-close-flush/workspace/workspace-candidate-0125'
RUNNER=ROOT/'.research/bottleneck-core-optimization/receipts/0143-rocksdb-default-flush-20261226/verification/run-0143-native-pair.py'
os.environ['NATIVE_WRITE_0143_REC']=str(PAIR)
os.environ['NATIVE_WRITE_0143_SCR']=str(SCR)
os.environ['NATIVE_WRITE_0143_PAIR_ID']='0144-close-breakdown'
os.environ['NATIVE_WRITE_0143_ORDER']='candidate-0125,baseline-0124'
spec=importlib.util.spec_from_file_location('native_write_0143_runner_breakdown',RUNNER)
runner=importlib.util.module_from_spec(spec);assert spec and spec.loader;spec.loader.exec_module(runner)
runner.SDK_BY_SIDE={'candidate-0125':SDK};runner.SDK_HASHES={'candidate-0125':runner.sha(SDK/'libzvec_c_api.so')};runner.ORDER=['candidate-0125']
if REC.exists() and any(REC.iterdir()):raise SystemExit(f'refusing to reuse receipt: {REC}')
if SCR.exists():raise SystemExit(f'refusing to reuse scratch: {SCR}')
if not ROOT_INDEX.is_dir():raise SystemExit(f'missing prior indexed workspace: {ROOT_INDEX}')
REC.mkdir(parents=True);PAIR.mkdir(parents=True);(PAIR/'profiles').mkdir();SCR.mkdir(parents=True)
new_file=ROOT_INDEX/'incremental-diagnostic-0144b.md'
new_file.write_text('# Close breakdown diagnostic 0144b\n\nA second synthetic restart-follow-up record.\n')
(PAIR/'source-manifest-before.json').write_text(json.dumps(runner.helper.manifest(ROOT_INDEX),indent=2)+'\n')
model_manifest=runner.helper.manifest(runner.MODEL_SRC)
result=runner.run_once('candidate-0125',ROOT_INDEX,'incremental-close-breakdown',model_manifest)
if result['result'].get('files_added')!=1 or result['result'].get('files_failed')!=0:raise RuntimeError(f'index failed: {result["result"]}')
(PAIR/'result.json').write_text(json.dumps(result,indent=2)+'\n')
profile=json.loads((PAIR/'0143-0144-close-breakdown-candidate-0125-incremental-close-breakdown.native-profile.json').read_text())
events=[]
for line in profile.get('profile_lines',[]):
 if 'NATIVE_PROFILE event=' not in line:continue
 f=dict(x.split('=',1) for x in line.split() if '=' in x)
 if f.get('event') in {'collection_close_diag','rocksdb_context_close_diag','id_map_close_diag','id_map_flush_diag'}:events.append(f)
summary={}
for event in sorted({x['event'] for x in events}):
 rows=[x for x in events if x['event']==event]
 summary[event]={}
 for stage in sorted({x.get('stage','') for x in rows}):
  subset=[x for x in rows if x.get('stage','')==stage]
  summary[event][stage]={'calls':len(subset),'wall_ns_total':sum(int(x.get('wall_ns',0)) for x in subset),'thread_cpu_ns_total':sum(int(x.get('thread_cpu_ns',0)) for x in subset),'wall_ns_max':max((int(x.get('wall_ns',0)) for x in subset),default=0)}
(PAIR/'close-breakdown-summary.json').write_text(json.dumps({'timeline_summary':summary,'events':events},indent=2)+'\n')
print(json.dumps({'sdk_sha256':runner.sha(SDK/'libzvec_c_api.so'),'result':result['result'],'mcp_wall_seconds':result['mcp_wall_seconds'],'timeline_summary':summary},indent=2))
