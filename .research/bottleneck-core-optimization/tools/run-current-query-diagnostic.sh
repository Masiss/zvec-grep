#!/usr/bin/env bash
set -euo pipefail

mode=${1:?usage: run-current-query-diagnostic.sh on|off TEST_BINARY [RUN_ID]}
bin=${2:?usage: run-current-query-diagnostic.sh on|off TEST_BINARY [RUN_ID]}
run_id=${3:-b1-ricons-round21}
[[ "$mode" == on || "$mode" == off ]] || { echo "mode must be on or off" >&2; exit 2; }
[[ "$run_id" =~ ^[A-Za-z0-9._-]+$ ]] || { echo "invalid run id" >&2; exit 2; }
route_mode=${ZG_MEASURE_ROUTE_MODE:-combined}
[[ "$route_mode" == combined || "$route_mode" == fts || "$route_mode" == vector ]] || { echo "route mode must be combined, fts, or vector" >&2; exit 2; }
native_trace=${ZG_MEASURE_NATIVE_TRACE:-0}
[[ "$native_trace" == 0 || "$native_trace" == 1 ]] || { echo "ZG_MEASURE_NATIVE_TRACE must be 0 or 1" >&2; exit 2; }
vector_trace=${ZG_MEASURE_VECTOR_TRACE:-0}
[[ "$vector_trace" == 0 || "$vector_trace" == 1 ]] || { echo "ZG_MEASURE_VECTOR_TRACE must be 0 or 1" >&2; exit 2; }
[[ "$vector_trace" == 0 || "$native_trace" == 0 ]] || { echo "vector-only and full native tracing cannot be combined" >&2; exit 2; }
index_content_snapshot=${ZG_MEASURE_INDEX_CONTENT_SNAPSHOT:-1}
model_content_hash=${ZG_MEASURE_MODEL_CONTENT_HASH:-1}
build_target_du=${ZG_MEASURE_BUILD_TARGET_DU:-1}
for setting in "$index_content_snapshot" "$model_content_hash" "$build_target_du"; do
  [[ "$setting" == 0 || "$setting" == 1 ]] || { echo "snapshot controls must be 0 or 1" >&2; exit 2; }
done

R=/home/masis/src/zvec-grep-perf-open-20261220
SDK=${ZVEC_LIB_DIR_OVERRIDE:-$R/.tmp/build/round26-dense-docid-sdk}
# One bounded diagnostic in this worktree; only metadata/hash receipts are retained.
RECEIPT_ROOT=${ZG_MEASURE_RECEIPT_ROOT:-"$R/.research/bottleneck-core-optimization/receipts/canonical-e2e-b3-20261223"}
RECEIPT_ROOT=$(realpath -m "$RECEIPT_ROOT")
case "$RECEIPT_ROOT" in
  "$R/.research/bottleneck-core-optimization/receipts/"*) ;;
  *) echo "receipt root must stay under the research worktree" >&2; exit 2 ;;
esac
MEASURE_SECONDS=${ZG_MEASURE_SECONDS:-4}
[[ "$MEASURE_SECONDS" =~ ^[1-9][0-9]*$ ]] || { echo "invalid ZG_MEASURE_SECONDS" >&2; exit 2; }
(( MEASURE_SECONDS <= 60 )) || { echo "ZG_MEASURE_SECONDS must be <= 60" >&2; exit 2; }
TIMEOUT_SECONDS=$((MEASURE_SECONDS + 18))
SAMPLE_LIMIT=$((MEASURE_SECONDS + 5))
INDEX_ROOT=${ZG_MEASURE_INDEX_ROOT:-/home/masis/itc/HIS_EMR}
QUERY_ROOT=${ZG_MEASURE_QUERY_ROOT:-/home/masis/itc/Ricons}
INDEX="$QUERY_ROOT/.zvec-grep"
QUERY='pdf export controller'
MODEL_CACHE=/home/masis/.zvec-grep/models
MODEL_DIR="$MODEL_CACHE/model2vec/minishlab--potion-code-16M-v2/e9d2a44ca6a05ac6685f3b23709ea57eb7352d5b"
OUT="$RECEIPT_ROOT/$run_id-cache-$mode"
TMP_RUN_DIR="$R/.tmp/bottleneck-core-optimization/$run_id"
FIRST_RESULT_TMP="$TMP_RUN_DIR/first-result.json"

[[ "$(git -C "$R" rev-parse --show-toplevel)" == "$(realpath "$R")" ]]
[[ "$(git -C "$R" branch --show-current)" == "research/bottleneck-core-optimization-20261223" ]]
expected_head=${ZG_MEASURE_EXPECTED_HEAD:-cd1dd5a2b0da}
actual_head=$(git -C "$R" rev-parse --short=12 HEAD)
[[ "$actual_head" == "$expected_head" ]] || { echo "unexpected source HEAD: $actual_head" >&2; exit 2; }
[[ -x "$bin" ]]
case "$bin" in
  "$R"/.tmp/build/cargo-target/release/deps/runtime_starvation-*) ;;
  *) echo "test binary must come from the worktree-local release target" >&2; exit 2 ;;
esac
[[ -d "$INDEX_ROOT" && -f "$INDEX/manifest.json" && -d "$INDEX/index" ]]
manifest_sha=$(sha256sum "$INDEX/manifest.json" | awk '{print $1}')
expected_manifest_sha=${ZG_MEASURE_EXPECTED_MANIFEST_SHA:-6d8a5f2db673139320d4b511041b910119844975cb4f05542f6d71c093bcda22}
[[ "$manifest_sha" == "$expected_manifest_sha" ]] || { echo "canonical manifest changed from expected Ricons state: $manifest_sha" >&2; exit 2; }
[[ -f "$SDK/libzvec_c_api.so" ]] || { echo "missing candidate SDK library: $SDK/libzvec_c_api.so" >&2; exit 2; }
python3 - "$INDEX/manifest.json" <<'PYMANIFEST'
import json, sys
with open(sys.argv[1], encoding="utf-8") as f:
    data = json.load(f)
model = data.get("index", {}).get("descriptor", {}).get("defaultEmbeddingModel", {}).get("model", {})
if model.get("provider") != "local" or model.get("name") != "potion-code-16m-v2":
    raise SystemExit("refusing unexpected Ricons embedding model/provider")
PYMANIFEST
[[ -f "$INDEX/locks/home" && -f "$INDEX/locks/read-cache" && -f "$INDEX/locks/write-intent" ]]
[[ -f "$MODEL_DIR/model.safetensors" && -f "$MODEL_DIR/tokenizer/tokenizer.json" ]]
[[ -f "$MODEL_DIR/tokenizer/tokenizer_config.json" ]]
[[ -f "$MODEL_DIR/.zvec-grep-artifacts-7db565dd4d3a5969b4c61568.complete" ]]
[[ ! -e "$OUT" ]] || {
  echo "refusing to overwrite an existing condition receipt: $OUT" >&2
  exit 73
}
mkdir -p "$OUT"
mkdir -p "$(dirname "$TMP_RUN_DIR")"
[[ ! -e "$TMP_RUN_DIR" ]] || { echo "refusing to overwrite temporary result dir: $TMP_RUN_DIR" >&2; exit 73; }
mkdir "$TMP_RUN_DIR"
trap 'rm -f "$FIRST_RESULT_TMP"; rmdir "$TMP_RUN_DIR" 2>/dev/null || true' EXIT

host_snapshot() {
  local destination=$1
  {
    date -Is
    printf 'root=%s branch=%s head=%s run_id=%s mode=%s\n' "$R" "$(git -C "$R" branch --show-current)" "$(git -C "$R" rev-parse HEAD)" "$run_id" "$mode"
    printf 'index_root=%s query_root=%s query=%s\n' "$INDEX_ROOT" "$QUERY_ROOT" "$QUERY"
    df -h "$R"
    free -h
    uptime
    cat /proc/pressure/cpu /proc/pressure/memory /proc/pressure/io
    printf '%s\n' '--- affinity ---'
    taskset -pc "$$" 2>/dev/null || true
    printf '%s\n' '--- top processes ---'
    ps -eo pid,ppid,etimes,%cpu,%mem,rss,stat,args --sort=-%cpu | sed -n '1,16p'
    printf '%s\n' '--- top-process PSS and swap (sampled outside timed query) ---'
    while read -r pid; do
      [[ -r "/proc/$pid/smaps_rollup" ]] || continue
      comm=$(cat "/proc/$pid/comm" 2>/dev/null || printf '?')
      pss_kb=$(awk '$1 == "Pss:" { print $2; exit }' "/proc/$pid/smaps_rollup" 2>/dev/null || printf '?')
      swap_kb=$(awk '$1 == "VmSwap:" { print $2; exit }' "/proc/$pid/status" 2>/dev/null || printf '?')
      printf 'pid=%s comm=%s pss_kb=%s swap_kb=%s\n' "$pid" "$comm" "${pss_kb:-?}" "${swap_kb:-?}"
    done < <(ps -eo pid= --sort=-%cpu | sed -n '1,8p')
    printf '%s\n' '--- build target ---'
    if [[ "$build_target_du" == 1 ]]; then
      du -sh "$R/.tmp/build/cargo-target"
    else
      stat -c '%n mtime=%y' "$R/.tmp/build/cargo-target"
    fi
  } > "$destination"
}

model_snapshot() {
  local destination=$1
  {
    printf 'model_cache=%s\n' "$MODEL_CACHE"
    stat -c '%n size=%s mtime=%y mode=%a' \
      "$MODEL_DIR/model.safetensors" \
      "$MODEL_DIR/tokenizer/tokenizer.json" \
      "$MODEL_DIR/tokenizer/tokenizer_config.json" \
      "$MODEL_DIR/.zvec-grep-artifacts-7db565dd4d3a5969b4c61568.complete"
    if [[ "$model_content_hash" == 1 ]]; then
      sha256sum \
        "$MODEL_DIR/model.safetensors" \
        "$MODEL_DIR/tokenizer/tokenizer.json" \
        "$MODEL_DIR/tokenizer/tokenizer_config.json" \
        "$MODEL_DIR/.zvec-grep-artifacts-7db565dd4d3a5969b4c61568.complete"
    else
      printf '%s\n' 'model_content_hash=skipped (stat identity only; avoids prewarming model pages)'
    fi
  } > "$destination"
}

canonical_snapshot() {
  local destination=$1
  {
    printf 'canonical_index=%s\n' "$INDEX"
    stat -c '%n size=%s mtime=%y mode=%a' \
      "$INDEX/manifest.json" "$INDEX/index" \
      "$INDEX/locks/home" "$INDEX/locks/read-cache" "$INDEX/locks/write-intent"
  } > "$destination"
}

if command -v lsof >/dev/null 2>&1; then
  open_locks=$(lsof "$INDEX/locks/home" "$INDEX/locks/read-cache" "$INDEX/locks/write-intent" 2>/dev/null || true)
  if [[ -n "$open_locks" ]]; then
    printf '%s\n' "$open_locks" > "$OUT/active-lock-handles.txt"
    echo "refusing query while canonical index lock files are open" >&2
    exit 75
  fi
fi
if ps -eo comm=,args= | awk '$1 ~ /^runtime_starv/ && /real_workspaces_co_resident/ {found=1} END {exit !found}'; then
  echo "refusing to overlap an existing runtime_starvation query" >&2
  exit 75
fi

host_snapshot "$OUT/host-before.txt"
model_snapshot "$OUT/model-before.txt"
canonical_snapshot "$OUT/canonical-before.txt"
INDEX_SNAPSHOT_HELPER="$R/.research/perf-roi-20261222/tools/snapshot-index-content.py"
if [[ "$index_content_snapshot" == 1 ]]; then
  python3 "$INDEX_SNAPSHOT_HELPER" capture "$INDEX" "$OUT/index-content-before.json"
else
  printf '%s\n' 'index_content_snapshot=skipped (read-only query; avoids reading/warming index pages)' > "$OUT/index-content-before.txt"
fi
printf 'run_id=%s\nmode=%s\nroute_mode=%s\nstage_trace=%s\nnative_trace=%s\nvector_trace=%s\nindex_content_snapshot=%s\nmodel_content_hash=%s\nbuild_target_du=%s\nquery_root=%s\nindex_root=%s\nreceipt_root=%s\nrefresh=off\nindexing=skipped\nmodel_cache=%s\nseconds=%s\nquery=%s\nsdk=%s\nsource_head=%s\nclose_guard=static dirty-only Round21 patch; runtime ZG_NATIVE_HNSW_NO_DIRTY_CLOSE is unsupported\n' \
  "$run_id" "$mode" "$route_mode" "${ZG_MEASURE_STAGE_TRACE:-1}" "$native_trace" "$vector_trace" "$index_content_snapshot" "$model_content_hash" "$build_target_du" "$QUERY_ROOT" "$INDEX_ROOT" "$RECEIPT_ROOT" "$MODEL_CACHE" "$MEASURE_SECONDS" "$QUERY" "$SDK" "$actual_head" > "$OUT/condition.txt"
sha256sum "$SDK/libzvec_c_api.so" > "$OUT/sdk-sha256.txt"
sha256sum "$R/.research/perf-roi-20261222/receipts/round21-hnsw-clean-close/round21-hnsw-dirty-close-guard.patch" > "$OUT/close-guard-patch-sha256.txt"
LD_LIBRARY_PATH="$SDK${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" ldd "$bin" > "$OUT/query-library-resolution.txt"
printf '%s\n' "${ZG_MEASURE_EXPECTED_TEST_BINARY:-1b9feafc62bc53903f270ebf862fed67a981e30cbdb4500cd8a767c325f5faff}" > "$OUT/expected-test-binary.sha256"
actual_bin_sha=$(sha256sum "$bin" | awk '{print $1}')
[[ "$actual_bin_sha" == "$(cat "$OUT/expected-test-binary.sha256")" ]] || { echo "unexpected runtime test binary identity" >&2; exit 2; }
actual_sdk_sha=$(sha256sum "$SDK/libzvec_c_api.so" | awk '{print $1}')
expected_sdk_sha=${ZG_MEASURE_EXPECTED_SDK_SHA:-56d6ea125e10fa3c418045d49941cfc30de4e57ba731cf7fc187d9c41bf53bbe}
[[ "$actual_sdk_sha" == "$expected_sdk_sha" ]] || { echo "unexpected SDK identity: $actual_sdk_sha" >&2; exit 2; }
printf '%s  %s\n' "$manifest_sha" "$INDEX/manifest.json" > "$OUT/canonical-manifest.sha256"
grep -F "$SDK/libzvec_c_api.so" "$OUT/query-library-resolution.txt" >/dev/null || { echo "runtime loader did not resolve exact selected SDK" >&2; exit 2; }
printf 'elapsed_s,pid,pcpu,etime,rss_kb,pss_kb,swap_kb,read_bytes,syscr,write_bytes,syscw\n' > "$OUT/process-samples.csv"

common_env=(
  "ZG_MEASURE_INDEX_ROOT=$INDEX_ROOT"
  "ZG_MEASURE_QUERY_ROOT=$QUERY_ROOT"
  "ZG_MEASURE_QUERY=$QUERY"
  'ZG_MEASURE_SKIP_INDEX=1'
  'ZG_MEASURE_NO_REFRESH=1'
  "ZG_MEASURE_SECONDS=$MEASURE_SECONDS"
  "ZG_MEASURE_MODEL_CACHE=$MODEL_CACHE"
  "ZG_MEASURE_OUT=$OUT/queries.jsonl"
  "ZG_MEASURE_FIRST_RESULT_OUT=$FIRST_RESULT_TMP"
  "ZVEC_LIB_DIR=$SDK"
  "LD_LIBRARY_PATH=$SDK${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
)
if [[ "$route_mode" != combined ]]; then
  common_env+=("ZG_MEASURE_ROUTE_MODE=$route_mode")
fi
if [[ "${ZG_MEASURE_STAGE_TRACE:-1}" == "1" ]]; then
  common_env+=("ZVEC_DISCOVERY_TRACE_FILE=$OUT/stage-trace.jsonl")
fi
if [[ "$native_trace" == "1" ]]; then
  common_env+=("ZVEC_NATIVE_ACCESS_TRACE_FILE=$OUT/native-access.log")
fi
if [[ "$vector_trace" == "1" ]]; then
  common_env+=("ZVEC_NATIVE_VECTOR_TRACE_FILE=$OUT/native-vector-trace.log")
fi
if [[ "$mode" == on ]]; then
  common_env+=(ZG_MEASURE_READ_CACHE=1)
fi
# Recheck canonical lock ownership after read-only pre-query snapshots.
if command -v lsof >/dev/null 2>&1; then
  open_locks=$(lsof "$INDEX/locks/home" "$INDEX/locks/read-cache" "$INDEX/locks/write-intent" 2>/dev/null || true)
  if [[ -n "$open_locks" ]]; then
    printf '%s\n' "$open_locks" > "$OUT/active-lock-handles-immediately-before.txt"
    echo "refusing query: canonical lock became open during pre-query inventory" >&2
    exit 75
  fi
fi
if ps -eo comm=,args= | awk '$1 ~ /^runtime_starv/ && /real_workspaces_co_resident/ {found=1} END {exit !found}'; then
  echo "refusing to overlap an existing runtime_starvation query" >&2
  exit 75
fi
host_snapshot "$OUT/host-immediately-before-query.txt"
/usr/bin/time -v -o "$OUT/time.txt" \
  timeout --foreground --signal=TERM --kill-after=5s "${TIMEOUT_SECONDS}s" \
  env -u ZG_MEASURE_SKIP_QUERY -u ZG_MEASURE_READ_CACHE -u ZG_MEASURE_QUERY_ONCE -u ZG_MEASURE_ROUTE_MODE \
      -u ZVEC_DISCOVERY_TRACE_FILE -u ZVEC_NATIVE_ACCESS_TRACE_FILE -u ZVEC_NATIVE_VECTOR_TRACE_FILE \
  "${common_env[@]}" "$bin" real_workspaces_co_resident --ignored --nocapture --exact \
  > "$OUT/run.log" 2>&1 &
wrapper_pid=$!
printf 'wrapper_pid=%s\n' "$wrapper_pid" > "$OUT/process.txt"
start_epoch=$(date +%s)
sample=0
while kill -0 "$wrapper_pid" 2>/dev/null && (( sample < SAMPLE_LIMIT )); do
  test_pid=$(ps -eo pid=,comm=,args= | awk '$2 ~ /^runtime_starv/ && /real_workspaces_co_resident/ {print $1; exit}')
  # A test process can exit between ps and procfs reads; skip a raced sample.
  if [[ -n "$test_pid" ]]; then
    elapsed=$(( $(date +%s) - start_epoch ))
    pcpu=$(ps -p "$test_pid" -o %cpu= 2>/dev/null | tr -d ' ' || true)
    etime=$(ps -p "$test_pid" -o etime= 2>/dev/null | tr -d ' ' || true)
    rss_kb=$(awk '$1 == "VmRSS:" {print $2}' "/proc/$test_pid/status" 2>/dev/null || true)
    swap_kb=$(awk '$1 == "VmSwap:" {print $2}' "/proc/$test_pid/status" 2>/dev/null || true)
    pss_kb=$(awk '$1 == "Pss:" {print $2}' "/proc/$test_pid/smaps_rollup" 2>/dev/null || true)
    io=$(awk '
      $1 == "read_bytes:" {read_bytes=$2}
      $1 == "syscr:" {syscr=$2}
      $1 == "write_bytes:" {write_bytes=$2}
      $1 == "syscw:" {syscw=$2}
      END {printf "%s,%s,%s,%s", read_bytes, syscr, write_bytes, syscw}
    ' "/proc/$test_pid/io" 2>/dev/null || true)
    if [[ -n "$pcpu" && -n "$etime" && -n "$rss_kb" && -n "$pss_kb" && -n "$swap_kb" && -n "$io" ]]; then
      printf '%s,%s,%s,%s,%s,%s,%s,%s\n' \
        "$elapsed" "$test_pid" "$pcpu" "$etime" "$rss_kb" "$pss_kb" "$swap_kb" "$io" \
        >> "$OUT/process-samples.csv"
    fi
  fi
  sample=$((sample + 1))
  sleep 1
done
status=0
wait "$wrapper_pid" || status=$?
printf 'exit=%s\n' "$status" >> "$OUT/process.txt"
host_snapshot "$OUT/host-immediately-after-query.txt"
[[ $(wc -l < "$OUT/process-samples.csv") -gt 1 ]] || { echo "no valid process samples captured" >&2; exit 1; }
model_snapshot "$OUT/model-after.txt"
canonical_snapshot "$OUT/canonical-after.txt"
if [[ "$index_content_snapshot" == 1 ]]; then
  python3 "$INDEX_SNAPSHOT_HELPER" capture "$INDEX" "$OUT/index-content-after.json"
else
  printf '%s\n' 'index_content_snapshot=skipped (read-only query; no full-content verification)' > "$OUT/index-content-after.txt"
fi
if [[ "$index_content_snapshot" == 1 ]]; then
  if python3 "$INDEX_SNAPSHOT_HELPER" compare "$OUT/index-content-before.json" "$OUT/index-content-after.json" "$OUT/index-content-comparison.json"; then
    :
  else
    status=1
  fi
else
  printf '%s\n' 'index_content_comparison=skipped (query used RefreshPolicy::Off and indexing was skipped)' > "$OUT/index-content-comparison.txt"
fi
host_snapshot "$OUT/host-after.txt"
if [[ -s "$FIRST_RESULT_TMP" ]]; then
  first_sha=$(sha256sum "$FIRST_RESULT_TMP" | awk '{print $1}')
  expected_first_sha=${ZG_MEASURE_EXPECTED_FIRST_RESULT_SHA:-f45455b370e196109f77ea5ce68d427a371fb0c9a6b5fa8f1c197742ef50b9ec}
  printf 'sha256=%s\nexpected_first_result=%s\nraw_result_retained=false\n' "$first_sha" "$expected_first_sha" > "$OUT/first-result.sha256"
  rm -f "$FIRST_RESULT_TMP"
  if [[ "$first_sha" != "$expected_first_sha" ]]; then
    echo "first-result parity mismatch" >&2
    status=1
  fi
else
  printf 'first_result_missing=true\nraw_result_retained=false\n' > "$OUT/first-result.sha256"
  if [[ "$status" == 0 ]]; then echo "missing first-result verification artifact" >&2; status=1; fi
fi
if [[ "$status" == 0 ]]; then
  python3 - "$OUT/queries.jsonl" "$OUT/query-validity.txt" <<'PYVALIDATE'
import json, sys
from pathlib import Path
rows = [json.loads(line) for line in Path(sys.argv[1]).read_text().splitlines() if line.strip()]
hits = [int(row.get("hits", 0)) for row in rows]
positive = sum(value > 0 for value in hits)
Path(sys.argv[2]).write_text(f"queries={len(rows)}\npositive_hit_queries={positive}\nmax_hits={max(hits, default=0)}\n")
if not rows or positive == 0:
    raise SystemExit("INVALID: query run returned no positive-hit rows")
PYVALIDATE
fi
exit "$status"
