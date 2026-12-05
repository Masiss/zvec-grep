# Native zvec profile

The GC maintenance plan and the WAL recovery guard need a patched `zvec_c_api`.
The default Rust build resolves the official crates.io 0.8.1 SDK, which does
not export these symbols, so the profile is built explicitly and selected with
`ZVEC_LIB_DIR`.

- Pin: `native/zvec-pin.txt` (`8f6d600`).
- Patches: `native/patches/` (maintenance plan + WAL + a tests-off switch).
- Build: `native/build.sh [output-dir]`.

```bash
native/build.sh                      # -> dist/native/linux-x86_64
export ZVEC_LIB_DIR="$PWD/dist/native/linux-x86_64"
cargo build -p zg
```

## CI cost

A full clean build compiles zvec **and** Arrow/Boost; that dominates and is
not something to repeat per pull request. Use the same shape as the existing
native SDK cache in `rust-package-build.yml`:

1. Cache `dist/native/<platform>` with key
   `native-<os>-<arch>-<sha256(zvec-pin + patches + build.sh)>`.
   Normal PRs get a cache hit in seconds; only patch changes rebuild.
2. Cache the build directory and/or sccache/ccache keyed by the same hash.
   A patch change then recompiles the touched translation units only.
3. Build only the `zvec_c_api` target with Ninja:
   `cmake --build <build> -j <cores> --target zvec_c_api`; tests are skipped
   with `ZVEC_SKIP_TESTS=ON` (patch 0002).
4. Prebuild/cache Arrow and Boost. The current clean build fails inside
   Arrow's bundled Boost (`source_group ... is not a prefix`) under CMake 4.5;
   the cached artifact sidesteps it and removes several minutes per run.
5. Use `-fuse-ld=lld`, Release without LTO, and strip the shared library.
6. Matrix: Linux x86_64 on PRs; macOS/Windows/ARM64 on release or tags.

With that, a normal PR pays ~0 build time, and a native patch pays an
incremental compile plus link.
