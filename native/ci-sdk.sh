#!/usr/bin/env bash
# Build the patched SDK for a release target and export ZVEC_LIB_DIR.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
TARGET=${1:?usage: ci-sdk.sh <target>}
cd "$ROOT"

case "$TARGET" in
  linux-*)
    OUT="$ROOT/dist/native/linux-x86_64"
    if ! bash native/build.sh --check "$OUT"; then
      docker run --rm --volume "$ROOT:/work" --workdir /work ubuntu:20.04 bash -euc '
        apt-get update
        DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
          ca-certificates git ninja-build build-essential python3-pip ccache patch gcc-10 g++-10
        pip3 install --no-cache-dir cmake==3.31.6
        export CC=gcc-10 CXX=g++-10
        JOBS=$(nproc) bash native/build.sh dist/native/linux-x86_64
      '
      sudo chown -R "$(id -u):$(id -g)" "$OUT" .cache 2>/dev/null || true
    fi
    ;;
  darwin-*)
    OUT="$ROOT/dist/native/darwin-$(uname -m)"
    bash native/build.sh --check "$OUT" || bash native/build.sh "$OUT"
    ;;
  win32-*)
    OUT="$ROOT/dist/native/windows-x86_64"
    bash native/build.sh --check "$OUT" || bash native/build.sh "$OUT"
    ;;
  *)
    echo "unsupported release target: $TARGET" >&2
    exit 1
    ;;
esac

echo "ZVEC_LIB_DIR=$OUT" >> "${GITHUB_ENV:-/dev/stdout}"
echo "patched zvec SDK: $OUT"
