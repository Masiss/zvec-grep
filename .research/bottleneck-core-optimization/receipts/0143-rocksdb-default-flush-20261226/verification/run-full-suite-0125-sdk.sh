#!/usr/bin/env bash
set -u
repo=/home/masis/src/zvec-grep-perf-open-20261220
cd "$repo"
rec=.research/bottleneck-core-optimization/receipts/0143-rocksdb-default-flush-20261226/verification
sdk="$PWD/.tmp/build/round74-native-0125-ubuntu20-sdk"
compat="$PWD/.tmp/native-write-0123-runtime-compat"
bin="$PWD/.tmp/build/cargo-target/debug/deps/zg_engine-e382dc336d5fd169"
{
  printf 'started=%s\n' "$(date -Is)"; printf 'bin=%s\nsdk=%s\n' "$bin" "$sdk"
  sha256sum "$bin" "$sdk/libzvec_c_api.so" "$compat/libcrypto.so.1.1"
  uptime; cat /proc/loadavg; cat /proc/pressure/{cpu,io,memory}; grep -E '^(MemTotal|MemAvailable|SwapTotal|SwapFree):' /proc/meminfo
  ps -eo pid,ppid,stat,etimes,pcpu,pmem,rss,comm,args --sort=-pcpu | sed -n '1,26p'
} > "$rec/full-suite-host-before.txt"
export LD_LIBRARY_PATH="$sdk:$compat"
export ZVEC_LIB_DIR="$sdk"
export M4_NATIVE_WRITE_PROFILE=0 M4_NATIVE_FLUSH_TIMELINE=0
set +e
LD_DEBUG=libs "$bin" --test-threads=1 > "$rec/full-suite.stdout.raw.log" 2> "$rec/full-suite-loader.raw.log"
status=$?
set -e
printf 'exit_code=%s\nfinished=%s\n' "$status" "$(date -Is)" > "$rec/full-suite.status"
python3 - "$rec/full-suite.stdout.raw.log" "$rec/full-suite.log" <<'PYLOG'
from pathlib import Path
import sys
lines=Path(sys.argv[1]).read_text(errors='replace').splitlines()
while lines and not lines[-1].strip(): lines.pop()
Path(sys.argv[2]).write_text('\n'.join(line.rstrip() for line in lines)+'\n')
PYLOG
rg -n 'libzvec_c_api.so.*(trying file|calling init)|calling init:.*libzvec_c_api.so' "$rec/full-suite-loader.raw.log" > "$rec/full-suite-runtime-loaded-sdk.txt" || true
gzip -n "$rec/full-suite.stdout.raw.log" "$rec/full-suite-loader.raw.log"
{
  printf 'finished=%s\n' "$(date -Is)"; uptime; cat /proc/loadavg; cat /proc/pressure/{cpu,io,memory}; grep -E '^(MemTotal|MemAvailable|SwapTotal|SwapFree):' /proc/meminfo
  ps -eo pid,ppid,stat,etimes,pcpu,pmem,rss,comm,args --sort=-pcpu | sed -n '1,26p'
} > "$rec/full-suite-host-after.txt"
printf 'suite_exit=%s\n' "$status"
rg -n 'test result:|FAILED|error:' "$rec/full-suite.log" | tail -30 || true
cat "$rec/full-suite-runtime-loaded-sdk.txt"
exit "$status"
