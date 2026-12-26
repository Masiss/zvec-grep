#!/usr/bin/env bash
set -u
repo=/home/masis/src/zvec-grep-perf-open-20261220
cd "$repo"
rec=.research/bottleneck-core-optimization/receipts/0142-queue-accounting-scan-20261226/verification
sdk="$PWD/.tmp/build/round71-native-0124-sdk"
compat="$PWD/.tmp/native-write-0123-runtime-compat"
bin="${NATIVE_WRITE_0142_TEST_BIN:-$PWD/.tmp/build/cargo-target/debug/deps/zg_engine-e382dc336d5fd169}"
{
  printf 'started=%s\n' "$(date -Is)"; printf 'bin=%s\n' "$bin"; printf 'sdk=%s\n' "$sdk"
  sha256sum "$bin" "$sdk/libzvec_c_api.so" "$compat/libcrypto.so.1.1"
  uptime; cat /proc/loadavg; cat /proc/pressure/{cpu,io,memory}; grep -E '^(MemTotal|MemAvailable|SwapTotal|SwapFree):' /proc/meminfo
  ps -eo pid,ppid,stat,etimes,pcpu,pmem,rss,comm,args --sort=-pcpu | sed -n '1,26p'
} > "$rec/full-suite-exact-host-before.txt"
export LD_LIBRARY_PATH="$sdk:$compat"
export M4_NATIVE_WRITE_PROFILE=0 M4_NATIVE_FLUSH_TIMELINE=0
set +e
LD_DEBUG=libs "$bin" --test-threads=1 > "$rec/full-suite-exact.stdout.raw.log" 2> "$rec/full-suite-exact.loader.raw.log"
status=$?
set -e
printf 'exit_code=%s\nfinished=%s\n' "$status" "$(date -Is)" > "$rec/full-suite-exact.status"
printf '%s\n' "$bin" > "$rec/full-suite-exact-testbin.txt"
sha256sum "$bin" > "$rec/full-suite-exact-testbin.sha256"
python3 - "$rec/full-suite-exact.stdout.raw.log" "$rec/full-suite-exact.log" <<'PYLOG'
from pathlib import Path
import sys
raw=Path(sys.argv[1]).read_text(errors='replace')
lines=raw.splitlines()
while lines and not lines[-1].strip(): lines.pop()
Path(sys.argv[2]).write_text('\n'.join(line.rstrip() for line in lines)+'\n')
PYLOG
rg -n 'libzvec_c_api.so.*(trying file|calling init)|calling init:.*libzvec_c_api.so' "$rec/full-suite-exact.loader.raw.log" > "$rec/full-suite-exact-runtime-loaded-sdk.txt" || true
gzip -n "$rec/full-suite-exact.stdout.raw.log" "$rec/full-suite-exact.loader.raw.log"
{
  printf 'finished=%s\n' "$(date -Is)"; uptime; cat /proc/loadavg; cat /proc/pressure/{cpu,io,memory}; grep -E '^(MemTotal|MemAvailable|SwapTotal|SwapFree):' /proc/meminfo
  ps -eo pid,ppid,stat,etimes,pcpu,pmem,rss,comm,args --sort=-pcpu | sed -n '1,26p'
} > "$rec/full-suite-exact-host-after.txt"
printf 'suite_exit=%s\n' "$status"
rg -n 'test result:|FAILED|error:' "$rec/full-suite-exact.log" | tail -30 || true
cat "$rec/full-suite-exact-runtime-loaded-sdk.txt"
exit "$status"
