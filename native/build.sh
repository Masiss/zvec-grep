#!/usr/bin/env bash
# Build the pinned zvec native profile used by the GC maintenance plan.
#
#   native/build.sh [output-dir]       build and stamp
#   native/build.sh --check [out]      exit 0 only when the stamp matches
#   native/build.sh --write-stamp [out]  record an existing library
#
# The stamp key covers the zvec pin, every patch, this script and the build
# flags, so an unchanged native profile is reused without touching C++.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
PIN=$(cat "$ROOT/native/zvec-pin.txt")
MODE=build
if [ "${1:-}" = "--check" ] || [ "${1:-}" = "--write-stamp" ]; then
  MODE=$1
  shift
fi
OUT=${1:-"$ROOT/dist/native/$(uname -s | tr '[:upper:]' '[:lower:]')-$(uname -m)"}
JOBS=${JOBS:-$(nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4)}
CMAKE_ARGS=${CMAKE_ARGS:-""}

case "$(uname -s)" in
  Linux) OS=linux; LIB=libzvec_c_api.so ;;
  Darwin) OS=darwin; LIB=libzvec_c_api.dylib ;;
  MINGW*|MSYS*|CYGWIN*) OS=windows; LIB=zvec_c_api.dll ;;
  *) echo "unsupported OS: $(uname -s)" >&2; exit 1 ;;
esac

hash_stdin() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum -
  else
    shasum -a 256 -
  fi
}

key() {
  local files
  files=$(cd "$ROOT" && { printf '%s\n' "$PIN"; if command -v sha256sum >/dev/null 2>&1; then
      sha256sum native/patches/*.patch native/build.sh
    else
      shasum -a 256 native/patches/*.patch native/build.sh
    fi; } | hash_stdin | cut -d' ' -f1)
  printf '%s-%s-%s\n' "$OS" "$(uname -m)" "$files"
}
KEY=$(key)

if [ "$MODE" = --check ]; then
  [ -f "$OUT/.stamp" ] && [ "$(cat "$OUT/.stamp")" = "$KEY" ]
  exit $?
fi
if [ "$MODE" = --write-stamp ]; then
  mkdir -p "$OUT"
  [ -f "$OUT/$LIB" ] || { echo "missing $OUT/$LIB" >&2; exit 1; }
  printf '%s\n' "$KEY" > "$OUT/.stamp"
  echo "stamped $OUT ($KEY)"
  exit 0
fi

SRC=${ZVEC_SOURCE_DIR:-"$ROOT/.cache/zvec-$PIN"}
BUILD="$SRC/build-native"
if [ ! -d "$SRC/.git" ]; then
  git clone --filter=blob:none https://github.com/alibaba/zvec.git "$SRC"
fi
git -C "$SRC" checkout -f "$PIN"
git -C "$SRC" submodule update --init --recursive

for patch in "$ROOT"/native/patches/*.patch; do
  if git -C "$SRC" apply --reverse --check "$patch" 2>/dev/null; then
    continue
  fi
  git -C "$SRC" apply --check "$patch"
  git -C "$SRC" apply "$patch"
done

LAUNCHER=()
if command -v ccache >/dev/null 2>&1; then
  LAUNCHER=(-DCMAKE_CXX_COMPILER_LAUNCHER=ccache)
fi

cmake -S "$SRC" -B "$BUILD" -G Ninja \
  -DCMAKE_BUILD_TYPE=Release \
  -DBUILD_TESTING=OFF \
  -DZVEC_SKIP_TESTS=ON \
  -DCMAKE_POLICY_VERSION_MINIMUM=3.5 \
  "${LAUNCHER[@]}" $CMAKE_ARGS
cmake --build "$BUILD" -j "$JOBS" --target zvec_c_api

mkdir -p "$OUT"
if [ -f "$BUILD/lib/$LIB" ]; then
  cp "$BUILD/lib/$LIB" "$OUT/"
elif [ -f "$BUILD/bin/$LIB" ]; then
  cp "$BUILD/bin/$LIB" "$OUT/"
else
  echo "cannot find $LIB under $BUILD" >&2
  exit 1
fi
if [ "$OS" = windows ]; then
  for candidate in "$BUILD/lib/zvec_c_api.lib" "$BUILD/bin/zvec_c_api.lib"; do
    [ -f "$candidate" ] && cp "$candidate" "$OUT/"
  done
fi
printf '%s\n' "$KEY" > "$OUT/.stamp"
"$ROOT/native/verify.sh" "$OUT"
echo "native profile: $OUT/$LIB"
echo "export ZVEC_LIB_DIR=$OUT"
