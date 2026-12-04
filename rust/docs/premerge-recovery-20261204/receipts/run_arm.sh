#!/usr/bin/env bash
# One-file incremental arm for the pre-merge audit.
# Usage: run_arm.sh <arm> <binary> <scenario-file-rel> <edit-note>
set -euo pipefail

ARM="$1"; BIN="$2"; REL="$3"; NOTE="${4:-audit}"
ROOT=/home/masis/src/.tmp/premerge-audit-20261204
WS="$ROOT/bench/ws"
SRC_INDEX=/home/masis/src/zvec-grep-pipeline-profile-20261204/.tmp/pipeline-profile-20261204/corpus/.zvec-grep
F="$WS/$REL"
BAK="$ROOT/bench/.orig/$(echo "$REL" | tr '/' '_')"

export ORT_DYLIB_PATH=/home/masis/.local/lib/libonnxruntime.so.1
unset ZVEC_GREP_OBSERVABILITY_HOME ZVEC_GREP_OBSERVABILITY_MODE \
      ZVEC_GREP_OBSERVABILITY_CAPTURE ZVEC_PI_OBSERVABILITY ZVEC_GREP_OBSERVABILITY

mkdir -p "$ROOT/bench/.orig" "$ROOT/receipts"

# Preserve the pristine file once.
if [ ! -f "$BAK" ]; then cp -a "$F" "$BAK"; fi

# Restore the pristine index and point its recorded path at this workspace.
rm -rf "$WS/.zvec-grep"
cp -a "$SRC_INDEX" "$WS/.zvec-grep"
python3 - "$WS/.zvec-grep/manifest.json" "$WS" <<'PY'
import json, pathlib, sys
p = pathlib.Path(sys.argv[1]); d = json.loads(p.read_text())
d['sourceRoot']['recordedPath'] = sys.argv[2]
p.write_text(json.dumps(d, indent=2))
PY
printf 'pending optimization\n' > "$WS/.zvec-grep/index/optimize.pending" 2>/dev/null || true
rm -f "$WS/.zvec-grep/index/optimize.pending"

# Restore the file and apply the deterministic edit.
cp -a "$BAK" "$F"
printf '\n// %s %s\n' "$NOTE" "$(date +%s%N)" >> "$F"

TAG="$ARM"
/usr/bin/time -v "$BIN" --index "$WS" --mode direct \
  --embedding local/potion-code-16m-v2 \
  --model-cache /home/masis/.cache/zvec-grep/rag-cli-smoke-20261203/model-cache \
  --device cpu --embedding-concurrency 1 --debug \
  > "$ROOT/receipts/$TAG.out" 2> "$ROOT/receipts/$TAG.time"

echo "== $ARM =="
grep -E '^files|^entities|^duration' "$ROOT/receipts/$TAG.out"
grep -E '^timing	index_(optimize|commit|prepare|embedding|scan)' "$ROOT/receipts/$TAG.out" || true
grep -E 'Elapsed|Maximum resident' "$ROOT/receipts/$TAG.time"
