#!/usr/bin/env bash
# Build, restore, or validate the pinned native zvec profile.
#
#   native/build.sh [output-dir]          build or reuse the profile cache
#   native/build.sh --check [output-dir]  validate a staged SDK and exact fingerprint
#   native/build.sh --check-profile [out] validate a named release profile
#   native/build.sh --restore [output-dir] stage a valid shared SDK cache
#   native/build.sh --write-stamp [out]   stamp a verified existing library
#   native/build.sh --fingerprint         print the effective profile key
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
PIN=$(cat "$ROOT/native/zvec-pin.txt")
MODE=build
case "${1:-}" in
  --check|--check-profile|--restore|--write-stamp|--fingerprint)
    MODE=$1
    shift
    ;;
esac
OUT=${1:-"$ROOT/dist/native/$(uname -s | tr '[:upper:]' '[:lower:]')-$(uname -m)"}
JOBS=${JOBS:-$(nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4)}
CMAKE_ARGS=${CMAKE_ARGS:-""}
BUILD_ENV_VARS=(
  PATH PATHEXT CC CXX AR RANLIB AS LD
  CFLAGS CXXFLAGS CPPFLAGS LDFLAGS
  CPATH C_INCLUDE_PATH CPLUS_INCLUDE_PATH OBJC_INCLUDE_PATH
  LIBRARY_PATH LD_LIBRARY_PATH DYLD_LIBRARY_PATH INCLUDE
  CMAKE_PREFIX_PATH CMAKE_INCLUDE_PATH CMAKE_LIBRARY_PATH CMAKE_PROGRAM_PATH
  CMAKE_FRAMEWORK_PATH CMAKE_FIND_ROOT_PATH CMAKE_GENERATOR
  CMAKE_C_COMPILER CMAKE_CXX_COMPILER CMAKE_TOOLCHAIN_FILE CMAKE_SYSROOT
  CMAKE_AR CMAKE_RANLIB CMAKE_MAKE_PROGRAM CMAKE_BUILD_TYPE CMAKE_INSTALL_PREFIX
  CMAKE_OSX_SYSROOT CMAKE_OSX_ARCHITECTURES CMAKE_OSX_DEPLOYMENT_TARGET
  SDKROOT ARCHFLAGS MACOSX_DEPLOYMENT_TARGET DEVELOPER_DIR SOURCE_DATE_EPOCH
  WindowsSdkDir WindowsSDKVersion VCToolsInstallDir UniversalCRTSdkDir UCRTVersion
  OpenSSL_ROOT OPENSSL_ROOT_DIR
  PKG_CONFIG PKG_CONFIG_PATH PKG_CONFIG_LIBDIR PKG_CONFIG_SYSROOT_DIR
  COMPILER_PATH GCC_EXEC_PREFIX VSCMD_VER VCToolsVersion MSYSTEM
)

case "$(uname -s)" in
  Linux) OS=linux; LIB=libzvec_c_api.so ;;
  Darwin) OS=darwin; LIB=libzvec_c_api.dylib ;;
  MINGW*|MSYS*|CYGWIN*) OS=windows; LIB=zvec_c_api.dll ;;
  *) echo "unsupported OS: $(uname -s)" >&2; exit 1 ;;
esac

CACHE_ROOT=${ZVEC_NATIVE_CACHE_ROOT:-"${XDG_CACHE_HOME:-$HOME/.cache}/zvec-grep/native-v2"}
mkdir -p "$CACHE_ROOT"
CACHE_ROOT=$(cd "$CACHE_ROOT" && pwd -P)

hash_stdin() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum -
  else
    shasum -a 256 -
  fi
}

hash_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

first_line() {
  "$1" --version 2>&1 | sed -n '1p'
}

ccache_signature() {
  if command -v ccache >/dev/null 2>&1; then
    local path
    path=$(command -v ccache)
    printf 'ccache-path=%s\n' "$path"
    ccache --version 2>&1 | sed -n '1p'
    if [ -f "$path" ]; then
      printf 'ccache-sha256=%s\n' "$(hash_file "$path")"
    fi
    ccache --show-config 2>&1 | sed -E \
      -e 's/^\([^)]*\)[[:space:]]+//' \
      -e '/^(cache_dir|temporary_dir)[[:space:]]*=/d'
  else
    printf 'ccache=disabled\n'
  fi
}

tool_signature() {
  local label=$1 value=$2 token resolved
  printf '%s=%s\n' "$label" "$value"
  token=${value%% *}
  if [ "$(basename "$token")" = ccache ] || [ "$(basename "$token")" = sccache ]; then
    value=${value#* }
    token=${value%% *}
  fi
  if command -v "$token" >/dev/null 2>&1; then
    resolved=$(command -v "$token")
    printf '%s-path=%s\n' "$label" "$resolved"
    if [ -f "$resolved" ]; then
      printf '%s-sha256=%s\n' "$label" "$(hash_file "$resolved")"
    fi
    first_line "$token" || true
    "$token" -dumpmachine 2>/dev/null || true
    "$token" -print-sysroot 2>/dev/null || true
  else
    printf '%s-unresolved=1\n' "$label"
  fi
}

source_key() {
  {
    printf 'native-source-cache-format=3\npin=%s\n' "$PIN"
    (cd "$ROOT" && {
      if command -v sha256sum >/dev/null 2>&1; then
        sha256sum native/patches/*.patch native/build.sh native/ci-sdk.sh native/verify.sh
      else
        shasum -a 256 native/patches/*.patch native/build.sh native/ci-sdk.sh native/verify.sh
      fi
    })
  } | hash_stdin | cut -d' ' -f1
}

SOURCE_KEY=$(source_key)
PROFILE_LABEL=${ZVEC_NATIVE_PROFILE:-default}
PROFILE_SOURCE_OVERRIDE=${ZVEC_SOURCE_DIR:-}
if [ -n "$PROFILE_SOURCE_OVERRIDE" ]; then
  PROFILE_SOURCE_OVERRIDE=$(python3 -c 'import os,sys; print(os.path.realpath(sys.argv[1]))' "$PROFILE_SOURCE_OVERRIDE")
fi
EFFECTIVE_TOOLCHAIN_FILE=${CMAKE_TOOLCHAIN_FILE:-}
for arg in $CMAKE_ARGS; do
  case "$arg" in
    -DCMAKE_TOOLCHAIN_FILE=*|-DCMAKE_TOOLCHAIN_FILE:*) EFFECTIVE_TOOLCHAIN_FILE=${arg#*=} ;;
  esac
done
TOOLCHAIN_FILE_KEY=none
if [ -n "$EFFECTIVE_TOOLCHAIN_FILE" ]; then
  if [ -f "$EFFECTIVE_TOOLCHAIN_FILE" ]; then
    TOOLCHAIN_FILE_KEY="$EFFECTIVE_TOOLCHAIN_FILE:$(hash_file "$EFFECTIVE_TOOLCHAIN_FILE")"
  else
    TOOLCHAIN_FILE_KEY="$EFFECTIVE_TOOLCHAIN_FILE:missing"
  fi
fi
CMAKE_ARGS_FILE_KEY=$(
  {
    for arg in $CMAKE_ARGS; do
      case "$arg" in
        -D*=*)
          value=${arg#*=}
          if [ -f "$value" ]; then
            printf '%s=%s\n' "$value" "$(hash_file "$value")"
          fi
          ;;
      esac
    done
  } | hash_stdin | cut -d' ' -f1
)
TOOL_KEY=$(
  {
    tool_signature cc "${CC:-cc}"
    tool_signature cxx "${CXX:-c++}"
    tool_signature ar "${AR:-ar}"
    tool_signature ranlib "${RANLIB:-ranlib}"
    tool_signature as "${AS:-as}"
    tool_signature ld "${LD:-ld}"
    tool_signature pkg-config "${PKG_CONFIG:-pkg-config}"
    pkg-config --modversion openssl 2>/dev/null || true
    tool_signature cmake cmake
    tool_signature ninja ninja
    tool_signature patch patch
    tool_signature git git
    ccache_signature
  } | hash_stdin | cut -d' ' -f1
)
CONFIG_KEY=$(
  {
    printf 'native-profile-config=2\nsource=%s\nsource-override=%s\nplatform=%s\narch=%s\nprofile=%s\n' \
      "$SOURCE_KEY" "$PROFILE_SOURCE_OVERRIDE" "$OS" "$(uname -m)" "$PROFILE_LABEL"
    printf 'cmake-args=%s\n' "$CMAKE_ARGS"
    for name in "${BUILD_ENV_VARS[@]}"; do
      printf '%s=%s\n' "$name" "${!name:-}"
    done
    printf 'toolchain-file=%s\ncmake-arg-files=%s\ntool-identity=%s\n' \
      "$TOOLCHAIN_FILE_KEY" "$CMAKE_ARGS_FILE_KEY" "$TOOL_KEY"
  } | hash_stdin | cut -d' ' -f1
)

profile_key() {
  {
    printf 'native-cache-format=3\npin=%s\nsource-key=%s\nconfig-key=%s\n' "$PIN" "$SOURCE_KEY" "$CONFIG_KEY"
    printf 'platform=%s\narch=%s\n' "$OS" "$(uname -m)"
    printf 'requested-profile=%s\nsource-override=%s\n' "$PROFILE_LABEL" "$PROFILE_SOURCE_OVERRIDE"
    printf 'cmake-args=%s\ncc=%s\ncxx=%s\ncflags=%s\ncxxflags=%s\ncppflags=%s\nldflags=%s\n' \
      "$CMAKE_ARGS" "${CC:-cc}" "${CXX:-c++}" "${CFLAGS:-}" "${CXXFLAGS:-}" "${CPPFLAGS:-}" "${LDFLAGS:-}"
    for name in CMAKE_GENERATOR CMAKE_C_COMPILER CMAKE_CXX_COMPILER CMAKE_TOOLCHAIN_FILE CMAKE_SYSROOT \
      VSCMD_VER VCToolsVersion MSYSTEM; do
      printf '%s=%s\n' "$name" "${!name:-}"
    done
    if [ "$OS" = linux ]; then
      sed -n -E '/^(ID|VERSION_ID)=/p' /etc/os-release 2>/dev/null || true
      getconf GNU_LIBC_VERSION 2>/dev/null || true
    elif [ "$OS" = darwin ]; then
      sw_vers -productVersion 2>/dev/null || true
    fi
    printf 'tool-identity=%s\n' "$TOOL_KEY"
  } | hash_stdin | cut -d' ' -f1
}

KEY=$(profile_key)
if [ "$MODE" = build ] && [ "$OS" = linux ]; then
  HOST_GLIBC=$(getconf GNU_LIBC_VERSION 2>/dev/null | sed -n 's/^glibc //p')
  if [ -n "$HOST_GLIBC" ] && [[ "$CMAKE_ARGS" != *CMAKE_TOOLCHAIN_FILE* && "$CMAKE_ARGS" != *CMAKE_SYSROOT* ]]; then
    MAX_GLIBC=$(printf '%s\n2.31\n' "$HOST_GLIBC" | sort -V | tail -n1)
    if [ "$MAX_GLIBC" != 2.31 ]; then
      echo "host glibc $HOST_GLIBC exceeds the native SDK target (2.31); use native/ci-sdk.sh linux-x64-gnu or supply a 2.31 sysroot/toolchain" >&2
      exit 2
    fi
  fi
fi
PROFILE_DIR="$CACHE_ROOT/profiles/$KEY"
ARTIFACT_DIR="$CACHE_ROOT/artifacts/$KEY"
LOCK_DIR="$CACHE_ROOT/locks"
OUT_ABS=$(python3 -c 'import os,sys; print(os.path.realpath(sys.argv[1]))' "$OUT")
OUTPUT_LOCK_ID=${ZVEC_NATIVE_OUTPUT_NAMESPACE:-$OUT_ABS}
OUT_LOCK_KEY=$(printf '%s' "$OUTPUT_LOCK_ID" | hash_stdin | cut -d' ' -f1)

artifact_digest() {
  local dir=$1 file
  local files=("$dir/$LIB")
  if [ "$OS" = windows ]; then
    [ -s "$dir/zvec_c_api.lib" ] || return 1
    files+=("$dir/zvec_c_api.lib")
  fi
  for file in "${files[@]}"; do
    [ -s "$file" ] || return 1
    printf '%s %s\n' "$(basename "$file")" "$(hash_file "$file")"
  done | hash_stdin | cut -d' ' -f1
}

read_stamp() {
  local dir=$1
  IFS= read -r STAMP_KEY < "$dir/.stamp" || true
  IFS= read -r STAMP_DIGEST < <(sed -n '2p' "$dir/.stamp") || true
  IFS= read -r STAMP_SOURCE < <(sed -n '3p' "$dir/.stamp") || true
  IFS= read -r STAMP_PROFILE < <(sed -n '4p' "$dir/.stamp") || true
  IFS= read -r STAMP_CONFIG < <(sed -n '5p' "$dir/.stamp") || true
}

valid_artifact() {
  local dir=$1 actual_digest
  [ -f "$dir/.stamp" ] || return 1
  actual_digest=$(artifact_digest "$dir") || return 1
  read_stamp "$dir"
  [ "$STAMP_KEY" = "$KEY" ] && [ "$STAMP_DIGEST" = "$actual_digest" ] \
    && [ "$STAMP_SOURCE" = "$SOURCE_KEY" ] && [ "$STAMP_PROFILE" = "$PROFILE_LABEL" ] \
    && [ "$STAMP_CONFIG" = "$CONFIG_KEY" ]
}

valid_profile_artifact() {
  local dir=$1 actual_digest
  [ -f "$dir/.stamp" ] || return 1
  actual_digest=$(artifact_digest "$dir") || return 1
  read_stamp "$dir"
  [ "$STAMP_DIGEST" = "$actual_digest" ] && [ "$STAMP_SOURCE" = "$SOURCE_KEY" ] \
    && [ "$STAMP_PROFILE" = "$PROFILE_LABEL" ] && [ "$STAMP_CONFIG" = "$CONFIG_KEY" ]
}

write_stamp() {
  local dir=$1 digest tmp
  digest=$(artifact_digest "$dir") || { echo "missing or empty native library in $dir" >&2; return 1; }
  tmp="$dir/.stamp.tmp.$$"
  printf '%s\n%s\n%s\n%s\n%s\n' "$KEY" "$digest" "$SOURCE_KEY" "$PROFILE_LABEL" "$CONFIG_KEY" > "$tmp"
  mv -f "$tmp" "$dir/.stamp"
}

install_file() {
  local src=$1 dest=$2 tmp
  tmp="$(dirname "$dest")/.$(basename "$dest").tmp.$$"
  cp "$src" "$tmp"
  chmod 755 "$tmp" 2>/dev/null || true
  mv -f "$tmp" "$dest"
}

publish_to_out() {
  local src_dir=$1
  mkdir -p "$OUT"
  [ -f "$src_dir/$LIB" ] || return 1
  # Invalidate first so an interrupted copy cannot leave a success marker.
  rm -f "$OUT/.stamp"
  install_file "$src_dir/$LIB" "$OUT/$LIB"
  if [ "$OS" = windows ]; then
    install_file "$src_dir/zvec_c_api.lib" "$OUT/zvec_c_api.lib"
  else
    rm -f "$OUT/zvec_c_api.lib"
  fi
  "$ROOT/native/verify.sh" "$OUT"
  write_stamp "$OUT"
}

if [ "$MODE" = --fingerprint ]; then
  printf '%s\n' "$KEY"
  exit 0
fi
if [ "$MODE" = --check ]; then
  valid_artifact "$OUT"
  exit $?
fi
if [ "$MODE" = --check-profile ]; then
  if valid_profile_artifact "$OUT"; then
    "$ROOT/native/verify.sh" "$OUT"
    exit $?
  fi
  exit 1
fi

# Serialize mutable source/build state per profile. A separate output lock
# protects the compatibility staging directory when two profiles publish to it.
if [ "${ZVEC_NATIVE_LOCKED_KEY:-}" != "$KEY" ] || [ "${ZVEC_NATIVE_LOCKED_OUT:-}" != "$OUT_LOCK_KEY" ]; then
  LOCKS=("$LOCK_DIR/profile-$KEY.lock" "$LOCK_DIR/output-$OUT_LOCK_KEY.lock")
  if [ -n "${ZVEC_SOURCE_DIR:-}" ]; then
    SOURCE_KEY=$(printf '%s' "$ZVEC_SOURCE_DIR" | hash_stdin | cut -d' ' -f1)
    LOCKS+=("$LOCK_DIR/source-$SOURCE_KEY.lock")
  fi
  REEXEC_ARGS=("$@")
  if [ "$MODE" = --restore ] || [ "$MODE" = --write-stamp ]; then
    REEXEC_ARGS=("$MODE" "${REEXEC_ARGS[@]}")
  fi
  exec python3 "$ROOT/native/cache-lock.py" "${LOCKS[@]}" -- \
    env ZVEC_NATIVE_LOCKED_KEY="$KEY" ZVEC_NATIVE_LOCKED_OUT="$OUT_LOCK_KEY" \
    "$ROOT/native/build.sh" "${REEXEC_ARGS[@]}"
fi

if [ "$MODE" = --restore ]; then
  if valid_artifact "$OUT"; then
    exit 0
  fi
  if valid_artifact "$ARTIFACT_DIR"; then
    publish_to_out "$ARTIFACT_DIR"
    echo "restored native SDK profile $KEY from shared cache"
    exit 0
  fi
  exit 1
fi

if [ "$MODE" = --write-stamp ]; then
  [ -f "$OUT/$LIB" ] || { echo "missing $OUT/$LIB" >&2; exit 1; }
  "$ROOT/native/verify.sh" "$OUT"
  write_stamp "$OUT"
  echo "stamped $OUT ($KEY)"
  exit 0
fi

# Reuse the validated immutable SDK before configuring or compiling C++.
if valid_artifact "$ARTIFACT_DIR"; then
  publish_to_out "$ARTIFACT_DIR"
  echo "reused native SDK profile $KEY"
  echo "export ZVEC_LIB_DIR=$OUT"
  exit 0
fi

SRC=${ZVEC_SOURCE_DIR:-"$PROFILE_DIR/source"}
BUILD="$PROFILE_DIR/build"
mkdir -p "$(dirname "$SRC")" "$PROFILE_DIR" "$ARTIFACT_DIR" "$CACHE_ROOT/ccache"
if [ ! -d "$SRC/.git" ]; then
  git clone --filter=blob:none https://github.com/alibaba/zvec.git "$SRC"
fi
git -C "$SRC" checkout -f "$PIN"
git -C "$SRC" submodule update --init --recursive --force
# The CMake/Ninja tree is outside the checkout and survives source reset/patching.
git -C "$SRC" clean -fd -e build-native

# Arrow 21 bundles Boost 1.88, whose locale CMake fails with CMake >= 3.31
# ("source_group ... is not a prefix"). Backport apache/arrow#55749.
ARROW_CMAKE=$(find "$SRC/thirdparty/arrow" -path '*/cpp/cmake_modules/ThirdpartyToolchain.cmake' 2>/dev/null | sed -n '1p')
if [ -n "$ARROW_CMAKE" ] && ! grep -q 'boost-locale-source-group' "$ARROW_CMAKE"; then
  cat > "$(dirname "$ARROW_CMAKE")/boost-locale-source-group.patch" <<'BOOST_PATCH'
--- a/libs/locale/CMakeLists.txt
+++ b/libs/locale/CMakeLists.txt
@@ -232,9 +232,10 @@ list(FILTER sources_src INCLUDE REGEX "^src/")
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
old = """  message(STATUS \"Building from source\")

  fetchcontent_declare(boost
                       ${FC_DECLARE_COMMON_OPTIONS} OVERRIDE_FIND_PACKAGE
                       URL ${BOOST_SOURCE_URL}"""
new = """  message(STATUS \"Building from source\")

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

# RaBitQ 0.3.8 uses _mm512_storeu_epi32, which GCC 9 does not declare.
RABITQ=$(find "$SRC/thirdparty/RaBitQ-Library" -name fastscan_avx512.cpp 2>/dev/null | sed -n '1p')
if [ -n "$RABITQ" ]; then
  sed -i 's/_mm512_storeu_epi32/_mm512_storeu_si512/g' "$RABITQ"
fi

for patch in "$ROOT"/native/patches/*.patch; do
  # The ordered patch stack includes exact zero-context API replacements. The
  # source commit is pinned and the removed lines must still match exactly.
  if git -C "$SRC" apply --unidiff-zero --reverse --check "$patch" 2>/dev/null; then
    continue
  fi
  git -C "$SRC" apply --unidiff-zero --check "$patch"
  git -C "$SRC" apply --unidiff-zero "$patch"
done

# ExternalProject does not track edits in its source directory. Invalidate
# Arrow build/install stamps when an Arrow patch profile is selected.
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
  if [ ! -f "$ARROW_PATCH_STAMP" ] || [ "$(cat "$ARROW_PATCH_STAMP")" != "$ARROW_PATCH_HASH" ]; then
    rm -f "$BUILD/thirdparty/arrow/arrow/src/ARROW.BUILD-stamp/ARROW.BUILD-build" \
      "$BUILD/thirdparty/arrow/arrow/src/ARROW.BUILD-stamp/ARROW.BUILD-install" \
      "$BUILD/thirdparty/arrow/arrow/src/ARROW.BUILD-stamp/ARROW.BUILD-done" \
      "$BUILD/thirdparty/arrow/CMakeFiles/ARROW.BUILD-complete"
    ARROW_PATCHES_CHANGED=1
  fi
fi

LAUNCHER=()
if command -v ccache >/dev/null 2>&1; then
  export CCACHE_DIR=${CCACHE_DIR:-"$CACHE_ROOT/ccache"}
  LAUNCHER=(-DCMAKE_C_COMPILER_LAUNCHER=ccache -DCMAKE_CXX_COMPILER_LAUNCHER=ccache)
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

BUILT_LIB=""
if [ -f "$BUILD/lib/$LIB" ]; then
  BUILT_LIB="$BUILD/lib/$LIB"
elif [ -f "$BUILD/bin/$LIB" ]; then
  BUILT_LIB="$BUILD/bin/$LIB"
fi
[ -n "$BUILT_LIB" ] || { echo "cannot find $LIB under $BUILD" >&2; exit 1; }

mkdir -p "$ARTIFACT_DIR"
rm -f "$ARTIFACT_DIR/.stamp"
install_file "$BUILT_LIB" "$ARTIFACT_DIR/$LIB"
if [ "$OS" = windows ]; then
  for candidate in "$BUILD/lib/zvec_c_api.lib" "$BUILD/bin/zvec_c_api.lib"; do
    if [ -f "$candidate" ]; then
      install_file "$candidate" "$ARTIFACT_DIR/zvec_c_api.lib"
      break
    fi
  done
fi
"$ROOT/native/verify.sh" "$ARTIFACT_DIR"
write_stamp "$ARTIFACT_DIR"
publish_to_out "$ARTIFACT_DIR"
echo "native profile: $OUT/$LIB"
echo "native cache profile: $PROFILE_DIR"
echo "export ZVEC_LIB_DIR=$OUT"
