# Round24 plan — synthetic cache residency scaling

**Status:** planned and re-ranked after the 93a4d120 backlog review; no source/test changes or measurement yet. The cache-residency ladder remains the next selected experiment because it is the highest-open memory question with direct evidence (Round22's 430,536-KiB active-to-closed delta). This does not authorize a cap or policy change.

## Question

How do allocator-retained heap, file-backed residency, PSS, FDs, and read-session open latency scale with recently-used synthetic workspaces? `IndexStore::open` samples are process-cold session opens over fixtures whose file pages may already be in the OS page cache; do not call them cold-storage latency. Round22 found a 430,536-KiB active-to-closed PSS difference for eight one-document FTS workspaces, but it is a single cardinality and cannot justify a global cap.

Source inspection clarifies that empty/expired `SessionSlot`s are removed from the per-cache map after the reaper verifies there are no concurrent users (`crates/zg-engine/src/workspace/read_session.rs:232-265`). This is not a stale-key leak. There is no global count/byte limit, so an active or continually refreshed working set can retain an arbitrary number of native sessions within the current policy.

## Frozen fixture v1

Use the exact deterministic one-document text/vector storage fixture (`write_text(..., "orchard")`) in `crates/zg-engine/src/workspace/read_session/tests.rs`, source SHA-256 `7569db9ba3dc1714a2b83f26e5814b2309d0042fae6eeccc51953ff33e460b9a`. The ladder only opens/releases cache leases and does not issue search; `Fragments::open_with_segment_cap` keeps native collections lazy, so this measures session residency rather than query/index search. Create 16 independent temporary workspaces under `.tmp/fixtures/round24-cache-residency/`. Record each storage tree's file count/bytes and a pre/post inventory of relative path, size, inode, mode, mtime, ctime, and content hash (ignore atime-only changes). No canonical workspace access.

## One-run protocol

Add one ignored, manual test-only ladder. Create all 16 indexes, close their writers, then record process PSS/RSS and open FD baseline. Use a single `ReadSessionCache` with a synthetic-only idle timeout long enough to cover the run. Open and release read leases sequentially at cardinalities 1, 2, 4, 8, and 16. At baseline, every cardinality, and after cache drop, record: (a) `zg_zvec_fp16::allocator_stats()` (`in_use_bytes`, `free_retained_bytes`, `mmap_bytes`, `keep_cost_bytes`, `arena_bytes`; preserve `None` as unavailable), (b) `/proc/self/smaps_rollup` RSS/PSS plus anonymous/file-backed fields, (c) open FD count, (d) cache entry count, (e) `IndexStore::open` elapsed time, and (f) process CPU ticks. Keep the whole run below 60s, verify the expected cache count, and hash fixture index files before/after. Do not call `malloc_trim`, add a forced cap, or change the production timeout. Interpret allocator bytes, PSS, and file-backed pages as separate measurements, not interchangeable estimates.

One run is sufficient to screen scaling; no repeated runs unless an unexpected result needs confirmation. Report the within-process slope and the shared/native baseline caveat. This is not a production memory estimate and cannot select a cap without representative workspace sizes and an explicit service-level memory/query/write latency budget.

## Resource gate

One Rust test-target build, using the existing external `.tmp/build/cargo-target` and SDK. Require at least 6 GiB MemAvailable and no concurrent Cargo/native build or `qmd embed`; ensure shared I/O pressure is quiescent. At 2026-12-23 15:26 +07, another worktree (`/home/masis/src/code-outline`) had `cargo test --features grammar-dev --test core_grammar_qualification -- --test-threads=1` active. `MemAvailable` was 7.7 GiB, but I/O PSI avg60 was 0.37 (full avg60 0.28); do not compete with the active build. No build or benchmark was started. The earlier 15:08 snapshot had only 3.7 GiB available. Exact next action after a fresh safe preflight: implement the ladder test, build once, run once, record the result, restore the temporary test source, and decide whether a separate budget discussion is warranted. No broad benchmark or default-policy change.
