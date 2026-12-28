#!/usr/bin/env bash
# Fail closed when the SDK lacks the required maintenance and fresh-build WAL APIs.
set -euo pipefail
DIR=${1:-${ZVEC_LIB_DIR:-}}
[ -n "$DIR" ] || { echo "usage: verify.sh <sdk-dir>" >&2; exit 2; }
case "$(uname -s)" in
  Darwin) LIB="$DIR/libzvec_c_api.dylib"; SYMS=$(nm -gU "$LIB" 2>/dev/null) ;;
  MINGW*|MSYS*|CYGWIN*) LIB="$DIR/zvec_c_api.dll"; SYMS=$(dumpbin //exports "$LIB" 2>/dev/null) ;;
  *) LIB="$DIR/libzvec_c_api.so"; SYMS=$(nm -D "$LIB" 2>/dev/null)
     if command -v objdump >/dev/null 2>&1; then
       MAX=$(objdump -T "$LIB" | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -V | tail -1)
       if [ -n "$MAX" ] && [ "$(printf '%s\n2.31\n' "$MAX" | sort -V | tail -1)" != "2.31" ]; then
         echo "SDK requires GLIBC_$MAX, newer than the 2.31 release target" >&2
         exit 1
       fi
     fi ;;
esac
[ -f "$LIB" ] || { echo "missing $LIB" >&2; exit 1; }
for symbol in maintenance_plan seal build_indexes optimize_segments options_set_enable_wal \
              options_set_fresh_staging upsert_staging_owned finish_staging; do
  if ! grep -q "zvec_collection_${symbol}" <<<"$SYMS"; then
    echo "SDK is missing required patched API zvec_collection_${symbol}" >&2
    echo "Rebuild with native/build.sh and set ZVEC_LIB_DIR." >&2
    exit 1
  fi
done
if ! grep -q "zvec_doc_add_string_parts" <<<"$SYMS"; then
  echo "SDK is missing required patched API zvec_doc_add_string_parts" >&2
  echo "Rebuild with native/build.sh and set ZVEC_LIB_DIR." >&2
  exit 1
fi
if ! grep -q "zvec_doc_set_fts_group_key" <<<"$SYMS"; then
  echo "SDK is missing required patched API zvec_doc_set_fts_group_key" >&2
  echo "Rebuild with native/build.sh and set ZVEC_LIB_DIR." >&2
  exit 1
fi
echo "SDK symbols OK: $LIB"
