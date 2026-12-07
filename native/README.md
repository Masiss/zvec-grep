# Native zvec profile

The GC maintenance plan and the WAL recovery guard need a patched `zvec_c_api`.
The default Rust build resolves the official crates.io 0.8.1 SDK, which does
not export these symbols, so the profile is built explicitly and selected with
`ZVEC_LIB_DIR`.

- Pin: `native/zvec-pin.txt` (`8f6d600`).
- Patches: `native/patches/` (maintenance plan + WAL + tests-off switch +
  FTS-safe compaction ordering and BUILD_INDEXES-no-purge).
- Build: `native/build.sh [output-dir]`.

```bash
native/build.sh                      # -> dist/native/linux-x86_64
export ZVEC_LIB_DIR="$PWD/dist/native/linux-x86_64"
cargo build -p zg
```

## CI cost

A full clean build compiles zvec **and** Arrow/Boost; that dominates and is
not something to repeat per pull request. The reusable `native.yml` workflow is
the single builder: it caches `dist/native/linux-x86_64` together with
`/root/.ccache` and uploads the `native-sdk-linux` artifact. `bin.yml` and
`rust-publish.yml` both call it; `rust-package-build.yml` downloads that
artifact for `linux-x64-gnu` instead of rebuilding the SDK, and only builds a
local SDK for the targets that have no published artifact.

For a new target/cache, use the same shape as the existing native SDK cache in
`rust-package-build.yml`:

1. Cache `dist/native/<platform>` with key
   `native-<os>-<arch>-<sha256(zvec-pin + patches + build.sh)>`.
   Normal PRs get a cache hit in seconds; only patch changes rebuild.
2. Cache the build directory and/or sccache/ccache keyed by the same hash.
   A patch change then recompiles the touched translation units only.
3. Build only the `zvec_c_api` target with Ninja:
   `cmake --build <build> -j <cores> --target zvec_c_api`; tests are skipped
   with `ZVEC_SKIP_TESTS=ON` (patch 0002).
4. The build script backports the Arrow/Boost.Locale `source_group` fix for
   CMake 4.5 before configuring the pinned source. Prebuilding/caching Arrow
   and Boost is still useful because a cold native build compiles both and
   costs several minutes; it is no longer required to sidestep that known CMake
   error.
5. Use `-fuse-ld=lld`, Release without LTO, and strip the shared library.
6. The dedicated `native.yml` SDK build/verification job (called by `bin.yml`)
   currently qualifies
   Linux x86_64 only. The release package matrix is wired for Linux x64/ARM64,
   macOS x64/ARM64, and Windows x64/ARM64 through `native/ci-sdk.sh`, but that
   wiring is not equivalent to test evidence for every architecture. In
   particular, the helper uses fixed `linux-x86_64` / `windows-x86_64` output
   directory names for wildcard targets, while `verify.sh` checks required API
   symbols rather than machine architecture. Confirm the actual artifact format
   and run a target smoke test before claiming ARM/macOS/Windows qualification.

With that, a normal PR can reuse the native cache, and a native patch pays an
incremental compile plus link. A cold Linux SDK build still needs a passing CI
receipt after the latest cache/glibc guard.
