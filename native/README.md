> **Project knowledge — native zvec profile/build/patch rationale.** This file and `native/patches/` record our pinned build and modifications over upstream zvec; upstream source/patch origins are provenance, not current product specification. Canonical native boundary/contracts live in [`docs/specifications/native.md`](../docs/specifications/native.md); project-knowledge/upstream separation is mapped in [`docs/README.md`](../docs/README.md).

# Native zvec profile

The GC maintenance plan, fresh-staging API and WAL recovery guards need a patched
`zvec_c_api`. The default Rust build resolves the published crates.io 0.8.1 SDK,
which does not export these symbols, so the profile is built explicitly and
selected with `ZVEC_LIB_DIR`.

- Pin: `native/zvec-pin.txt` (`8f6d600db769dcabf92f7af11a8242453b7ae5bf`).
- Patch stack: `native/patches/` (121 ordered patches, 0001–0126 with retired
  numbers). The series covers maintenance-plan/WAL and integrity guards,
  fresh-staging ownership and bulk ingest, empty-IDMap preflight,
  rollover/IDMap/Arrow/FTS/scalar preparation and recovery, Flat
  iterator/direct-merge correctness, HNSW
  bulk/prune/query changes, the code tokenizer/dictionary, lazy projected IPC
  forward-store reads, read-only mmap isolation, route-aware lazy vector open,
  read-only HNSW dirty-close suppression, metadata-only IPC batch row counts,
  batched scalar fetch, the validated dense-doc-ID metadata fast path, the
  redundant default-CF flush removal (0125), and safe propagation of lazy
  forward-store open failures (0126).
- Ownership and patch classification:
  - **Correctness/durability:** WAL/recovery and tombstone ordering, owned fresh
    staging, failure propagation, publication guards, and lazy-open corruption
    reporting. These are required by engine recovery and must remain fail-closed.
  - **Compatibility:** the Rust binding pins `zvec-rust`/`zvec-rust-sys` 0.8.1;
    `native/verify.sh` checks the patched maintenance, WAL, fresh-staging and
    document-string APIs. Flat is the new-collection default; existing HNSW
    schemas remain readable.
  - **Performance:** bounded bulk ingestion, FTS representation/build changes,
    batched scalar/IDMap work, Flat/HNSW query/build improvements and read
    projection changes. Each claim is limited to its cited receipt.
  - **Unqualified:** 0105 remains an IPC projection candidate without a stable
    end-to-end claim. No patch is removed solely to reduce patch count.
- FFI lifecycle: Rust owns each collection handle through `Collection`; its
  `Send`/`Sync` implementation relies on the C API thread-safety contract in
  `zvec-rust`. Durability-sensitive paths use explicit fallible close; `Drop`
  releases the handle and can only report close failures as a warning. Optional
  staging symbols are resolved lazily and fail with a typed binding error when
  unavailable. SDK identity is the pin + ordered source/patch fingerprint +
  profile stamp + library digest, not the package version alone.
- Research status: 0125 is retained as source-level duplicate-call elimination
  only; no stable E2E/write-volume gain is claimed. 0105 remains an unqualified
  IPC projection candidate; 0106
  avoids read-only mmap writeback; 0107 defers vector-index open on
  non-vector routes; 0108 avoids flushing clean read-only HNSW state; 0109
  reads row counts from IPC metadata; 0110 batches scalar fetch; and 0111
  eliminates proven-dense read-only doc-ID scans while retaining sparse
  fallback. Round26 native regressions passed 5/5 and current FTS/vector traces
  showed zero IPC scans. No general latency speedup is claimed.
- Numbering note: the archived, off-stack Round22 demand-paging experiment was
  also historically called 0107. It is `0107-readonly-mmap-demand-paging.patch`
  (SHA `d5542bbe…`) and is rejected; the current stack's 0107 is
  `0107-readonly-route-lazy-vector-open.patch`. Use filenames/hashes, not the
  reused number, to distinguish them. Round22 “fresh clones” were CoW clones
  of an already-indexed Ricons workspace, not fresh index builds.
- Build: `native/build.sh [output-dir]`.
- Verify: `native/verify.sh <output-dir>` (required C API symbols and Linux
  maximum GLIBC 2.31).

```bash
native/build.sh                      # -> dist/native/linux-x86_64
export ZVEC_LIB_DIR="$PWD/dist/native/linux-x86_64"
cargo build -p zg
```

The build script reconstructs the pinned upstream tree in a shared native cache
(`${XDG_CACHE_HOME:-$HOME/.cache}/zvec-grep/native-v2` by default, or
`ZVEC_NATIVE_CACHE_ROOT`). Cache entries are keyed by source/patch, platform/ABI,
effective compiler/linker/archiver and include/library/package search settings,
CMake arguments and toolchain-file contents, and executable identities for the
compiler and native build tools. Explicit CMake file arguments are content-hashed;
external search roots and sysroots must stay immutable under a profile label, which
must be changed when those directory contents are replaced in place.
Worktrees with the same fingerprint share the profile build tree and verified
SDK; an interprocess lock serializes changes to the same profile. The lock spans
the owned process tree: POSIX builds use a private process group and inherited lock
handles, while Windows builds use a kill-on-close Job Object. Cancellation and
failed children cannot release the lock while owned descendants remain active.
`dist/native` remains a per-worktree staging directory. `ZVEC_SOURCE_DIR` is supported as an
explicit override and is fingerprinted and locked separately.

`native/build.sh --restore [out]` stages an already verified SDK without
invoking CMake. `--check` validates the exact fingerprint, while
`--check-profile` validates the named Docker release contract independently of
the host compiler; version the profile name when its ABI/toolchain contract
changes. Both checks validate the stamp and SDK digest. `--fingerprint` prints
the effective key for CI cache setup. Keep the shared SDK cache and `dist/native`
out of git.

## Toolchains and CI

CI qualifies the Linux x86_64 SDK on Ubuntu 20.04 (`gcc-10`/`g++-10` and static
OpenSSL 1.1) through the reusable `native.yml` workflow. `native/ci-sdk.sh
linux-x64-gnu` performs the same containerized build locally/on release
runners; `rust-package-build.yml` reuses the `linux-x64-gnu` artifact and only
invokes `ci-sdk.sh` for other targets. Newer host toolchains (for example GCC 16
with OpenSSL 4) are not a supported SDK recipe for this pinned upstream; use
the Ubuntu 20.04 container path or a matching 20.04 environment.

The package matrix is wired for Linux x64/ARM64, macOS x64/ARM64 and Windows
x64/ARM64, but the helper uses fixed `linux-x86_64` / `windows-x86_64` output
directory names for wildcard targets and `verify.sh` checks required symbols
rather than architecture. Confirm the actual artifact format and run a target
smoke test before claiming ARM/macOS/Windows qualification.

The canonical release profile is
`linux-x86_64-glibc231-ubuntu20.04-gcc10-cmake3.31.6-static-openssl`. A full
clean build compiles zvec and Arrow/Boost and is expensive. The
`native/ci-sdk.sh linux-x64-gnu` Docker path mounts the shared cache at
`/root/.cache/zvec-grep/native-v2`, matching the native CI path, and persists
`CCACHE_DIR` there; worktrees using the same Ubuntu
20.04/GCC 10/static-OpenSSL profile reuse the SDK and incremental Ninja state.
Host and Docker CMake trees are kept separate when their compiler/sysroot or ABI
fingerprints differ. The host must not build the release SDK against newer
glibc: use the Ubuntu 20.04 Docker profile (GLIBC 2.31) or an explicit 2.31
sysroot/toolchain. The Ubuntu 24.04 Rust release builder consumes that SDK; it
is not a native SDK build profile.

The reusable `native.yml` workflow caches its staged SDK and shared `ccache`
directory under the full profile fingerprint. Patch/profile changes invalidate
the staged SDK, while ccache can still reuse matching translation units. The
build uses Ninja, skips native tests with `ZVEC_SKIP_TESTS=ON` (patch 0002), and
avoids LTO in the pinned `Release` profile. The Arrow/Boost.Locale CMake
compatibility fix is applied before configuration; prebuilding Arrow/Boost can
help a cold cache but is not required. Always validate the SDK with
`native/verify.sh` before pointing Cargo at it.

`native.yml` is the single Linux x86_64 SDK builder; `bin.yml` and
`rust-publish.yml` call it, and `rust-package-build.yml` downloads its artifact
for `linux-x64-gnu`.
