#!/usr/bin/env bash
# Build or restore the release-target SDK and export ZVEC_LIB_DIR.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
TARGET=${1:?usage: native/ci-sdk.sh <target>}
cd "$ROOT"

CACHE_ROOT=${ZVEC_NATIVE_CACHE_ROOT:-"${XDG_CACHE_HOME:-$HOME/.cache}/zvec-grep/native-v2"}
mkdir -p "$CACHE_ROOT"
CACHE_ROOT=$(cd "$CACHE_ROOT" && pwd -P)
LINUX_PROFILE=linux-x86_64-glibc231-ubuntu20.04-gcc10-cmake3.31.6-static-openssl
LINUX_CMAKE_ARGS='-DOPENSSL_USE_STATIC_LIBS=ON -DOPENSSL_CRYPTO_LIBRARY=/usr/lib/x86_64-linux-gnu/libcrypto.a -DOPENSSL_SSL_LIBRARY=/usr/lib/x86_64-linux-gnu/libssl.a'

case "$TARGET" in
  linux-*)
    OUT="$ROOT/dist/native/linux-x86_64"
    if ! ZVEC_SOURCE_DIR= CC=gcc-10 CXX=g++-10 CFLAGS= CXXFLAGS= CPPFLAGS= LDFLAGS= \
      CMAKE_GENERATOR= CMAKE_C_COMPILER= CMAKE_CXX_COMPILER= CMAKE_TOOLCHAIN_FILE= CMAKE_SYSROOT= \
      ZVEC_NATIVE_PROFILE="$LINUX_PROFILE" CMAKE_ARGS="$LINUX_CMAKE_ARGS" \
      bash native/build.sh --check-profile "$OUT"; then
      docker run --rm --network host \
        --volume "$ROOT:/work" \
        --volume "$CACHE_ROOT:/root/.cache/zvec-grep/native-v2" \
        --workdir /work \
        --env BUILD_UID="$(id -u)" \
        --env BUILD_GID="$(id -g)" \
        --env ZVEC_NATIVE_OUTPUT_NAMESPACE="$OUT" \
        --env CMAKE_ARGS="$LINUX_CMAKE_ARGS" \
        ubuntu:20.04 bash -euc '
          apt-get update
          DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
            ca-certificates git ninja-build build-essential python3-pip ccache patch gcc-10 g++-10 libssl-dev pkg-config
          pip3 install --no-cache-dir cmake==3.31.6
          if [ "$BUILD_UID" = 0 ]; then
            run_env=(env HOME=/root PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
              CC=gcc-10 CXX=g++-10 ZVEC_NATIVE_PROFILE=linux-x86_64-glibc231-ubuntu20.04-gcc10-cmake3.31.6-static-openssl \
              ZVEC_NATIVE_CACHE_ROOT=/root/.cache/zvec-grep/native-v2 CCACHE_DIR=/root/.cache/zvec-grep/native-v2/ccache \
              ZVEC_NATIVE_OUTPUT_NAMESPACE="$ZVEC_NATIVE_OUTPUT_NAMESPACE" \
              CMAKE_ARGS="$CMAKE_ARGS" \
              JOBS="$(nproc)")
            "${run_env[@]}" bash native/build.sh dist/native/linux-x86_64
          else
            if ! getent group "$BUILD_GID" >/dev/null; then groupadd -g "$BUILD_GID" native-builder; fi
            useradd -m -u "$BUILD_UID" -g "$BUILD_GID" builder
            runuser -u builder -- env HOME=/home/builder PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
              CC=gcc-10 CXX=g++-10 ZVEC_NATIVE_PROFILE=linux-x86_64-glibc231-ubuntu20.04-gcc10-cmake3.31.6-static-openssl \
              ZVEC_NATIVE_CACHE_ROOT=/root/.cache/zvec-grep/native-v2 CCACHE_DIR=/root/.cache/zvec-grep/native-v2/ccache \
              ZVEC_NATIVE_OUTPUT_NAMESPACE="$ZVEC_NATIVE_OUTPUT_NAMESPACE" \
              CMAKE_ARGS="$CMAKE_ARGS" \
              JOBS="$(nproc)" bash native/build.sh dist/native/linux-x86_64
          fi
        '
    fi
    ;;
  darwin-*)
    OUT="$ROOT/dist/native/darwin-$(uname -m)"
    bash native/build.sh "$OUT"
    ;;
  win32-*)
    OUT="$ROOT/dist/native/windows-x86_64"
    bash native/build.sh "$OUT"
    ;;
  *)
    echo "unsupported release target: $TARGET" >&2
    exit 1
    ;;
esac

case "$TARGET" in
  linux-*)
    # Validate the profile/source stamp and release ABI independently of host GCC.
    ZVEC_SOURCE_DIR= CC=gcc-10 CXX=g++-10 CFLAGS= CXXFLAGS= CPPFLAGS= LDFLAGS= \
      CMAKE_GENERATOR= CMAKE_C_COMPILER= CMAKE_CXX_COMPILER= CMAKE_TOOLCHAIN_FILE= CMAKE_SYSROOT= \
      ZVEC_NATIVE_PROFILE="$LINUX_PROFILE" CMAKE_ARGS="$LINUX_CMAKE_ARGS" \
      bash native/build.sh --check-profile "$OUT"
    ;;
  *)
    bash native/build.sh --check "$OUT"
    bash native/verify.sh "$OUT"
    ;;
esac
echo "ZVEC_LIB_DIR=$OUT" >> "${GITHUB_ENV:-/dev/stdout}"
echo "patched zvec SDK: $OUT"
