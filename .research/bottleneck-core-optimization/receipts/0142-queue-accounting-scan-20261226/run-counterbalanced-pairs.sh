#!/usr/bin/env bash
set -u
repo=/home/masis/src/zvec-grep-perf-open-20261220
cd "$repo"
rec=.research/bottleneck-core-optimization/receipts/0142-queue-accounting-scan-20261226
runner="$rec/run-0142-component-pair.py"
run_pair() {
  local pair="$1" order="$2"
  NATIVE_WRITE_0142_PAIR_ID="$pair" \
  NATIVE_WRITE_0142_ORDER="$order" \
  NATIVE_WRITE_0142_REC="$PWD/$rec/$pair" \
  NATIVE_WRITE_0142_SCR="$PWD/.tmp/native-write-0142-queue-accounting-$pair" \
  python3 "$runner"
}
printf 'pair1_start=%s\n' "$(date -Is)" | tee "$rec/pairs.log"
run_pair pair1 candidate-cached-accounting,baseline-recompute >> "$rec/pairs.log" 2>&1
p1=$?
printf 'pair1_exit=%s\n' "$p1" >> "$rec/pairs.log"
if test "$p1" -ne 0; then exit "$p1"; fi
printf 'pair2_start=%s\n' "$(date -Is)" >> "$rec/pairs.log"
run_pair pair2 baseline-recompute,candidate-cached-accounting >> "$rec/pairs.log" 2>&1
p2=$?
printf 'pair2_exit=%s\nfinished=%s\n' "$p2" "$(date -Is)" >> "$rec/pairs.log"
exit "$p2"
