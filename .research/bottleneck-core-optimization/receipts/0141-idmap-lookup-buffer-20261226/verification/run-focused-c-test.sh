#!/usr/bin/env bash
set -euo pipefail
repo=/home/masis/src/zvec-grep-perf-open-20261220
cd "$repo"
src=.tmp/build/round69-idmap-empty-source
sdk=.tmp/build/round71-native-0124-sdk
compat=.tmp/native-write-0123-runtime-compat
scratch=.tmp/native-write-0124-c-api-test
mkdir -p "$scratch/run"
python3 - "$src/tests/c/c_api_test.c" "$scratch/c_api_fresh_stage_only.c" <<'PY'
import sys
from pathlib import Path
src=Path(sys.argv[1]).read_text()
marker='int main(void) {'
pos=src.rfind(marker)
if pos<0: raise SystemExit('main() not found')
Path(sys.argv[2]).write_text(src[:pos] + '''int main(void) {
  test_fresh_staging_publish_gate();
  printf("\\n=== Focused Fresh-Staging Test Summary ===\\n");
  printf("Total tests: %d\\n", test_count);
  printf("Passed: %d\\n", passed_count);
  printf("Failed: %d\\n", test_count - passed_count);
  return test_count == passed_count ? 0 : 1;
}
''')
PY
cc -std=gnu11 -O1 -g \
  -I"$src/src/include" -I"$src/build-native/src/generated" -I"$src/src" -I"$src/tests" -I"$src/tests/c" \
  "$scratch/c_api_fresh_stage_only.c" "$src/tests/c/utils.c" \
  -L"$sdk" -Wl,-rpath,"$repo/$sdk" -Wl,-rpath,"$repo/$compat" \
  -lzvec_c_api -lm -o "$scratch/c_api_fresh_stage_only"
LD_LIBRARY_PATH="$repo/$sdk:$repo/$compat" LD_DEBUG=libs \
  "$scratch/c_api_fresh_stage_only" > "$repo/.research/bottleneck-core-optimization/receipts/0141-idmap-lookup-buffer-20261226/verification/fresh-staging-c-api.log" 2> "$repo/.research/bottleneck-core-optimization/receipts/0141-idmap-lookup-buffer-20261226/verification/fresh-staging-c-api-loader.raw.log"
rg -n 'calling init:.*libzvec_c_api.so' "$repo/.research/bottleneck-core-optimization/receipts/0141-idmap-lookup-buffer-20261226/verification/fresh-staging-c-api-loader.raw.log" > "$repo/.research/bottleneck-core-optimization/receipts/0141-idmap-lookup-buffer-20261226/verification/fresh-staging-c-api-runtime-loaded-sdk.txt" || true
gzip -n "$repo/.research/bottleneck-core-optimization/receipts/0141-idmap-lookup-buffer-20261226/verification/fresh-staging-c-api-loader.raw.log"
