from __future__ import annotations
import importlib.util
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path('/home/masis/src/zvec-grep-perf-open-20261220')
REC = ROOT / '.research/bottleneck-core-optimization/receipts/0144-idmap-close-flush-diagnostic-20261226'
SCR = ROOT / '.tmp/native-write-0144-close-flush/workspace'
PAIR_REC = REC / 'candidate-0125-instrumented'
RUNNER = ROOT / '.research/bottleneck-core-optimization/receipts/0143-rocksdb-default-flush-20261226/verification/run-0143-native-pair.py'
SDK = ROOT / '.tmp/build/round75-native-close-flush-diagnostic-sdk'

os.environ['NATIVE_WRITE_0143_REC'] = str(PAIR_REC)
os.environ['NATIVE_WRITE_0143_SCR'] = str(SCR)
os.environ['NATIVE_WRITE_0143_PAIR_ID'] = '0144-close-diag'
os.environ['NATIVE_WRITE_0143_ORDER'] = 'candidate-0125,baseline-0124'

spec = importlib.util.spec_from_file_location('native_write_0143_runner', RUNNER)
runner = importlib.util.module_from_spec(spec)
assert spec and spec.loader
spec.loader.exec_module(runner)
runner.SDK_BY_SIDE = {'candidate-0125': SDK}
runner.SDK_HASHES = {'candidate-0125': runner.sha(SDK / 'libzvec_c_api.so')}
runner.ORDER = ['candidate-0125']

if REC.exists() and any(REC.iterdir()):
    raise SystemExit(f'refusing to reuse receipt: {REC}')
if SCR.exists():
    raise SystemExit(f'refusing to reuse scratch root: {SCR}')
REC.mkdir(parents=True)
PAIR_REC.mkdir(parents=True)
(PAIR_REC / 'profiles').mkdir()
SCR.mkdir(parents=True)
source = SCR / 'source-template'
subprocess.run([sys.executable, str(runner.GENERATOR), str(source), '4300'], cwd=ROOT, check=True)
manifest = runner.helper.manifest(source)
model_manifest = runner.helper.manifest(runner.MODEL_SRC)
if manifest['file_count'] != 4307:
    raise RuntimeError(f'unexpected source manifest: {manifest}')
(PAIR_REC / 'source-manifest.json').write_text(json.dumps(manifest, indent=2) + '\n')
(PAIR_REC / 'model-source-manifest.json').write_text(json.dumps(model_manifest, indent=2) + '\n')
root = SCR / 'workspace-candidate-0125'
shutil.copytree(source, root)
initial = runner.run_once('candidate-0125', root, 'initial-large-4300', model_manifest)
if initial['result'].get('files_added') != manifest['file_count'] or initial['result'].get('files_failed') != 0:
    raise RuntimeError(f'initial index failed: {initial["result"]}')
(root / 'incremental-diagnostic-0144.md').write_text('# Close diagnostic 0144\n\nOne synthetic restart-follow-up record.\n')
post_manifest = runner.helper.manifest(root)
(PAIR_REC / 'post-add-source-manifest.json').write_text(json.dumps(post_manifest, indent=2) + '\n')
incremental = runner.run_once('candidate-0125', root, 'incremental-add-after-restart', model_manifest)
if incremental['result'].get('files_added') != 1 or incremental['result'].get('files_failed') != 0:
    raise RuntimeError(f'incremental index failed: {incremental["result"]}')

results = {'initial': initial, 'incremental_after_restart': incremental}
(PAIR_REC / 'results.json').write_text(json.dumps(results, indent=2) + '\n')

def timeline(profile: dict) -> dict:
    rows=[]
    for line in profile.get('profile_lines', []):
        if 'NATIVE_PROFILE event=' not in line:
            continue
        fields=dict(part.split('=',1) for part in line.split() if '=' in part)
        event=fields.get('event','')
        if event not in {'id_map_flush_diag','id_map_close_diag','rocksdb_context_close_diag','inverted_indexer_close_diag'}:
            continue
        rows.append(fields)
    summary={}
    for event in sorted({row['event'] for row in rows}):
        subset=[row for row in rows if row['event']==event]
        summary[event]={
            'calls':len(subset),
            'wall_ns_total':sum(int(row.get('wall_ns',0)) for row in subset),
            'thread_cpu_ns_total':sum(int(row.get('thread_cpu_ns',0)) for row in subset),
            'wall_ns_max':max((int(row.get('wall_ns',0)) for row in subset),default=0),
        }
    return {'summary':summary,'events':rows}

initial_label='0143-0144-close-diag-candidate-0125-initial-large-4300'
incremental_label='0143-0144-close-diag-candidate-0125-incremental-add-after-restart'
initial_profile=json.loads((PAIR_REC / f'{initial_label}.native-profile.json').read_text())
incremental_profile=json.loads((PAIR_REC / f'{incremental_label}.native-profile.json').read_text())
initial_timeline=timeline(initial_profile)
incremental_timeline=timeline(incremental_profile)
(PAIR_REC / 'close-flush-timeline-summary.json').write_text(json.dumps({
    'initial':initial_timeline,
    'incremental_after_restart':incremental_timeline,
},indent=2)+'\n')
print(json.dumps({
    'sdk':str(SDK), 'sdk_sha256':runner.sha(SDK/'libzvec_c_api.so'),
    'initial_result':initial['result'],'incremental_result':incremental['result'],
    'initial_timeline':initial_timeline['summary'],
    'incremental_timeline':incremental_timeline['summary'],
},indent=2))
