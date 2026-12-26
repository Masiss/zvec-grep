#!/usr/bin/env bash
set -u
repo=/home/masis/src/zvec-grep-perf-open-20261220
cd "$repo"
rec=.research/bottleneck-core-optimization/receipts/0142-queue-accounting-scan-20261226/verification
sdk="$PWD/.tmp/build/round71-native-0124-sdk"
compat="$PWD/.tmp/native-write-0123-runtime-compat"
{
  printf 'started=%s\n' "$(date -Is)"; printf 'sdk=%s\n' "$sdk"
  sha256sum "$sdk/libzvec_c_api.so" "$sdk/.stamp"
  uptime; cat /proc/loadavg; cat /proc/pressure/{cpu,io,memory}
  ps -eo pid,ppid,stat,etimes,pcpu,pmem,rss,comm,args --sort=-pcpu | sed -n '1,26p'
} > "$rec/full-suite-host-before.txt"
env -u ZVEC_GREP_OBSERVABILITY_CAPTURE -u ZVEC_GREP_OBSERVABILITY_HOME -u ZVEC_GREP_OBSERVABILITY_MODE \
  TMPDIR=/home/masis/.cache/zvec-grep/mission-0142-tmp \
  CARGO_TARGET_DIR="$PWD/.tmp/build/cargo-target" ZVEC_LIB_DIR="$sdk" \
  LD_LIBRARY_PATH="$sdk:$compat" M4_NATIVE_WRITE_PROFILE=0 M4_NATIVE_FLUSH_TIMELINE=0 \
  LD_DEBUG=libs cargo test -p zg-engine --lib -- --test-threads=1 \
  > "$rec/full-suite.stdout.raw.log" 2> "$rec/full-suite.loader.raw.log"
status=$?
printf 'exit_code=%s\nfinished=%s\n' "$status" "$(date -Is)" > "$rec/full-suite.status"
python3 - "$rec/full-suite.stdout.raw.log" "$rec/full-suite.log" <<'PYLOG'
from pathlib import Path
import sys
raw=Path(sys.argv[1]).read_text(errors='replace')
lines=raw.splitlines()
while lines and not lines[-1].strip(): lines.pop()
Path(sys.argv[2]).write_text('\n'.join(line.rstrip() for line in lines)+'\n')
PYLOG
runline=$(rg -m1 '^     Running unittests ' "$rec/full-suite.log" || true)
printf '%s\n' "$runline" > "$rec/full-suite-testbin.txt"
bin=$(printf '%s\n' "$runline" | sed -n 's/^     Running unittests \([^ ]*\).*/\1/p')
if test -n "$bin" && test -x "$bin"; then sha256sum "$bin" > "$rec/full-suite-testbin.sha256"; fi
rg -n 'libzvec_c_api.so.*(trying file|calling init)|calling init:.*libzvec_c_api.so' "$rec/full-suite.loader.raw.log" > "$rec/full-suite-runtime-loaded-sdk.txt" || true
gzip -n "$rec/full-suite.stdout.raw.log" "$rec/full-suite.loader.raw.log"
{
  printf 'finished=%s\n' "$(date -Is)"; uptime; cat /proc/loadavg; cat /proc/pressure/{cpu,io,memory}
  ps -eo pid,ppid,stat,etimes,pcpu,pmem,rss,comm,args --sort=-pcpu | sed -n '1,26p'
} > "$rec/full-suite-host-after.txt"
printf 'suite_exit=%s\n' "$status"
rg -n 'test result:|FAILED|error:' "$rec/full-suite.log" | tail -30 || true
cat "$rec/full-suite-runtime-loaded-sdk.txt"
exit "$status"
