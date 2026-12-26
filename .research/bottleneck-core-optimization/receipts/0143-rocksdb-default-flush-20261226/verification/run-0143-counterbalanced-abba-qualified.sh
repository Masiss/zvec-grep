#!/usr/bin/env bash
set -euo pipefail
repo=/home/masis/src/zvec-grep-perf-open-20261220
cd "$repo"
rec=.research/bottleneck-core-optimization/receipts/0143-rocksdb-default-flush-20261226
mkdir -p "$rec/pairs"
{
  printf 'started=%s\n' "$(date -Is)"; uptime; cat /proc/loadavg; cat /proc/pressure/{cpu,io,memory}
  ps -eo pid,ppid,stat,etimes,pcpu,pmem,rss,comm,args --sort=-pcpu | sed -n '1,30p'
} > "$rec/verification/performance-host-qualified-before.txt"
NATIVE_WRITE_0143_REC="$PWD/$rec/pairs/qualified-pair1" \
NATIVE_WRITE_0143_SCR="$PWD/.tmp/native-write-0143-qualified-pair1" \
NATIVE_WRITE_0143_PAIR_ID=qualified-pair1 \
NATIVE_WRITE_0143_ORDER=candidate-0125,baseline-0124 \
  python3 "$rec/verification/run-0143-native-pair.py" > "$rec/pairs/qualified-pair1-runner.log" 2>&1
NATIVE_WRITE_0143_REC="$PWD/$rec/pairs/qualified-pair2" \
NATIVE_WRITE_0143_SCR="$PWD/.tmp/native-write-0143-qualified-pair2" \
NATIVE_WRITE_0143_PAIR_ID=qualified-pair2 \
NATIVE_WRITE_0143_ORDER=baseline-0124,candidate-0125 \
  python3 "$rec/verification/run-0143-native-pair.py" > "$rec/pairs/qualified-pair2-runner.log" 2>&1
{
  printf 'finished=%s\n' "$(date -Is)"; uptime; cat /proc/loadavg; cat /proc/pressure/{cpu,io,memory}
  ps -eo pid,ppid,stat,etimes,pcpu,pmem,rss,comm,args --sort=-pcpu | sed -n '1,30p'
} > "$rec/verification/performance-host-qualified-after.txt"
