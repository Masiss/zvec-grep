#!/usr/bin/env bash
set -euo pipefail
R=/home/masis/src/zvec-grep-perf-open-20261220
REC="$R/.research/bottleneck-core-optimization/receipts/0134-matched-small-profile-20261226/large"
RUNNER="$R/.research/bottleneck-core-optimization/receipts/0131-targeted-writer-seal-20261225/run-targeted-writer-lifecycle.py"
BIN="$R/.tmp/build/cargo-target/release/zg"
MODEL="$HOME/.zvec-grep-dogfood/models/model2vec"
SCR="$R/.tmp/native-write-0134-large-abba"
BASE="$R/.tmp/build/round66-native-writer-preserve-baseline-sdk"
CAND="$R/.tmp/build/round68-native-writer-preserve-clean-sdk"
host_snapshot() {
 python3 - "$1" "$R" <<'PY'
import json,os,pathlib,shutil,subprocess,sys,time
out=pathlib.Path(sys.argv[1]);root=pathlib.Path(sys.argv[2]);d={'time_ns':time.time_ns(),'monotonic_ns':time.monotonic_ns(),'loadavg':pathlib.Path('/proc/loadavg').read_text().strip(),'affinity':sorted(os.sched_getaffinity(0))}
for x in ('cpu','io','memory'):
 p=pathlib.Path('/proc/pressure')/x;d['pressure_'+x]=p.read_text().strip()
mem={}
for line in pathlib.Path('/proc/meminfo').read_text().splitlines():
 if line.startswith(('MemAvailable:','SwapTotal:','SwapFree:')):
  k,v=line.split(':',1);mem[k]=v.strip()
d['memory']=mem;u=shutil.disk_usage(root);d['disk']={'free':u.free,'used':u.used}
p=subprocess.run(['ps','-eo','pid,ppid,stat,etime,pcpu,pmem,rss,args','--sort=-pcpu'],capture_output=True,text=True,check=False);d['top_processes']='\n'.join(p.stdout.splitlines()[:30])
for pid in (3992100,):
 q=pathlib.Path(f'/proc/{pid}')
 if q.exists():d['tracked_process']={'pid':pid,'wchan':(q/'wchan').read_text().strip() if (q/'wchan').exists() else None,'io':(q/'io').read_text() if (q/'io').exists() else None,'stat':(q/'stat').read_text() if (q/'stat').exists() else None}
out.parent.mkdir(parents=True,exist_ok=True);out.write_text(json.dumps(d,indent=2)+'\n')
PY
}
model_manifest() {
 python3 - "$1" "$2" <<'PY'
import hashlib,json,pathlib,sys
root=pathlib.Path(sys.argv[1]);out=pathlib.Path(sys.argv[2]);rows=[]
for p in sorted(x for x in root.rglob('*') if x.is_file()):
 h=hashlib.sha256()
 with p.open('rb') as f:
  for b in iter(lambda:f.read(1024*1024),b''):h.update(b)
 rows.append({'path':p.relative_to(root).as_posix(),'bytes':p.stat().st_size,'sha256':h.hexdigest()})
out.write_text(json.dumps({'root':str(root),'files':rows,'total_bytes':sum(x['bytes'] for x in rows)},indent=2)+'\n')
PY
}
run_one() {
 local tag="$1" mode="$2" sdk="$3"
 local rec="$REC/$tag" scratch="$SCR/$tag"
 test ! -e "$rec"; test ! -e "$scratch"; mkdir -p "$rec"; host_snapshot "$rec/host-before.json"
 sha256sum "$BIN" "$sdk/libzvec_c_api.so" > "$rec/artifacts.sha256"
 model_manifest "$MODEL" "$rec/model-source.json"
 env ZG_RECEIPT="$rec" ZG_SCRATCH="$scratch" ZG_NATIVE_SDK="$sdk" ZG_WORKLOAD=large-4300 ZG_COUNT=4300 ZG_RUN_LABEL="$tag-unprofiled" ZG_INSTRUMENTED=0 ZG_NATIVE_PRESERVE_UNSELECTED_WRITER="$([ "$mode" = candidate ] && printf 1 || printf 0)" LD_LIBRARY_PATH="$sdk" ZVEC_LIB_DIR="$sdk" python3 "$RUNNER" > "$rec/runner.log" 2>&1
 model_manifest "$scratch/home-large-4300/models/model2vec" "$rec/model-copy.json"
 host_snapshot "$rec/host-after.json"
}
# Two counterbalanced pairs; every run gets before/after host and process snapshots.
run_one pair6-baseline baseline "$BASE"
run_one pair6-candidate candidate "$CAND"
run_one pair7-candidate candidate "$CAND"
run_one pair7-baseline baseline "$BASE"
