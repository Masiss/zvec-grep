# zvec-grep 0.4.0-rc.4 — local qualification receipt

Date: 2026-12-07. Worktree: `/home/masis/src/zvec-grep` (main worktree, branch
`release/0.4.0-rc.4`). Task artifacts:
`/home/masis/.cache/zvec-grep/rc4-qualification-20261207/`.

## Verdict

**RC_PARTIAL — not distributable, not tagged.**

- The artifact is functional on this host and its `zg` binary meets the 2.39
  glibc baseline, but the locally built native SDK requires **GLIBC_2.44**.
  `native/verify.sh` and `rust/scripts/check-glibc.py --max 2.39` fail closed.
- The workspace test suite produced **no test evidence**: the local linker
  crashed with `SIGBUS` on four test binaries, so no `test result:` line exists
  in the run.
- `cargo clippy --workspace --all-targets -- -D warnings` fails on pre-existing
  debt in `zg-engine`; current CI policy does not pass `-D warnings`.

Do not publish, promote or tag this candidate. A distributable Linux x64 GNU
candidate has to be built by CI on Ubuntu 24.04.

## Source

| Field | Value |
|---|---|
| Branch | `release/0.4.0-rc.4` |
| Base | `main` @ `4e2cb51f` (+2 "go" commits after `rust-v0.3.0-rc.3`) |
| Version bump | `710dd3f4 chore(rust): bump version to 0.4.0-rc.4` |
| CI fix | `da6bf729 fix(cuda): locate the build-script log in Cargo's 1.100 build-dir layout` |
| Cherry-picked CI fixes | `f9094b98`, `b5316abb`, `e75b9028`, `ac05f81b` (from `release/0.3.0-rc.4`) |
| Tree state at run | clean (`git status --porcelain` empty) |

`e75b9028` was conflicted on `rust/scripts/cuda/build-fallback.py`; the `main`
implementation (ancestor walk, symlink-safe) was kept and only the test changes
were taken. That implementation was superseded by `da6bf729` for the Cargo
1.100 layout.

## Environment

| Field | Value |
|---|---|
| Host | Arch Linux, glibc 2.44, 15 GiB RAM (≈3 GiB free), 49 GiB free at start |
| cargo/rustc | `cargo 1.98.1` (host), pinned toolchain `1.98.0` inside `rust/` |
| node/npm | v26.8.2 / 11.19.1 |
| Native SDK | `.local/native/zvec-native-build/lib/libzvec_c_api.so`, 2026-12-06 12:06, sha256 `4f8f7c9dc0edca202bd5ab687fc1406b08ba1d0cc45d4af17b9622a0513c49eb` |
| ONNX Runtime | `native/prebuilt/onnxruntime/linux-x86_64/libonnxruntime.so.1`, sha256 `3c8181b339025dd18899916357e74290029722e1d5a5778b4071a733f813420d` |
| Jieba | `native/prebuilt/jieba-dict` (compat override; zvec embeds its default) |
| Build target | `/home/masis/.cache/zvec-grep/rc4-qualification-20261207/target`, `CARGO_BUILD_JOBS=4` |

The untracked `.cargo/config.toml` force-exports a stale rollback SDK on
`LD_LIBRARY_PATH` and pins `jobs=2`; it was moved aside for the run and restored
afterwards (original copied to `.../rc4-qualification-20261207/config.toml.orig`).

## Verification matrix

| # | Gate | Command | Result |
|---|---|---|---|
| S1 | Formatting | `cargo fmt --all -- --check` | **PASS** (3 s) |
| S2 | Clippy | `cargo clippy --locked --workspace --all-targets -- -D warnings` | **FAIL**, 55 errors in pre-existing `zg-engine` debt (`indexed_search`, `storage/store`, `storage/read_session`): 11 `usize as f64`, 6 redundant closures, 4 collapsible `if`, 4 `i32 as u64`, 3 `MutexGuard` across `await`, … |
| S3 | Workspace tests | `cargo test --locked --workspace --all-targets --no-fail-fast` | **NO EVIDENCE**: `ld terminated with signal 7 [Bus error]` while linking `zg-engine` (lib + `engine_storage` + `index_bench`), `zg-daemon-protocol` (lib test), `zg-transport-mcp` (lib test). No test binary ran; zero `test result:` lines. Classified as an environment/linker failure. |
| S4 | npm packaging tests | `node --test scripts/npm-*.test.mjs npm/meta/install.test.cjs` | **PASS** 154 / 0 failed / 2 skipped (156), under cargo 1.98.1 **and** 1.100.0 |
| S5 | Release build + pack | `node scripts/npm-release.mjs pack-current --target linux-x64-gnu --cpu-only --lib-dir <sdk>` | **PASS** (314 s) |
| S6 | Collect | `node scripts/npm-release.mjs collect --targets linux-x64-gnu` | **FAIL**: `release tarballs do not cover exactly the selected platform manifest and meta package` — `expectedPackages` also requires the declared CUDA component tarballs, so CPU-only collection is unsupported by this tool. |
| S7 | glibc gate | `python3 scripts/check-glibc.py staging/linux-x64-gnu --max 2.39` | **FAIL**: `bin/zg` GLIBC_2.39, `lib/libonnxruntime.so.1` GLIBC_2.27, `lib/libzvec_c_api.so` **GLIBC_2.44**. `native/verify.sh <sdk>` fails identically. |
| S9 | Installed CLI smoke | `npm install -g --prefix … <meta.tgz> <platform.tgz>`; `zg --version`, `--build-info`, `--rg` | **PASS** (`0.4.0-rc.4`; build-info: commit `710dd3f4`, dirty `false`, zvec `0.8.1`, index format 3, native/ORT hashes match; lexical `--rg` returned matches) |

S8 (`install-artifacts`) did not run because S6 failed.

Post-install note: npm 11.19 skipped the `postinstall` script by default; the
launcher still resolved the payload on first invocation (self-healing path), and
the CLI required the host's `ZVEC_GREP_OBSERVABILITY*` variables to be cleared
(`ZG.OBSERVABILITY.CONFIG`) before running.

## Artifacts

| File | Bytes | SHA-256 |
|---|---|---|
| `zvec-zvec-grep-0.4.0-rc.4.tgz` | 16,566 | `10df2ea6d001ea36175f64b92d4ea508f01c2a9a4657a0fe1c8c1760d43dfd99` |
| `zvec-zvec-grep-linux-x64-gnu-0.4.0-rc.4.tgz` | 41,725,446 | `c85c737550b35e57eb61fc69f5f4a3aa9fb6236045a8fcda62a5559fc784e39e` |
| `lib/libzvec_c_api.so` | 42,136,368 | `4f8f7c9dc0edca202bd5ab687fc1406b08ba1d0cc45d4af17b9622a0513c49eb` |
| `lib/libonnxruntime.so.1` | 20,558,800 | `3c8181b339025dd18899916357e74290029722e1d5a5778b4071a733f813420d` |

Paths: `/home/masis/.cache/zvec-grep/rc4-qualification-20261207/release/tarballs/`,
`.../manual-install/prefix/`.

## GitHub `rust-publish` failure — root cause and fix

Five consecutive `workflow_dispatch` runs on `release/0.3.0-rc.4` failed in the
`Validate release source` job, step `Test package selection and installation`
(runs `47762514234`, `47763722200`, `47764424291`, `47765250302`,
`47765630488` on `Masiss/zvec-grep`). All downstream jobs were skipped.

Latest failure (run `47765630488`, commit `3a614481`):

```
✖ CUDA fallback uses the primary Cargo source record, including cached builds and overrides
  RuntimeError: Expected one Cargo output file with source metadata for
  /tmp/zg-fallback-source-c8lALL/target/debug/build/llama-cpp-sys-2/be210f1abf04b9ee/out; found []
```

Earlier run (`47762514234`) failed twice: the ONNX/CLI install test on Ubuntu
22.04 (`requires glibc 2.39 or newer (found 2.35)`) — fixed by `7bf33a30` — and
the same fallback test with `FileNotFoundError` on `output.read_text`.

### Cause

Cargo changed the build-dir layout in **1.100** (2026-11-12): build units are now
`build/<pkg>/<hash>/`, and the build-script log moved from `<unit>/output` to
`<unit>/run/stdout`. Reproduced locally:

| Cargo | OUT_DIR | log file |
|---|---|---|
| 1.98.0 / 1.98.1 | `target/debug/build/llama-cpp-sys-2-<hash>/out` | `<unit>/output` |
| 1.100.0 | `target/debug/build/llama-cpp-sys-2/<hash>/out` | `<unit>/run/stdout` |

`rust/scripts/cuda/build-fallback.py` only looked for `<parent>/output`, so on a
runner whose *default* toolchain is ≥1.100 it found nothing. The test fixture
lives in `/tmp`, where the rustup shim does not see `rust/rust-toolchain.toml`
(1.98.0) and falls back to the image's default toolchain, which is why the same
test passes on this host and failed in CI.

Reproduction and baseline (cargo 1.100.0, unpatched `build-fallback.py`):
`RuntimeError: … /llama-cpp-sys-2/2aefca6c47242d3a/out; found []` — identical to
the CI message.

### Fix (`da6bf729`)

`build_script_logs(unit)` returns `(unit/output, unit/run/stdout)`; the resolver
walks OUT_DIR ancestors up to the Cargo `build` root, accepts either name,
requires exactly one match with `cargo:source_dir=`/`cargo:source_revision=`,
and fails closed on a mixed directory. The test locates the log through the same
helper and adds a layout-independent case for `<unit>/run/stdout` plus an
ambiguous-directory rejection.

Verification: focused test passes under 1.98.1 and 1.100.0, fails with the CI
error on 1.100.0 without the fix; full npm packaging suite 154/0/2 under both
toolchains.

## Limitations

- No workspace test evidence for this candidate (linker SIGBUS on this host).
- `clippy -D warnings` is red on pre-existing `zg-engine` debt; CI does not gate
  on `-D warnings`.
- CPU-only `collect`/`install-artifacts` is not supported by the release tooling
  (it expects the declared CUDA component tarballs); the installed smoke was run
  manually against the packed tarballs.
- Native SDK reproducibility: the 2.44 floor is a property of the local Arch
  toolchain, not of the Rust code; only a CI build can produce a 2.39 artifact.

## Next authorized action

Push `release/0.4.0-rc.4` (with `da6bf729`) and dispatch `Publish Rust packages`
with `publish=false`, `platform=linux-x64-gnu`, `dist_tag=rust-canary` to obtain
a policy-compliant artifact and a real workspace test run on Ubuntu 24.04.
Tagging and publication remain owner decisions.
