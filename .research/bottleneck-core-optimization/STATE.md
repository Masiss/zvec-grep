# Bottleneck-Driven Core Optimization — persistent state

**Status:** ACTIVE Stage 1 continuation (2026-12-24). The research worktree is at `1b271dde`; code checkpoint is `8401c69d` (the later commit only records evidence). No stage 2–4 work is authorized.

## Mission objective and scope

Stage 1 only: detect and eliminate significant performance bottlenecks in the ZVEC-GREP core query/indexing execution pipeline. No public contract, persisted format, extraction granularity, ranking semantics, default model, production index, merge, push, or release change. Research branch/worktree: `/home/masis/src/zvec-grep-perf-open-20261220` (`research/bottleneck-core-optimization-20261223`, HEAD `1b271dde`, based on main `da31f436`). Preserve main's pre-existing staged/modified/untracked work.

## Canonical representative qualification (2026-12-24 00:30)

- Current HEAD `8401c69d`, Ricons index manifest unchanged, Round21 SDK ca6,
  refresh off, stage trace off. Cache-on 12 queries: 10 hits each, first 2.878 s,
  warm p50 47.9 ms, max RSS 1,840 MB. Cache-off 3 queries: 2.293/1.407/1.058 s,
  max RSS 2,223 MB, read_bytes 4.548 GB (~index size). Both index content
  comparison + first-result validity PASS. Host load ~7; qualification only.
- Finding: remaining dominant cold-session cost is native storage open/paging
  (4.55 GB read for 3 queries); cache-on warm path amortizes it. Native
  read-only open-lifecycle optimization requires verified SDK work and remains
  the next open bottleneck. Evidence under
  `receipts/canonical-freshness-rank-20261223/`.

## Native cold-session diagnosis (2026-12-24 01:05)

- Current bottleneck is still cold native open/paging/materialization, not the
  already-optimized warm Rust search. Ricons read-only qualification at code
  checkpoint `8401c69d`: 1,151 files / 4.622 GB; 3 cache-off queries report
  4.546 GB process reads, max RSS 2.223 GB, first query 2.293 s (`load_results`
  1.592 s, recall 387 ms). Cache-on first query 2.878 s, warm p50 47.9 ms.
- Native root cause candidate: `MmapForwardStore::open_ipc()` uses
  `RecordBatchFileReader::ToTable()` for full IPC files; `IPCRecordBatchReader`
  reads all batch fields before selecting requested fields. User-facing query
  work asks 200 hits per route, fuses 307, loads all for structural ranking,
  returns 10; ranking semantics currently require this fanout.
- Prior Round4 doc-ID lazy-table candidate is a verified NO-GO (+5.1% cache-off
  p50; sampled PSS +93–99%) because it retained a narrow table and later also
  loaded the full table. Do not retry it. Next native experiment must use
  projected Arrow 21 batch reads for all routine scan/fetch paths, retain no
  full table on open/fetch, and reserve full materialization for explicit
  maintenance callers. Full details:
  `findings/native-forward-store-materialization-20261224.md`.
- Round21 SDK SHA-256 `ca6bbb04…50ff0463`, native pin `8f6d600d…3b7ae5bf`;
  symbol verification and runtime resolution pass. Its custom `.stamp` makes
  normal `native/build.sh --check` fail. Round21 includes a one-off HNSW
  close-guard patch (`7ff2eb46…b87048f`) saved in its receipt, not
  `native/patches`; do not silently fold it into the baseline. The current
  checked-in stack has 100 patches ending at 0104 (README still says 86).
  Build matched baseline/candidate from the normal stack and preserve the
  Round21 SDK/indexes. Full identity details:
  `findings/native-forward-store-materialization-20261224.md`.

## Latest work package (2026-12-24 early): rank content summary

- `RankText` escaped-string fallback no longer retains a content-sized `String`;
  stores compact UTF-8/fragment validation summary with exact error parity.
- Codec tests 9 pass (offset parity matrix), storage tests 200 pass/8 ignored,
  clippy no changed-code warnings. No timing claim (canonical memory gate).
- Evidence: `findings/rank-content-summary-20261223.md`,
  `receipts/rank-content-summary-20261223/`.

## Previous work package (2026-12-24 early): freshness scan policy prefilter

- Implemented conservative ignore-rule prefilters (`file_selection/prefilter.rs`),
  empty-glob fast path, and the scanner `includes_file_in_directory` hook.
- Canonical read-only Wait freshness probe (45,139 discovered files, Unchanged):
  instrumented policy overhead ~240 ms -> ~102 ms per walk (2.2-2.4x);
  full probe ~480-507 ms -> ~395-408 ms under load 4.5-5.5 (directional).
- Verification: engine lib 909 pass/33 ignored, file_selection 23 pass,
  zg-host-native 30 pass, fmt clean, clippy no new warnings from changed code.
- Evidence and caveats: `findings/freshness-scan-prefilter-20261223.md` and
  `receipts/freshness-scan-prefilter-20261223/`. Metadata walk floor (~190 ms)
  remains; canonical E2E gate still blocked at <3 GiB MemAvailable.

## Current bottleneck and findings (updated 2026-12-23 late night)

- Candidate D (research commit): read-side `RwLock` in
  `SharedStore`, thread-safe lazy fragment init, internal `Files` iterator
  serialization, concurrent FTS/vector recall routes, and heap trim after idle
  read-session retirement. Paired A/B warm p50 37.27 -> 34.72 ms (same binary,
  noisy host); final clean trace-off run on final binary `df8fea3b...`:
  warm p50 35.46 ms (40 warm queries), first 2.35 s under host load, stage p50
  recall 18.05 ms / load_results 11.64 ms / indexed_search 33.80 ms; result and
  index comparison PASS. New concurrency tests PASS.
- Verification: check.sh fmt/per-package check/clippy passed; engine lib 907
  passed/0 failed/33 ignored. Workspace tests pass skipping two pre-existing
  `index_corruption_recovery` failures (SIGSEGV + rebuild assertion), both
  reproduced at baseline `52ad1232` with Round21 SDK; remaining metadata/npm
  checks 156 passed/2 skipped/0 failed. Logs in `receipts/query-parallel-recall-20261223/`.
- Clean measurement caveat: earlier canonical timings with stage tracing were
  ~125 ms p50 because `dump_stage` serialized ~1,000 JSON rows/query inside
  timed stages. Trace-off baseline warm p50 was 38.20 ms. Use
  `ZG_MEASURE_STAGE_TRACE=0` for production-like latency.
- Remaining measured costs after D: FTS recall ~12.5 ms, vector recall ~7.6 ms
  (now overlapping), rank candidate load ~10.6 ms, top-K hydration ~0.8 ms;
  cache-on resident session heap ~778 MiB plus file-backed pages ~1 GiB.
  Cache-off free retained ~764 MiB after query.
- Previous bottleneck notes below remain historical context.

- B1 rank-view candidate (`3fd59514`) is implemented on this branch. Synthetic frozen pair: max RSS 1,015,544 -> 452,048 KiB (-55.49%), stage interval +0.279%, exact output hash, immutable index. Representative E2E qualification was blocked by old 4 GiB headroom floor; not yet qualified.
- B3 Candidate B (`52ad1232`, borrowed payload fields + rank-only entity projection) is committed and is an ancestor of main `da31f436`; synthetic compact max RSS 452,608 KiB median (baseline B1 461,728 KiB), exact output hash, index immutable. Native move-on-conversion Candidate A and lazy-mmap Candidate C were both NO-GO and reverted; receipts in `receipts/query-fetch-copy-20261223/`.
- Host note: an earlier ~2.8 GiB MemAvailable dip was below the 3 GiB canonical-query gate; headroom recovered to ~5-8 GiB for the final D runs. Host load remained ~4.6-6.7 throughout, so latency deltas are directional. Query diagnostic runner added `ZG_MEASURE_STAGE_TRACE=0` because stage tracing serializes ~1,000 rows/query inside timed fusion/load/ranking spans; existing trace receipts overstate real production latency.
- Historical canonical query: 2.695 s recall + 1.782 s load-results for 307 loaded / 10 returned (trace-on first call, memory-pressure caveat). Current dominant-cost hypothesis: query candidate/hydration storage reads still materialize each canonical payload through unnecessary copies:
  1. C API fetch/query result conversion deep-copies every `zvec::Doc` from `shared_ptr` into the returned C doc (payload bytes copied in C++).
  2. Rust `Doc::get_string` copies/scanning payload into a `String`; then JSON decode copies content again (rank-view loads full content only to discard).
- B2 incremental-maintenance source profile: 4-file/512-entity synthetic update caused mixed segment 512 physical / 111 live and evacuation; Rust file-local flush was prior NO-GO. Native per-file seal plan (`plans/b2-native-file-seal-v1.md`) unmeasured. Not selected while query-copy bottleneck is actionable.
- Current host (2026-12-23 ~21:05 +07): ~6-7 GiB MemAvailable, 50 GiB disk free, load ~2.4-3.0, PSI full ~0. Rationale for current operation gates: synthetic probe/build needs <2 GiB extra and bounded 328 MiB fixture; canonical read-only query needs whole-index hash guard and >=3 GiB headroom. Measurements under current contention are directional/mechanism evidence, not steady-state qualification unless matched.

## Checkpoint identities

- Research HEAD before candidate D: `52ad1232` (`crates/` same as main integration); main `da31f436`. Candidate D is the current working-tree change set committed on the research branch.
- B1 synthetic binary: `.tmp/build/cargo-target/debug/deps/zg_engine-e382dc336d5fd169`, SHA-256 `1512649297eb3df3c4bdc60fd5fe628e18ffc7096ac99ec711bdc14cb7e1cd7a`.
- Pinned baseline SDKs: `candidate-h17` SHA-256 `72969cd6...a26882`; Round21 SDK `.tmp/build/round21-sdk/libzvec_c_api.so` SHA-256 `ca6bbb04...50ff0463`; both `native/verify.sh` PASS. Round11 source tree `.tmp/build/round11-native-source` builds the ca6 SDK.

## Active work and remaining

1. Implement/test a truly projected IPC read path that avoids both full-table
   retention and the failed Round4 dual-table lifecycle. Use synthetic fixtures
   first; preserve format, query results, error semantics, and read-only safety.
2. Reprofile cold native open/paging/materialization, then decide whether
   remaining Flat/HNSW/FTS/RocksDB work is necessary or justified. Do not infer
   byte attribution from aggregate `read_bytes` alone.
3. Investigate the pending B2 per-file seal/incremental-maintenance hypothesis
   after the query-storage lane or if new evidence makes it the higher ROI.
4. Keep the existing Round21 SDK, canonical indexes, prior receipts, and main
   worktree changes intact. Clean only classified obsolete research outputs.


## Completion conditions

Significant measured bottlenecks handled or remaining costs convincingly explained; no meaningful authorized optimization work left; or genuine global blocker / owner decision / runtime stop. Do not stop merely because one experiment passes/N.O.
