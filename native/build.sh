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
# Reset tracked submodule files too: native patches can touch vendored sources,
# and submodule update alone leaves same-commit worktree edits in place.
git -C "$SRC" submodule update --init --recursive --force
# Remove untracked files added by a previous patch attempt while keeping the
# incremental CMake/Ninja build directory for fast retries.
git -C "$SRC" clean -fd -e build-native

# Arrow 21 bundles Boost 1.88, whose locale CMake fails with CMake >= 3.31
# ("source_group ... is not a prefix"). Backport apache/arrow#55749.
ARROW_CMAKE=$(find "$SRC/thirdparty/arrow" -path '*/cpp/cmake_modules/ThirdpartyToolchain.cmake' 2>/dev/null | head -1)
if [ -n "$ARROW_CMAKE" ] && ! grep -q 'boost-locale-source-group' "$ARROW_CMAKE"; then
  cat > "$(dirname "$ARROW_CMAKE")/boost-locale-source-group.patch" <<'BOOST_PATCH'
--- a/libs/locale/CMakeLists.txt
+++ b/libs/locale/CMakeLists.txt
@@ -232,9 +232,10 @@
 list(FILTER sources_src INCLUDE REGEX "^src/")
 set(sources_inc ${sources})
 list(FILTER sources_inc EXCLUDE REGEX "^src/")
+list(REMOVE_ITEM sources_inc "${CMAKE_CURRENT_SOURCE_DIR}/include/boost/locale.hpp")
+source_group("headers" FILES "include/boost/locale.hpp")
 source_group(TREE "${CMAKE_CURRENT_SOURCE_DIR}/src" PREFIX "sources" FILES ${sources_src})
 source_group(TREE "${CMAKE_CURRENT_SOURCE_DIR}/include/boost/locale" PREFIX "headers" FILES ${sources_inc})
-source_group("headers" FILES "include/boost/locale.hpp")
 
 message(STATUS "Boost.Locale: "
   "iconv ${BOOST_LOCALE_ENABLE_ICONV}, "
BOOST_PATCH
  python3 - "$ARROW_CMAKE" <<'PATCH_CMAKE'
import pathlib, sys
path = pathlib.Path(sys.argv[1])
text = path.read_text()
old = """  message(STATUS "Building from source")

  fetchcontent_declare(boost
                       ${FC_DECLARE_COMMON_OPTIONS} OVERRIDE_FIND_PACKAGE
                       URL ${BOOST_SOURCE_URL}"""
new = """  message(STATUS "Building from source")

  find_program(PATCH patch)
  set(BOOST_PATCH_COMMAND)
  if(PATCH)
    set(BOOST_PATCH_COMMAND ${PATCH} -p1 -i
                            ${CMAKE_CURRENT_LIST_DIR}/boost-locale-source-group.patch)
  endif()

  fetchcontent_declare(boost
                       ${FC_DECLARE_COMMON_OPTIONS} OVERRIDE_FIND_PACKAGE
                       PATCH_COMMAND ${BOOST_PATCH_COMMAND}
                       URL ${BOOST_SOURCE_URL}"""
assert text.count(old) == 1
path.write_text(text.replace(old, new))
PATCH_CMAKE
fi

# RaBitQ 0.3.8 uses _mm512_storeu_epi32, which GCC 9 (Ubuntu 20.04) does
# not declare. The si512 form has the same signature.
RABITQ=$(find "$SRC/thirdparty/RaBitQ-Library" -name fastscan_avx512.cpp 2>/dev/null | head -1)
if [ -n "$RABITQ" ]; then
  sed -i 's/_mm512_storeu_epi32/_mm512_storeu_si512/g' "$RABITQ"
fi

for patch in "$ROOT"/native/patches/*.patch; do
  if git -C "$SRC" apply --reverse --check "$patch" 2>/dev/null; then
    continue
  fi
  git -C "$SRC" apply --check "$patch"
  git -C "$SRC" apply "$patch"
done

# ExternalProject does not track edits in its source directory. If a native
# patch changes Arrow, invalidate its build/install stamps so the patched IPC
# reader is compiled and installed before zvec is built. Keep this keyed by the
# Arrow-specific patch contents to preserve incremental builds otherwise.
ARROW_PATCHES=()
for patch in "$ROOT"/native/patches/*.patch; do
  if grep -q '^diff --git a/thirdparty/arrow/' "$patch"; then
    ARROW_PATCHES+=("$patch")
  fi
done
ARROW_PATCHES_CHANGED=0
if [ "${#ARROW_PATCHES[@]}" -gt 0 ]; then
  ARROW_PATCH_HASH=$(
    { for patch in "${ARROW_PATCHES[@]}"; do printf '%s\n' "$patch"; cat "$patch"; done; } |
      hash_stdin | cut -d' ' -f1
  )
  ARROW_PATCH_STAMP="$BUILD/.zvec-arrow-patch-hash"
  if [ ! -f "$ARROW_PATCH_STAMP" ] ||
     [ "$(cat "$ARROW_PATCH_STAMP")" != "$ARROW_PATCH_HASH" ]; then
    rm -f "$BUILD/thirdparty/arrow/arrow/src/ARROW.BUILD-stamp/ARROW.BUILD-build" \
      "$BUILD/thirdparty/arrow/arrow/src/ARROW.BUILD-stamp/ARROW.BUILD-install" \
      "$BUILD/thirdparty/arrow/arrow/src/ARROW.BUILD-stamp/ARROW.BUILD-done" \
      "$BUILD/thirdparty/arrow/CMakeFiles/ARROW.BUILD-complete"
    ARROW_PATCHES_CHANGED=1
  fi
fi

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
if [ "$ARROW_PATCHES_CHANGED" -eq 1 ]; then
  printf '%s\n' "$ARROW_PATCH_HASH" > "$ARROW_PATCH_STAMP"
fi

mkdir -p "$OUT"
# Install atomically (temp file + rename in the same directory): a plain
# `cp` truncates the destination in place, so a test/binary process that
# has the previous library mapped dies with SIGBUS (BUS_ADRERR at an
# instruction fetch in libzvec_c_api.so text) when an SDK rebuild lands
# while it is running -- the F6 flake. Rename replaces the directory entry
# instead; running processes keep the old inode intact.
install_lib() {
  local src=$1
  local tmp="$OUT/.${LIB}.tmp.$$"
  cp "$src" "$tmp"
  chmod 755 "$tmp" 2>/dev/null || true
  mv -f "$tmp" "$OUT/$LIB"
}
if [ -f "$BUILD/lib/$LIB" ]; then
  install_lib "$BUILD/lib/$LIB"
elif [ -f "$BUILD/bin/$LIB" ]; then
  install_lib "$BUILD/bin/$LIB"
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
