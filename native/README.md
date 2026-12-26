> **Project knowledge — native zvec profile/build/patch rationale.** This file and `native/patches/` record our pinned build and modifications over upstream zvec; upstream source/patch origins are provenance, not current product specification. Canonical native boundary/contracts live in [`docs/specifications/native.md`](../docs/specifications/native.md); project-knowledge/upstream separation is mapped in [`docs/README.md`](../docs/README.md).

# Native zvec profile

The GC maintenance plan, fresh-staging API and WAL recovery guards need a patched
`zvec_c_api`. The default Rust build resolves the published crates.io 0.8.1 SDK,
which does not export these symbols, so the profile is built explicitly and
selected with `ZVEC_LIB_DIR`.

- Pin: `native/zvec-pin.txt` (`8f6d600db769dcabf92f7af11a8242453b7ae5bf`).
- Patch stack: `native/patches/` (120 ordered patches, 0001–0125 with retired
  numbers). The series covers maintenance-plan/WAL and integrity guards,
  fresh-staging ownership and bulk ingest, empty-IDMap preflight,
  rollover/IDMap/Arrow/FTS/scalar preparation and recovery, Flat
  iterator/direct-merge correctness, HNSW
  bulk/prune/query changes, the code tokenizer/dictionary, lazy projected IPC
  forward-store reads, read-only mmap isolation, route-aware lazy vector open,
  read-only HNSW dirty-close suppression, metadata-only IPC batch row counts,
  batched scalar fetch, the validated dense-doc-ID metadata fast path, and the
  redundant default-CF flush removal (0125).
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

The build script reconstructs the pinned upstream tree in an external cache
(`<repo>/.cache/zvec-$PIN` by default, or `ZVEC_SOURCE_DIR`), resets tracked and
patch-added files before applying the ordered stack, builds only `zvec_c_api`
with tests disabled, and atomically installs the shared library plus the stamp
read by `native/build.sh --check`. Keep the SDK cache and `dist/native` out of
git.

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

A full clean build compiles zvec and Arrow/Boost and is expensive; CI caches
`dist/native/linux-x86_64` together with `/root/.ccache` keyed by the pin,
patches, `native/build.sh` and `native/ci-sdk.sh`:

1. Cache `dist/native/<platform>` with the same key. Normal PRs get a cache hit;
   patch changes rebuild.
2. Cache the build directory and/or ccache keyed by the same hash so a patch
   change recompiles touched translation units only.
3. Build only the `zvec_c_api` target with Ninja; tests are skipped with
   `ZVEC_SKIP_TESTS=ON` (patch 0002).
4. `native/build.sh` applies the Arrow/Boost.Locale `source_group` compatibility
   fix before configuring the pinned source. Prebuilding Arrow and Boost is
   useful for a cold SDK cache but is not required to sidestep that error.
5. Release builds avoid LTO and use the pinned `Release` profile. Verify the
   resulting library with `native/verify.sh` before pointing Cargo at it.

`native.yml` is the single Linux x86_64 SDK builder; `bin.yml` and
`rust-publish.yml` call it, and `rust-package-build.yml` downloads its artifact
for `linux-x64-gnu`.
