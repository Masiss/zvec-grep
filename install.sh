#!/bin/sh
# Install the zg CLI from a GitHub release asset. No npm, no sudo.
#
#   curl -fsSL https://raw.githubusercontent.com/Masiss/zvec-grep/main/install.sh | sh
#   ./install.sh --version 0.4.0-rc.4 --prefix "$HOME/.local"
#
# Environment:
#   ZG_VERSION            version to install (default: latest release)
#   ZG_PREFIX             install root (default: $HOME/.local)
#   ZG_TARGET             platform target (default: detected)
#   ZG_INSTALL_BASE_URL   asset base URL (default: the GitHub release download URL)
#   ZG_TAG                release tag (default: v$ZG_VERSION)
set -eu

REPO="${ZG_REPO:-Masiss/zvec-grep}"
VERSION="${ZG_VERSION:-}"
if [ -n "${ZG_PREFIX:-}" ]; then
  PREFIX="$ZG_PREFIX"
elif [ "$(id -u)" = "0" ]; then
  PREFIX="/usr/local"
else
  PREFIX="${HOME:-/usr/local}/.local"
fi
TARGET="${ZG_TARGET:-}"
BASE_URL="${ZG_INSTALL_BASE_URL:-}"
TAG="${ZG_TAG:-}"
# Only an explicit override may use plain http or file URLs; the default
# release path stays https so the archive and its checksums share one channel.
PROTO="=https"
if [ -n "$BASE_URL" ]; then
  PROTO="=https,http,file"
fi

die() {
  printf 'install.sh: %s\n' "$*" >&2
  exit 1
}

note() {
  printf '%s\n' "$*"
}

usage() {
  cat <<'EOF'
Install the zg CLI from a GitHub release asset.

  install.sh [--version VERSION] [--prefix DIR] [--target TARGET] [--help]

  --version   release version, for example 0.4.0-rc.4 (default: latest release)
  --prefix    install root; the binary lands in PREFIX/bin/zg (default: $HOME/.local)
  --target    platform target, for example linux-x64-gnu (default: detected)

Environment: ZG_VERSION, ZG_PREFIX, ZG_TARGET, ZG_TAG, ZG_INSTALL_BASE_URL, ZG_REPO
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --version) [ "$#" -ge 2 ] || die "--version needs a value"; VERSION="$2"; shift 2 ;;
    --version=*) VERSION="${1#*=}"; shift ;;
    --prefix) [ "$#" -ge 2 ] || die "--prefix needs a value"; PREFIX="$2"; shift 2 ;;
    --prefix=*) PREFIX="${1#*=}"; shift ;;
    --target) [ "$#" -ge 2 ] || die "--target needs a value"; TARGET="$2"; shift 2 ;;
    --target=*) TARGET="${1#*=}"; shift ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown argument: $1 (try --help)" ;;
  esac
done

need() {
  command -v "$1" >/dev/null 2>&1 || die "required command not found: $1"
}

need uname
need tar
need curl
need mktemp

if command -v sha256sum >/dev/null 2>&1; then
  SHA256="sha256sum"
elif command -v shasum >/dev/null 2>&1; then
  SHA256="shasum -a 256"
else
  die "required command not found: sha256sum (or shasum)"
fi

detect_target() {
  os="$(uname -s)"
  arch="$(uname -m)"
  case "$os" in
    Linux) ;;
    *) die "unsupported operating system: $os (only Linux is published today)" ;;
  esac
  case "$arch" in
    x86_64|amd64) printf '%s' "linux-x64-gnu" ;;
    *) die "unsupported architecture: $arch (only x86_64 Linux is published today)" ;;
  esac
}

# The published binary requires glibc 2.39 (Ubuntu 24.04 baseline).
check_glibc() {
  [ "$TARGET" = "linux-x64-gnu" ] || return 0
  version="$(getconf GNU_LIBC_VERSION 2>/dev/null || true)"
  [ -n "$version" ] || return 0
  current="${version#glibc }"
  major="${current%%.*}"
  rest="${current#*.}"
  minor="${rest%%.*}"
  case "$major$minor" in
    *[!0-9]*) return 0 ;;
  esac
  if [ "$major" -lt 2 ] || { [ "$major" -eq 2 ] && [ "$minor" -lt 39 ]; }; then
    die "glibc $current is too old: this build needs glibc 2.39 (Ubuntu 24.04 or newer)"
  fi
}

release_tag() {
  # Prints the first tag_name from a GitHub releases endpoint. The endpoint may
  # legitimately 404 (no stable release) or list only prereleases, so failures
  # stay silent and the caller decides what they mean.
  curl -fsSL --retry 3 --proto '=https' "$1" 2>/dev/null \
    | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' \
    | head -n 1 || true
}

resolve_version() {
  [ -n "$VERSION" ] && return 0
  need sed
  latest="$(release_tag "https://api.github.com/repos/${REPO}/releases/latest")"
  if [ -z "$latest" ]; then
    # /releases/latest is empty when every release is a prerelease (rc builds).
    latest="$(release_tag "https://api.github.com/repos/${REPO}/releases?per_page=10")"
  fi
  [ -n "$latest" ] || die "cannot determine the latest release of ${REPO}; pass --version"
  TAG="$latest"
  VERSION="${latest#v}"
}

[ -n "$TARGET" ] || TARGET="$(detect_target)"
check_glibc
resolve_version
[ -n "$TAG" ] || TAG="v${VERSION}"

[ -n "$BASE_URL" ] || BASE_URL="https://github.com/${REPO}/releases/download/${TAG}"
archive="zg-${VERSION}-${TARGET}.tar.gz"

work="$(mktemp -d)"
cleanup() { rm -rf "$work"; }
trap cleanup EXIT INT TERM

curl -fsSL --retry 3 --proto "$PROTO" --output "${work}/${archive}" "${BASE_URL}/${archive}" \
  || die "download failed: ${BASE_URL}/${archive}"

if curl -fsSL --retry 3 --proto "$PROTO" --output "${work}/SHA256SUMS" "${BASE_URL}/SHA256SUMS"; then
  ( cd "$work" && $SHA256 -c --ignore-missing SHA256SUMS >/dev/null 2>&1 ) \
    || die "checksum verification failed for ${archive}"
else
  note "warning: no SHA256SUMS in the release; skipping checksum verification" >&2
fi

mkdir -p "$work/unpack"
tar -xzf "${work}/${archive}" -C "$work/unpack" || die "cannot extract ${archive}"
source_dir="$work/unpack/zg-${VERSION}-${TARGET}"
[ -d "$source_dir" ] || die "unexpected archive layout: missing zg-${VERSION}-${TARGET}/"
[ -f "$source_dir/bin/zg" ] || die "unexpected archive layout: missing bin/zg"

dest="$PREFIX/lib/zvec-grep/$VERSION"
mkdir -p "$PREFIX/bin" "$PREFIX/lib/zvec-grep" 2>/dev/null \
  || die "cannot create $PREFIX/bin and $PREFIX/lib/zvec-grep; pass --prefix with a writable directory"
rm -rf "$dest.new"
cp -a "$source_dir" "$dest.new" || die "cannot write to $PREFIX (set --prefix to a writable directory)"
rm -rf "$dest"
mv "$dest.new" "$dest"

link="$PREFIX/bin/zg"
if [ -e "$link" ] && [ ! -L "$link" ]; then
  die "$link already exists and is not a symlink; remove it or pick another --prefix"
fi
ln -sfn "../lib/zvec-grep/$VERSION/bin/zg" "$link"

"$link" --version >/dev/null 2>&1 || die "installed zg does not run; check that glibc is 2.39 or newer"

note "Installed zg ${VERSION} to ${link}"
case ":${PATH:-}:" in
  *":$PREFIX/bin:"*) ;;
  *) note "Add ${PREFIX}/bin to PATH to run zg." ;;
esac
