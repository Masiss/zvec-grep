#!/usr/bin/env bash
# Build the zvec native profile used by the GC maintenance plan.
#
# The source is the pinned upstream commit plus the maintenance/WAL patch.
# Results are cached by CI; normal builds should reuse dist/native/<platform>.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
PIN=$(cat "$ROOT/native/zvec-pin.txt")
SRC=${ZVEC_SOURCE_DIR:-"$ROOT/.cache/zvec-$PIN"}
OUT=${1:-"$ROOT/dist/native/$(uname -s | tr '[:upper:]' '[:lower:]')-$(uname -m)"}
JOBS=${JOBS:-$(nproc 2>/dev/null || sysctl -n hw.ncpu)}

if [ ! -d "$SRC/.git" ]; then
  git clone --filter=blob:none https://github.com/alibaba/zvec.git "$SRC"
fi
git -C "$SRC" checkout -f "$PIN"
git -C "$SRC" submodule update --init --recursive --depth 1

for patch in "$ROOT"/native/patches/*.patch; do
  git -C "$SRC" apply --check "$patch"
  git -C "$SRC" apply "$patch"
done

cmake -S "$SRC" -B "$SRC/build-native" -G Ninja \
  -DCMAKE_BUILD_TYPE=Release \
  -DBUILD_TESTING=OFF \
  -DZVEC_SKIP_TESTS=ON \
  -DCMAKE_POLICY_VERSION_MINIMUM=3.5
cmake --build "$SRC/build-native" -j "$JOBS" --target zvec_c_api

mkdir -p "$OUT"
cp "$SRC/build-native/lib/libzvec_c_api.so" "$OUT/"
echo "native profile: $OUT/libzvec_c_api.so"
echo "export ZVEC_LIB_DIR=$OUT"
