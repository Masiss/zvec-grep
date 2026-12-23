# Bottleneck-Driven Core Optimization — persistent state

**Status:** ACTIVE continuation (2026-12-23 evening). Previous bounded campaign stopped PARTIAL at `9ff5f951` for headroom; its receipts remain under `receipts/`.

## Mission objective and scope

Stage 1 only: detect and eliminate significant performance bottlenecks in the ZVEC-GREP core query/indexing execution pipeline. No public contract, persisted format, extraction granularity, ranking semantics, default model, production index, merge, push, or release change. Research branch/worktree: `/home/masis/src/zvec-grep-perf-open-20261220` (`research/bottleneck-core-optimization-20261223` at `9ff5f951`, based on main `da31f436`). Preserve main's newer guidance and uncommitted work.

## Current bottleneck and findings

- B1 rank-view candidate (`3fd59514`) is implemented on this branch. Synthetic frozen pair: max RSS 1,015,544 -> 452,048 KiB (-55.49%), stage interval +0.279%, exact output hash, immutable index. Representative E2E qualification was blocked by old 4 GiB headroom floor; not yet qualified.
- Historical canonical query: 2.695 s recall + 1.782 s load-results for 307 loaded / 10 returned (trace-on first call, memory-pressure caveat). Current dominant-cost hypothesis: query candidate/hydration storage reads still materialize each canonical payload through unnecessary copies:
  1. C API fetch/query result conversion deep-copies every `zvec::Doc` from `shared_ptr` into the returned C doc (payload bytes copied in C++).
  2. Rust `Doc::get_string` copies/scanning payload into a `String`; then JSON decode copies content again (rank-view loads full content only to discard).
- B2 incremental-maintenance source profile: 4-file/512-entity synthetic update caused mixed segment 512 physical / 111 live and evacuation; Rust file-local flush was prior NO-GO. Native per-file seal plan (`plans/b2-native-file-seal-v1.md`) unmeasured. Not selected while query-copy bottleneck is actionable.
- Current host (2026-12-23 ~21:05 +07): ~6-7 GiB MemAvailable, 50 GiB disk free, load ~2.4-3.0, PSI full ~0. Rationale for current operation gates: synthetic probe/build needs <2 GiB extra and bounded 328 MiB fixture; canonical read-only query needs whole-index hash guard and >=3 GiB headroom. Measurements under current contention are directional/mechanism evidence, not steady-state qualification unless matched.

## Checkpoint identities

- Research HEAD: `9ff5f951` (source-identical to `3fd59514` for `crates/`); main `da31f436`.
- B1 synthetic binary: `.tmp/build/cargo-target/debug/deps/zg_engine-e382dc336d5fd169`, SHA-256 `1512649297eb3df3c4bdc60fd5fe628e18ffc7096ac99ec711bdc14cb7e1cd7a`.
- Pinned baseline SDKs: `candidate-h17` SHA-256 `72969cd6...a26882`; Round21 SDK `.tmp/build/round21-sdk/libzvec_c_api.so` SHA-256 `ca6bbb04...50ff0463`; both `native/verify.sh` PASS. Round11 source tree `.tmp/build/round11-native-source` builds the ca6 SDK.

## Active work and remaining

1. Profile/source-verify query fetch copy amplification; prepare and run baseline B1 synthetic probe on a fresh owned fixture.
2. Implement bounded candidate: eliminate unnecessary Doc deep-copy in native fetch/query conversion (patch native source, rebuild SDK locally, record diff/hash) and remove redundant Rust payload copies via borrowed string access; add focused regression tests; verify parity/immutability.
3. Reproduce matched synthetic measurement; only if safe and valuable, attempt representative canonical E2E read-only check with whole-index hashes and current binary identity.
4. Continue to remaining measured bottleneck (B2 native file-seal or B1 hydration residual) while operations remain safe/bounded.
5. Keep only necessary artifacts; remove disposable fixtures/builds after recording evidence; checkpoint meaningful changes with research commits.

## Completion conditions

Significant measured bottlenecks handled or remaining costs convincingly explained; no meaningful authorized optimization work left; or genuine global blocker / owner decision / runtime stop. Do not stop merely because one experiment passes/N.O.
