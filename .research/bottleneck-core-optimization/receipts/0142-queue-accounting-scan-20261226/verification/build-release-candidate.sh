#!/usr/bin/env bash
set -u
repo=/home/masis/src/zvec-grep-perf-open-20261220
cd "$repo"
rec=.research/bottleneck-core-optimization/receipts/0142-queue-accounting-scan-20261226/verification
sdk="$PWD/.tmp/build/round71-native-0124-sdk"
compat="$PWD/.tmp/native-write-0123-runtime-compat"
tmpdir=/home/masis/.cache/zvec-grep/mission-0142-tmp
candidate=.tmp/build/round72-zg-queue-accounting-candidate/zg
mkdir -p "$(dirname "$candidate")" "$tmpdir"
{
  printf 'started=%s\n' "$(date -Is)"; git rev-parse HEAD; git status --short
  sha256sum "$sdk/libzvec_c_api.so" "$sdk/.stamp"
  uptime; cat /proc/loadavg; cat /proc/pressure/{cpu,io,memory}; grep -E '^(MemTotal|MemAvailable|SwapTotal|SwapFree):' /proc/meminfo
  ps -eo pid,ppid,stat,etimes,pcpu,pmem,rss,comm,args --sort=-pcpu | sed -n '1,26p'
} > "$rec/release-build-host-before.txt"
env -u ZVEC_GREP_OBSERVABILITY_CAPTURE -u ZVEC_GREP_OBSERVABILITY_HOME -u ZVEC_GREP_OBSERVABILITY_MODE \
  TMPDIR="$tmpdir" CARGO_TARGET_DIR="$PWD/.tmp/build/cargo-target" \
  ZVEC_LIB_DIR="$sdk" LD_LIBRARY_PATH="$sdk:$compat" M4_NATIVE_WRITE_PROFILE=0 M4_NATIVE_FLUSH_TIMELINE=0 \
  cargo build -p zg --release > "$rec/release-build.log" 2>&1
status=$?
printf 'exit_code=%s\nfinished=%s\n' "$status" "$(date -Is)" > "$rec/release-build.status"
if test "$status" -eq 0; then
  cp --reflink=auto .tmp/build/cargo-target/release/zg "$candidate"
  sha256sum "$candidate" > "$rec/release-candidate-binary.sha256"
  env -u ZVEC_GREP_OBSERVABILITY_CAPTURE -u ZVEC_GREP_OBSERVABILITY_HOME -u ZVEC_GREP_OBSERVABILITY_MODE \
    ZVEC_LIB_DIR="$sdk" LD_LIBRARY_PATH="$sdk:$compat" "$candidate" --build-info > "$rec/release-candidate-build-info.json"
  ldd "$candidate" > "$rec/release-candidate-ldd.txt"
fi
{
  printf 'finished=%s\n' "$(date -Is)"; uptime; cat /proc/loadavg; cat /proc/pressure/{cpu,io,memory}; grep -E '^(MemTotal|MemAvailable|SwapTotal|SwapFree):' /proc/meminfo
  ps -eo pid,ppid,stat,etimes,pcpu,pmem,rss,comm,args --sort=-pcpu | sed -n '1,26p'
} > "$rec/release-build-host-after.txt"
printf 'build_exit=%s\n' "$status"
tail -30 "$rec/release-build.log"
exit "$status"
