# Round24 plan — synthetic cache residency scaling

**Status:** planned, no source/test changes yet. No policy change or production claim.

## Question

How does the process's retained read-session PSS and FD count scale with the number of recently-used synthetic workspaces, and what is the cold `IndexStore::open` cost at each count? Round22 found a 430,536-KiB active-to-closed PSS difference for eight one-document FTS workspaces, but it is a single cardinality and cannot justify a global cap.

Source inspection clarifies that empty/expired `SessionSlot`s are removed from the per-cache map after the reaper verifies there are no concurrent users (`crates/zg-engine/src/workspace/read_session.rs:232-265`). This is not a stale-key leak. There is no global count/byte limit, so an active or continually refreshed working set can retain an arbitrary number of native sessions within the current policy.

## Frozen fixture v1

Use the exact deterministic one-document FTS fixture (`write_text(..., "orchard")`) in `crates/zg-engine/src/workspace/read_session/tests.rs`, source SHA-256 `7569db9ba3dc1714a2b83f26e5814b2309d0042fae6eeccc51953ff33e460b9a`. Create 16 independent temporary workspaces with the same schema/content under `.tmp/fixtures/round24-cache-residency/`. Record each storage tree's file count and byte total. No canonical workspace access.

## One-run protocol

Add one ignored, manual test-only ladder. Create all 16 indexes, close their writers, then record process PSS/RSS and open FD baseline. Use a single `ReadSessionCache` with a synthetic-only idle timeout long enough to cover the run. Open and release read leases sequentially at cardinalities 1, 2, 4, 8, and 16; record PSS (including anon/file), RSS, FDs, map entry count, `IndexStore::open` elapsed time, and process CPU ticks at each step. Keep the whole run below 60s, verify the cache retains the expected count at each point, then close it and record post-close PSS/FDs. Do not add a forced cap or change the production timeout.

One run is sufficient to screen scaling; no repeated runs unless an unexpected result needs confirmation. Report the within-process slope and the shared/native baseline caveat. This is not a production memory estimate and cannot select a cap without representative workspace sizes and an explicit service-level memory/query/write latency budget.

## Resource gate

One Rust test-target build, using the existing external `.tmp/build/cargo-target` and SDK. Require at least 6 GiB MemAvailable and no concurrent Cargo/native build or `qmd embed`; ensure shared I/O pressure is quiescent. At 2026-12-23 14:09, another worktree's `cargo test --features application,grammar-dev` was active and I/O PSI avg60 remained elevated, so no build was started. Exact next action after a fresh safe preflight: implement the ladder test, build once, run it once, record the result, restore the temporary test source, and decide whether a separate budget discussion is warranted. No broad benchmark or default-policy change.
