#!/usr/bin/env bash
# Real-corpus GC query-parity check. Copies a workspace, deletes 40% of the
# .cs files (excluding the jQuery fixture used as the query anchor), runs up to
# three incremental GC passes, and compares the top-5 paths before/after.
#
# Usage:
#   ZG_BIN=/path/to/zg rust/scripts/gc-real-corpus-parity.sh <workspace> [workdir]
#
# The script is a local acceptance check, not part of the default CI matrix.
set -euo pipefail

src=${1:?workspace with .zvec-grep/index}
work=${2:-/tmp/gc-parity-$(date +%Y%m%d%H%M%S)}
zg=${ZG_BIN:?set ZG_BIN to the patched zg binary}
query=${ZG_GC_QUERY:-jquery}
limit=${ZG_GC_LIMIT:-5}

[[ -d "$src/.zvec-grep/index" ]] || { echo "missing index under $src" >&2; exit 2; }
rm -rf "$work"
cp -a "$src" "$work"
cd "$work"
results="${work}.results"
mkdir -p "$results"

unset ZVEC_GREP_OBSERVABILITY_HOME ZVEC_GREP_OBSERVABILITY_MODE ZVEC_GREP_OBSERVABILITY_CAPTURE \
  ZVEC_PI_OBSERVABILITY_HOME ZVEC_PI_OBSERVABILITY_MODE ZVEC_PI_OBSERVABILITY_CAPTURE || true
export ZVEC_JIEBA_DICT_DIR=${ZVEC_JIEBA_DICT_DIR:-"$PWD/native/prebuilt/jieba-dict"}
"$zg" "$query" --limit "$limit" --preview none > "$results/before.txt" 2> "$results/before.err" || true

python3 - "$work" <<'PY'
import pathlib, random, sys
root = pathlib.Path(sys.argv[1])
files = [p for p in root.rglob("*.cs") if "HRM/Scripts" not in str(p)]
random.Random(20261206).shuffle(files)
for path in files[: int(len(files) * 0.4)]:
    path.unlink()
print(f"deleted {len(files[: int(len(files) * 0.4)])} of {len(files)} .cs files")
PY

for pass in 1 2 3; do
  ZVEC_GREP_GC_MIN_GARBAGE=${ZVEC_GREP_GC_MIN_GARBAGE:-0.01} \
  ZVEC_GREP_GC_MIN_EFFICIENCY=${ZVEC_GREP_GC_MIN_EFFICIENCY:-0.0} \
  ZVEC_GREP_GC_BUDGET_DOCS=${ZVEC_GREP_GC_BUDGET_DOCS:-100000} \
    "$zg" --index > "$results/pass${pass}.out" 2> "$results/pass${pass}.err" || true
  if grep -q '^Error' "$results/pass${pass}.err"; then
    echo "pass ${pass} failed:" >&2
    tail -5 "$results/pass${pass}.err" >&2
  fi
done

"$zg" "$query" --limit "$limit" --preview none > "$results/after.txt" 2> "$results/after.err" || true
echo "before/top paths:"; grep -E '^#[0-9]+ ' "$results/before.txt" || true
echo "after/top paths:"; grep -E '^#[0-9]+ ' "$results/after.txt" || true
if ! diff -u <(grep -E '^#[0-9]+ ' "$results/before.txt" | sed -E 's/^#[0-9]+ //' | sort) \
             <(grep -E '^#[0-9]+ ' "$results/after.txt" | sed -E 's/^#[0-9]+ //' | sort); then
  echo "query path set changed" >&2
  exit 1
fi
echo "query path set preserved"
