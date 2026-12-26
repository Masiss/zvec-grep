#!/usr/bin/env bash
# No PSI/competitor execution gate. Capture telemetry and run all four ABBA arms.
set -uo pipefail
R=/home/masis/src/zvec-grep-perf-open-20261220
REC="$R/.research/bottleneck-core-optimization/receipts/0147-current-stack-abba-20261226"
RUNNER="$REC/run-0147-targeted-writer-lifecycle.py"
BIN="$R/.tmp/build/round75-0122-abba-current-rust/zg"
MODEL="$HOME/.zvec-grep-dogfood/models/model2vec"
SCR="$R/.tmp/native-write-0147-current-stack-abba"
BASE="$R/.tmp/build/round66-native-writer-preserve-baseline-sdk"
CAND="$R/.tmp/build/round74-native-0125-ubuntu20-sdk"

host_snapshot() {
 python3 - "$1" "$R" <<'PY'
import json,os,pathlib,shutil,subprocess,sys,time
out=pathlib.Path(sys.argv[1]);root=pathlib.Path(sys.argv[2]);d={'time_ns':time.time_ns(),'monotonic_ns':time.monotonic_ns(),'loadavg':pathlib.Path('/proc/loadavg').read_text().strip(),'affinity':sorted(os.sched_getaffinity(0)),'nproc':os.cpu_count()}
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
 if q.exists():d['tracked_process']={'pid':pid,'stat':(q/'stat').read_text() if (q/'stat').exists() else None,'io':(q/'io').read_text() if (q/'io').exists() else None,'smaps_rollup':(q/'smaps_rollup').read_text() if (q/'smaps_rollup').exists() else None}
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
 local expected="$sdk/libzvec_c_api.so"
 local dest="$REC/$tag" scratch="$SCR/$tag" rc=0
 if [[ -e "$dest" || -e "$scratch" ]]; then echo "REFUSE overwrite $tag" | tee -a "$REC/run-order.log"; return 2; fi
 mkdir -p "$dest"
 printf '%s START %s mode=%s\n' "$(date --iso-8601=ns)" "$tag" "$mode" | tee -a "$REC/run-order.log"
 host_snapshot "$dest/host-before.json"
 sha256sum "$BIN" "$sdk/libzvec_c_api.so" > "$dest/artifacts.sha256"
 model_manifest "$MODEL" "$dest/model-source.json"
 set +e
 /usr/bin/time -v -o "$dest/time-v.txt" env \
  ZG_RECEIPT="$dest" ZG_SCRATCH="$scratch" ZG_NATIVE_SDK="$sdk" ZG_RUN_BINARY="$BIN" \
  ZG_WORKLOAD=large-4300 ZG_COUNT=4300 ZG_RUN_LABEL="$tag-unprofiled" ZG_INSTRUMENTED=0 \
  ZG_NATIVE_PRESERVE_UNSELECTED_WRITER="$([[ "$mode" == candidate ]] && echo 1 || echo 0)" \
  LD_LIBRARY_PATH="$sdk" ZVEC_LIB_DIR="$sdk" \
  python3 "$RUNNER" > "$dest/runner.log" 2>&1
 rc=$?
 set -e
 printf '%s\n' "$rc" > "$dest/runner.status"
 if [[ -d "$scratch/home-large-4300/models/model2vec" ]]; then model_manifest "$scratch/home-large-4300/models/model2vec" "$dest/model-copy.json"; fi
 {
  for f in large-4300.loaded-native-libraries.txt large-4300.post-restart-loaded-native-libraries.txt; do
   if [[ -f "$dest/$f" ]] && grep -Fq "$expected" "$dest/$f" && ! grep -Fq "$( [[ "$mode" == candidate ]] && echo "$BASE" || echo "$CAND" )/libzvec_c_api.so" "$dest/$f"; then
    echo "$f: PASS expected=$expected"
   else
    echo "$f: NOT_VERIFIED expected=$expected"
   fi
  done
 } > "$dest/runtime-map-verification.txt"
 host_snapshot "$dest/host-after.json"
 printf '%s %s exit=%s\n' "$(date --iso-8601=ns)" "$tag" "$rc" | tee -a "$REC/run-order.log"
}

mkdir -p "$REC"
if [[ ! -x "$BIN" || ! -f "$BASE/libzvec_c_api.so" || ! -f "$CAND/libzvec_c_api.so" || ! -d "$MODEL" ]]; then
 echo 'missing binary, SDK, or model; no run started' >&2; exit 2
fi
host_snapshot "$REC/host-batch-before.json"
# Counterbalanced order: baseline, candidate, candidate, baseline. No PSI/competitor gate.
run_one pair16-baseline baseline "$BASE"
run_one pair16-candidate candidate "$CAND"
run_one pair17-candidate candidate "$CAND"
run_one pair17-baseline baseline "$BASE"
host_snapshot "$REC/host-batch-after.json"
printf 'All four arm commands returned to the runner; inspect each runner.status and runtime-map-verification.txt.\n' | tee "$REC/batch-complete.txt"
