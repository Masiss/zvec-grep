# Bottleneck-Driven Core Optimization — persistent state

**Status:** ACTIVE Stage 1 continuation (2026-12-24). Research worktree `/home/masis/src/zvec-grep-perf-open-20261220`, branch `research/bottleneck-core-optimization-20261223`, based on checkpoint `baea8c4cdbf4` (`8401c69d` is an ancestor). The native research patch series through 0111 is now committed as a Stage 1 checkpoint. Its SDK remains under this worktree’s `.tmp/build`; no SDK was installed into the primary checkout and no canonical index was modified. Round26–28 findings below are latest. Do not begin stages 2–4.

## Latest Stage 1 checkpoint — native read-path Round26–28 (2026-12-24)

- Round26 identified the common cold-route scan: `SegmentImpl::ensure_doc_ids_loaded()` scanned scalar forward IPC files to reconstruct the local-row/global-doc-ID map on both FTS and vector routes. Patch `native/patches/0111-readonly-dense-docid-range.patch` checks persisted scalar-block count/min/max/adjacency and synthesizes the exact dense map only when metadata proves a contiguous range; sparse or inconsistent ranges retain the scan fallback. The same proof protects the `doc_count` range fast path, fixing a prior sparse-gap undercount.
- Native focused regressions: pre-0111 stack passed 4/5; `Feature_FtsOptimizeAcceptsGlobalDocIdGaps` returned 600 instead of 1,200. Candidate passed 5/5, including that regression. Docker-built SDK stamp `linux-x86_64-ea170c5ce9ce0fff6ae87b4bd8da0371885226e8b33cefcaa52599cbd3a9a6cd`; SDK SHA-256 `56d6ea125e10fa3c418045d49941cfc30de4e57ba731cf7fc187d9c41bf53bbe`; patch SHA `c5732703c1b3eb010fa8b527a7decb701391e04970e27e692ea828e33ef2723e`. `native/build.sh --check` and `native/verify.sh` pass.
- Direct current-index route traces (not cloned): FTS 7/7 positive, vector 4/4 positive; both have zero `ipc_scan_open` after 0111. The dense map synthesized 484,922 IDs/query for FTS and 499,438/query for vector, matching the preceding full-scan row counts exactly. FTS has zero Proxima `vector_index_open`; vector opens 20 Proxima files/query (~403.8 MiB mapped). Both still touch similar fragment IPC: FTS 19 recall + 12 unscoped IPC opens/query; vector 18 recall + 14 unscoped/query. These are virtual mapped lengths, not equivalent to physical reads or residency. The Round26 query script hashes the entire index before execution, so its per-open resident deltas are not a cold-page-cache measure.
- Round27 tested a safe rank-file projection that still decodes and validates full file payloads but asks native storage for only `file_id/path/path_key/modified_epoch_ms/payload`. It saved ~1.03 MiB of projected buffers/query (~1.5% of total projected bytes); matched single-run p50 was 213.4 ms candidate vs 204.9 ms baseline, with no demonstrated speedup. The candidate was reverted as too small to justify another API path. The remaining material projection is entity rank rows (`entity_id/file_id/metadata/payload`, ~39.25 MiB/query). Source audit confirms metadata feeds code-symbol ranking bonuses, while rank-payload decoding validates full content/fragment boundaries; dropping either changes ranking or integrity semantics. No safe no-schema elimination is established.
- Provenance clarification: Round22 “fresh clones” were disposable filesystem CoW copies of the already-indexed Ricons workspace, not new per-run index builds or dataset clones. The owner had reindexed Ricons before Round22; its CoW clone source was 746 files / 3,062,476,583 bytes. The earlier Round21 snapshot (before that reindex) was 1,151 files / 4.62 GB. Round26/27 used the current canonical index directly, with before/after content checks passing. The Round22 off-stack demand-paging experiment and the later current patch both used number 0107; distinguish them by filename/hash: archived `0107-readonly-mmap-demand-paging.patch` (SHA `d5542bbe…`, rejected) vs current stack `0107-readonly-route-lazy-vector-open.patch`.
- One matched adjacent Round28 FTS pair (same binary/index/protocol; pre-0111 SDK then 0111 SDK) measured p50 249.1→189.5 ms and p99 311.1→223.4 ms, while scalar IPC scans fell 15→0/query and 1,429 scan batches→0; both runs returned the same first-result hash. The baseline scanned 484,922 doc IDs/query; candidate synthesized the same count from metadata and total IPC mapped-length sum fell 1.558→1.453 GiB/query. This is directional only: one pair, candidate second, and full-index hashing prewarmed OS page cache. Evidence: `receipts/native-dense-docid-range-20261224/round26-summary.md` and `round28-summary.md`, `receipts/native-file-rank-projection-20261224/round27-summary.md`, and detailed findings linked below; do not call this qualification.

## Mission objective and scope

Stage 1 only: detect and eliminate significant performance bottlenecks in the ZVEC-GREP core query/indexing execution pipeline. No public contract, persisted format, extraction granularity, ranking semantics, default model, production index, merge, push, or release change. Research branch/worktree: `/home/masis/src/zvec-grep-perf-open-20261220` (`research/bottleneck-core-optimization-20261223`, Stage 1 work based on `baea8c4cdbf4` and main `da31f436`). Preserve all unrelated staged/modified/untracked work.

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
  native patch stack has 102 ordered patches ending at 0106. Patch 0105 remains
  an unqualified IPC candidate; 0106 is the read-only mmap correctness fix.
  The 0107 demand-paging experiment is archived, not in the default stack,
  after cold/cache-on tests showed no net win. Full identity details:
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

1. Decide 0105's ROI with a correctly paired normal-stack qualification or
   reject it; the only matched run showed no latency improvement. Preserve the
   lazy-projection correctness/error-surface evidence either way.
2. Per-file cold-query attribution now shows ~1.70 GiB Arrow/IPC and 404 MiB
   Proxima resident versus 11.6 MiB RocksDB; 0107 demand paging did not reduce
   reads and is excluded from the default stack. Next separate fragment recall
   from rank-row fetch on disposable clones. The default query loads 294 fused
   candidates before ranking 10, and rank-row fetch selects canonical `payload`
   (content plus fragment selectors). Evaluate read-path alternatives, but do
   not change persisted format under this mission's current constraints.
3. Investigate the pending B2 per-file seal/incremental-maintenance hypothesis
   after the query-storage lane or if new evidence makes it the higher ROI.
4. Keep the existing Round21 SDK, canonical indexes, prior receipts, and main
   worktree changes intact. Clean only classified obsolete research outputs.


## Completion conditions

Significant measured bottlenecks handled or remaining costs convincingly explained; no meaningful authorized optimization work left; or genuine global blocker / owner decision / runtime stop. Do not stop merely because one experiment passes/N.O.

## Round22 continuation (2026-12-24; current)

- Actual research branch/HEAD: `research/bottleneck-core-optimization-20261223`
  at `baea8c4cdbf441285f7bdbcffde160239cfda848`; this is after the user-cited
  `8401c69d` checkpoint and the `1b271dde` evidence commit. Main/worktree state
  outside this branch was not changed. Current uncommitted patches are 0105
  (`native/patches/0105-mmap-forward-store-ipc-projection.patch`) and 0106
  (`native/patches/0106-readonly-mmap-no-writeback.patch`), plus native README
  inventory changes; hashes are recorded in the Round22 receipt.
- 0105 uses selected-field Arrow IPC readers, keeps full-table materialization
  lazy, and has focused regression coverage. Native `mmap_store_test`: 43 passed.
  Patch 0106 translates read-only MMAP opens to private/no-writeback mode and
  skips persistence/checksum refresh for discarded private mappings. The native
  `IndexInterface.CopyOnWrite` regression passed across Flat, HNSW and Vamana
  with byte-for-byte no-mutation assertions.
  Matched normal-profile guarded SDK hashes: baseline 0001–0104
  `3892c8f6…7ad658d5`; candidate 0001–0105
  `bcd391a9…19465b03`; both `native/verify.sh` PASS.
- Owner authorized reindexing `/home/masis/itc/Ricons`. Rebuild completed on the
  baseline SDK, local CPU Potion cache, direct mode: 26,170 scanned/added,
  zero failures; `zg --status` coverage 100%. New manifest SHA
  `6d8a5f2d…93bcda22`, index 746 files / 2.79 GiB. No post-rebuild query touched
  the active index.
- Isolated matched 4s cache-off pair on byte-identical CoW clones: result items
  equal modulo clone-specific absolute paths. Baseline p50/p99 343.6/860.0 ms,
  max RSS 2,161,488 KiB; candidate 359.9/1,274.6 ms, max RSS 2,009,276 KiB.
  One run: no demonstrated latency improvement; RSS signal is unqualified.
- Both baseline and candidate query-only runs initially rewrote the same 20
  `embedding.index.{3,5}.proxima` files on disposable clones. Root cause was
  native `Index::open` leaving `copy_on_write=false` despite read-only mode:
  Proxima files opened `O_RDWR` and mapped `MAP_SHARED`. Patch 0106 now makes
  read-only MMAP use `MAP_PRIVATE`, disables writeback, and avoids read-only
  checksum refresh. Final isolated query inventory had 746 files / 3,062,476,583
  bytes with `content_changed=[]`; `strace` confirmed `O_RDONLY` + `MAP_PRIVATE`
  and no `pwrite64`/`msync`. SDK SHA:
  `ea39dfbbdb761425bbba7003fb863687c2a83c83c5769219f77fa653ae6a7b0a`; focused
  test and full detail are in the Round22 receipt. Patch 0106 SHA:
  `29bceb6428381a58f894bc8590313f2df3925e898c54b876df218365f3d6c0c9`.
- The 0107 demand-paging experiment measured 468 read-only MAP_PRIVATE maps /
  1,269,497,856 bytes virtual; it removed MAP_POPULATE but did not reduce the
  sampled ~2,055 MiB process read_bytes. In the controlled DONTNEED-reset
  cache-off pair, 0107 first query was 1.449 vs 1.265 s, warm p50 204.1 vs
  293.1 ms, and sampled max RSS 1.73 vs 1.37 GiB. With daemon-style read-session
  cache on, first query was 1.219 vs 1.158 s, warm p50 54.1 vs 50.7 ms, and
  throughput 27 vs 29 queries. All result hashes matched and index comparisons
  passed. Earlier cache-off runs were OS-page-cache warm because the runner's
  full-index content hash precedes the query. The experiment patch
  `demand-paging-experiment.patch` (SHA
  `d5542bbe149fe819db2d771806d71fa426bebff7088b5b64f744ce3792da8a2e`) is
  archived in the receipt but excluded from `native/patches`; it offers no net
  benefit for the target daemon path. Full evidence: `demand-paging-validation.txt`.
- Patch 0106 is not installed in the user's running `zg`/server. Future query
  work must use the 0106 SDK and disposable clones, not the live index. No stage
  2–4 work and no performance claim.

## Cold-query read amplification (2026-12-24)

- On a DONTNEED-reset disposable clone of Ricons (746 files / 3,062,476,583
  bytes), fincore was zero before the cache-on query. After nine queries (all
  10 hits), 39 Arrow/IPC files totaled 1,736.6 MiB, 98.1% resident; 20 Proxima
  files totaled 403.8 MiB, 100% resident; 376 RocksDB files totaled 777.3 MiB,
  1.5% resident (11.6 MiB). Process `read_bytes` reached 2,154,602,496 bytes
  (2,054.8 MiB); index pre/post comparison PASS. By collection, entities had
  872.9 MiB resident (871.7 IPC), fragments had 1,224.7 MiB (810.9 IPC + 403.8
  Proxima), files had 21.2 MiB. First-query timings were recall 463 ms and
  load_results 602 ms; this is consistent with both retrieval and rank-fetch
  costs but does not yet partition them causally.
- On the same index and 0105+0106 SDK, a separate trace-count run recorded
  400 raw -> 294 fused -> 294 loaded -> 10 ranked for five queries; the
  latency/residency run had stage trace disabled. The default Rust path loads
  rank rows for the fused pool before ranking and hydrates only final top-K.
  `Entities::fetch_rank_rows` requests `entity_id`, `file_id`, `payload`, and
  `metadata`; canonical `payload` contains content and fragment selectors.
- Collection residency aligns with fragment recall vs entity rank loading, but
  no page-cache snapshot was taken at phase boundaries. Rust FTS/vector output
  fields are only `document_id`, `entity_id`, `file_id`, yet fragments account
  for 810.9 MiB IPC residency. The native query's actual fetched-column lists
  and the open-vs-search contribution remain unverified. `MmapForwardStore`
  field-projects but reads projected batches containing requested rows; this
  remains a candidate amplification seam, not a proven root cause. Full
  evidence/code refs: `findings/cold-query-read-amplification-20261224.md`.
- Route-mode diagnostic harness compiled; FTS-only and vector-only each
  passed with 10-hit results and index integrity, and the no-override combined
  route passed 7/7 queries after the harness change.
- Route-only controls on fresh clones: FTS-only (query_embedding=0) still made
  all 403.8 MiB Proxima resident and 810.9 MiB fragment IPC resident; vector-only
  made 403.8 MiB Proxima and 810.4 MiB fragment IPC resident. First query was
  ~1.10 s in both; all returned 10 hits and content comparison passed. This
  suggests eager open/shared materialization, but does not prove the mechanism.
  See route receipts in the Round22 directory.
- Route-specific 0107 FTS-only trial still left 395.9/403.8 MiB Proxima
  resident and sampled `read_bytes` 1,933.3 MiB vs 1,920.7 MiB on 0106 (one
  run; no improvement claim). It returned 10 hits on all 13 queries, matched
  the 0106 first-result hash, and index-content comparison passed. 0106 strace
  showed 156 Proxima mappings across 20 files all `MAP_POPULATE`; 0107 removal
  did not eliminate subsequent page
  touches. Demand paging is not the next change.
- Next: instrument collection/index open plus native `open_ipc`/`fetch_ipc`/
  `scan_ipc` columns/batches/rows and phase-boundary residency to find shared
  eager materialization. The existing CMake build tree embeds a missing
  container-only cmake path; use the pinned Docker/native builder for any new
  native candidate. Keep 0107 out of default stack. No persisted
  sidecar/schema changes; no stage 2–4 work.
