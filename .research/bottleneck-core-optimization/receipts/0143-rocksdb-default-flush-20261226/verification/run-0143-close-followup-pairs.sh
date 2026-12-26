#!/usr/bin/env bash
set -euo pipefail
repo=/home/masis/src/zvec-grep-perf-open-20261220
cd "$repo"
rec=.research/bottleneck-core-optimization/receipts/0143-rocksdb-default-flush-20261226
mkdir -p "$rec/pairs"
for pair in qualified-pair3 qualified-pair4; do
  if [[ "$pair" == qualified-pair3 ]]; then order=candidate-0125,baseline-0124; else order=baseline-0124,candidate-0125; fi
  {
    printf 'pair=%s started=%s order=%s\n' "$pair" "$(date -Is)" "$order"; uptime; cat /proc/loadavg; cat /proc/pressure/{cpu,io,memory}
    ps -eo pid,ppid,stat,etimes,pcpu,pmem,rss,comm,args --sort=-pcpu | sed -n '1,24p'
  } > "$rec/pairs/$pair-host-before.txt"
  NATIVE_WRITE_0143_REC="$PWD/$rec/pairs/$pair" \
  NATIVE_WRITE_0143_SCR="$PWD/.tmp/native-write-0143-$pair" \
  NATIVE_WRITE_0143_PAIR_ID="$pair" \
  NATIVE_WRITE_0143_ORDER="$order" \
    python3 "$rec/verification/run-0143-native-pair.py" > "$rec/pairs/$pair-runner.log" 2>&1
  {
    printf 'pair=%s finished=%s\n' "$pair" "$(date -Is)"; uptime; cat /proc/loadavg; cat /proc/pressure/{cpu,io,memory}
    ps -eo pid,ppid,stat,etimes,pcpu,pmem,rss,comm,args --sort=-pcpu | sed -n '1,24p'
  } > "$rec/pairs/$pair-host-after.txt"
done
