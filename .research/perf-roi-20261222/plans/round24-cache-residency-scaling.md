# Round24 plan — synthetic cache residency scaling

**Status:** re-ranked after the 93a4d120 backlog review; a Linux-only ignored test harness is prepared in the working tree but is uncompiled/unrun. No production code or policy has changed. The ladder remains next because it isolates the highest-open memory question with direct evidence (Round22's 430,536-KiB active-to-closed delta); this does not authorize a cap.

## Question

How do allocator-retained heap, file-backed residency, PSS, FDs, and read-session open latency scale with recently-used synthetic workspaces? `IndexStore::open` samples are cache-miss session opens inside an already running process, over fixtures whose file pages may already be in the OS page cache; do not call them cold-process or cold-storage latency. Round22 found a 430,536-KiB active-to-closed PSS difference for eight one-document text/vector storage workspaces, but it is a single cardinality and cannot justify a global cap.

Source inspection clarifies that empty/expired `SessionSlot`s are removed from the per-cache map after the reaper verifies there are no concurrent users (`crates/zg-engine/src/workspace/read_session.rs:232-265`). This is not a stale-key leak. Production `Service` clones share one per-service cache initialized with a 60-second idle timeout; the static registry contains only weak references. There is no global count/byte limit, so an active or continually refreshed working set can retain an arbitrary number of native sessions within the current policy. The test uses a 600-second synthetic timeout only to prevent reaping during the ladder.

## Frozen fixture v1

Use the exact deterministic one-document text/vector storage fixture (`write_text(..., "orchard")`) in `crates/zg-engine/src/workspace/read_session/tests.rs`, current `tests.rs` SHA-256 `1c196d34d601521f584daf9c50d7e0c200990c2bb5c1e7d09471edb9222e965b` (only the Round24 module declaration was added; the existing fixture helper body is unchanged). The ladder only opens/releases cache leases and does not issue search; `Fragments::open_with_segment_cap` keeps native collections lazy, so this measures session residency rather than query/index search. Create 16 independent temporary workspaces under `.tmp/fixtures/round24-cache-residency/`. Record each storage tree's file count/bytes and a pre/post inventory of relative path, size, inode, mode, mtime, ctime, and content hash (ignore atime-only changes). No canonical workspace access.

## One-run protocol

Add one ignored, manual test-only ladder. Create all 16 indexes, close their writers, then record process PSS/RSS and open FD baseline. Use a single `ReadSessionCache` with a synthetic-only idle timeout long enough to cover the run. Open and release read leases sequentially at cardinalities 1, 2, 4, 8, and 16. At baseline, every cardinality, and after cache close (worker joined and entries cleared), record: (a) `zg_zvec_fp16::allocator_stats()` (`in_use_bytes`, `free_retained_bytes`, `mmap_bytes`, `keep_cost_bytes`, `arena_bytes`; preserve `None` as unavailable), (b) `/proc/self/smaps_rollup` RSS/PSS plus anonymous/file-backed fields, (c) open FD count, (d) cache entry count, (e) `IndexStore::open` elapsed time, and (f) process CPU ticks. Keep the whole run below 60s, verify the expected cache count, and hash fixture index files before/after. Do not call `malloc_trim`, add a forced cap, or change the production timeout. Interpret allocator bytes, PSS, and file-backed pages as separate measurements, not interchangeable estimates.

One run is sufficient to screen scaling; no repeated runs unless an unexpected result needs confirmation. Report the within-process slope and the shared/native baseline caveat. This is not a production memory estimate and cannot select a cap without representative workspace sizes and an explicit service-level memory/query/write latency budget.

## Resource gate

Require at least 6 GiB `MemAvailable`, no concurrent Cargo/native build or `qmd embed`, and quiescent shared I/O pressure. At 2026-12-23 15:26 +07, another worktree's grammar qualification Cargo test was active and I/O PSI avg60/full avg60 was 0.37/0.28; no build was started. At the 15:41 +07 re-check, the competing build had ended and `MemAvailable` was 7.2 GiB, but I/O PSI avg60/full avg60 remained 0.32/0.23; the gate stayed closed. No busy-wait or repeated polling. At the next natural checkpoint (16:01:21 +07), `MemAvailable` was 6.69 GiB, free disk was 56 GiB, no competing build/embed process was visible, and I/O PSI avg60/full avg60 was still 0.19/0.05; no measurement was started.

After a later safe preflight, create task-specific scratch/receipt directories, record host state before and after, and run exactly one focused test-target build/run. Reuse the verified Round22 target and SDK paths. `TMPDIR`, `TMP`, `TEMP` and `ZG_RESEARCH_TMP_ROOT` must resolve under this worktree's `.tmp`; the harness rejects escapes, a symlinked `.tmp`, `/tmp`, and `~/.cache`.

```bash
set -euo pipefail
R=/home/masis/src/zvec-grep-perf-open-20261220
TMPDIR="$R/.tmp/tmp/round24-cache-residency"
ZG_RESEARCH_TMP_ROOT="$R/.tmp/fixtures/round24-cache-residency"
RECEIPT="$R/.research/perf-roi-20261222/receipts/round24-cache-residency"
mkdir -p "$TMPDIR" "$ZG_RESEARCH_TMP_ROOT" "$RECEIPT"
CARGO_TARGET_DIR="$R/.tmp/build/cargo-target" \
CARGO_BUILD_JOBS=2 CARGO_PROFILE_RELEASE_DEBUG=false \
ZVEC_LIB_DIR="$R/.tmp/build/round11-sdk" \
LD_LIBRARY_PATH="$R/.tmp/build/round11-sdk" \
TMPDIR="$TMPDIR" TMP="$TMPDIR" TEMP="$TMPDIR" \
ZG_RESEARCH_TMP_ROOT="$ZG_RESEARCH_TMP_ROOT" \
timeout --signal=TERM --kill-after=5s 300s \
cargo test --offline --locked -p zg-engine --release --lib \
  workspace::read_session::tests::round24_cache_residency::round24_read_session_cache_residency_scaling \
  -- --ignored --exact --nocapture --test-threads=1 \
  2>&1 | tee "$RECEIPT/run-01.log"
```

Capture host/process/resource snapshots and hashes in that receipt; use a new numbered log for any later attempt, never overwrite a failed receipt. Archive the exact harness before restoring/removing the temporary test source and module declaration. The test enforces a 60-second end-to-end bound after setup. If compilation fails, repair within scope but re-check the resource gate before any retry. No broad benchmark, canonical-index access, or production/default-policy change.
