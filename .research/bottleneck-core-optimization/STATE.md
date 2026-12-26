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

## 2026-12-24 — B2 native per-file seal probe

The gated opt-in native `Collection::seal` at every touched bulk-file boundary compiled and passed the synthetic four-file correctness probe (512 initial entities; one 401-entity update; 111 unchanged entities and normalized query hashes matched). One adjacent same-binary/same-Round27-SDK pair showed initial indexing 0.936s baseline vs 2.065s candidate, update 1.100s vs 0.913s, and whole probe 2.238s vs 3.223s. Eight candidate seals cost 1.927s. The plan reduced selected live-row rewrite from 111 to 74 (fragment dead-segment evacuation 111→0, with 74 live entity rows selected for consolidation). This is one directional pair, not qualification. I/O `full avg10` rose to 0.65 after C1, so the unchanged gate stopped the remaining pairs without retry. The general per-file-seal candidate was reverted; its exact patch and receipts are preserved under `receipts/native-file-seal-20261224/`. Continue Stage 1 through another bottleneck; revisit only with a lower-cost native ownership/maintenance seam. The mission has no fixed wall-clock deadline; the contrary phrase in plan v1 was corrected in plan v2.

## 2026-12-24 — integrated query/lifecycle follow-up

Round30 (cache off, combined route; five positive-hit requests on the canonical
Ricons/HIS_EMR stores, no copies) attributed 3 native collection opens and 34
IPC opens per request, plus 20 Proxima opens for the combined route. Native
`Collection::Open` intervals summed to only about 4.9 ms/request; IPC mapped
lengths summed to about 1.57 GiB/request and first-query residency deltas were
about 1.32 GiB IPC + 390 MiB Proxima. The source explains the repeated lifecycle:
without an explicit read-session cache, each indexed-search request creates and
closes a `ReadSessionLease`; the cache is opt-in, retains handles for 60 idle
seconds, and retires them before workspace writes. Do not change the default
freshness/lifecycle contract based on this cache-off trace.

The same native trace shows the entity projection is the largest selected-buffer
path: 1,460 batched entity rows and 60 single-row entity fetches across five
requests, with `entity_id`, `file_id`, `metadata`, and `payload` selected. Their
projected Arrow buffers total about 83.1 MiB/request. Fragment FTS and vector
projections were about 17.4 and 16.8 MiB/request, and file fetches about 14.1
MiB/request. These are projected buffer sizes, not disk-read totals. The production compact ranker uses route score, path, metadata, and source
range rather than body text, but the rank-only decoder still parses and
validates canonical content/fragment invariants before discarding content.
Skipping unselected payloads would weaken corruption detection; no safe removal
under the existing contract is established. The uncommitted hit-only owner-map pruning has prior
focused test evidence (18 storage + 26 pipeline tests passed with Round27 SDK)
but no end-to-end measurement.

0112 direct dense doc-ID range reports zero mapping materialization across
2,824,870 rows/50 segment initializations (about 4.52 MB/request of `uint64_t`
vector allocation avoided). Round31 first-result hashes matched, but baseline
ran first and read 620,204,032 bytes while candidate ran second with zero reads;
1.102 s vs 0.428 s is confounded and not a performance claim. 0112 is preserved
as a research candidate under `receipts/native-direct-docid-20261224/` and was
removed from `native/patches/` so the active accepted native stack stays through
0111.

Preflight at 18:52 +07:00: MemAvailable 2.7 GiB, I/O full PSI avg10 0.24. No
further native build or benchmark was run. See
`findings/query-fetch-and-native-lifecycle-followup-20261224.md` and the
Round30/31 receipts for details. Continue Stage 1 after the resource gate passes;
no stage 2–4 work and no new production performance patch accepted.

A new Rust-side narrow `Files::fetch` projection candidate is present but
unverified: it requests only `file_id`, `path`, `path_key`, `modified_epoch_ms`,
and `payload`, retaining all fields used by `decode_file_doc` while omitting
redundant `relative_path`, `file_name`, and directory-membership arrays. The
Round30 trace attributes 1.70 MiB/query of projected buffers to those omitted
columns. Added a regression assertion in `storage/files/tests.rs`; formatting
and diff checks pass, but tests/measurements are deferred under the failed
resource preflight. It is not an accepted performance change. See the
`Narrow FileRecord projection candidate` section in the follow-up finding.

Updated preflight at 19:18 +07:00: MemAvailable 2.3 GiB, I/O full PSI avg10
0.70, disk free about 24 GiB. Resource pressure worsened; no additional test,
build, or query was started. Preserve unrelated processes. The new projected
FileRecord-fetch regression remains unrun.

## 2026-12-24 19:46 +07:00 — re-establish-cost-map checkpoint

The current baseline is pinned: source HEAD `cd1dd5a2b0da`, accepted native
patches through 0111, Round26 SDK SHA-256
`56d6ea125e10fa3c418045d49941cfc30de4e57ba731cf7fc187d9c41bf53bbe`.
The native-direct-docid retry completed successfully and produced the separate
0112 candidate SDK SHA-256
`366b9d4afe3cac26f15afae7f0ae66855a2645e6e90416c1eb9eddd8c5693cff`; it is
not the 0111 measurement baseline. Both pending Rust experiments were isolated
as reproducible patches under
`receipts/pending-rust-fetch-candidates-20261224/` and `git apply --check`
passes. Active source is now at HEAD; only this state file is modified. This
keeps future 0111 profiles independent of those candidates.

Existing 0111-era receipts are directional, not a valid new cost map: their
native access trace was enabled, and the harness hashed the complete index
before each query, priming OS cache and reading gigabytes outside the timed
query. The pinned test-binary hashes also predate this source isolation, so
source identity is not cleanly established. Recorded evidence:

- Round26 FTS-only: first query 613 ms; 7 queries, p50 169 ms/p99 647 ms;
  `/proc/<pid>/io` read_bytes about 568 MB; sampled PSS peak about 1.09 GB.
- Round26 vector-only: first query 772 ms; 4 queries, p50 375 ms/p99 852 ms;
  read_bytes about 214 MB; sampled PSS peak about 603 MB.
- Round28 0111 FTS-only: first 194 ms; 9 queries, p50 189.5 ms/p99 223.4 ms;
  read_bytes zero after index prehash; sampled PSS peak about 1.21 GB.
- Round29 0111 combined: one query 661 ms. Its single-query stage split was
  recall 305 ms, load_results 166 ms, query embedding 143 ms, ranking 1 ms.
  `read_bytes` was zero after prehash. This does not establish entity payload
  dominance; recall and embedding are similarly material, and load_results is
  not decomposed by storage/validation/hydration.
- Round21 freshness/cache experiment used an older SDK, `refresh=off`, and a
  different index root; it is not a freshness measurement for 0111.
- B2 B1/C1 is one synthetic 4-file run (512 initial / 401 update entities)
  using the 0112 SDK, not the requested 0111 baseline or a representative
  indexing result. Baseline update was 846 ms, candidate 651 ms, while initial
  build was 600 ms versus 1,663 ms; B0 failed. The v2 plan calls for three
  interleaved pairs. No B2 acceptance conclusion is justified.
- There is no representative 0111 full-index, incremental, read-only freshness,
  or controlled residency profile yet. Earlier residency figures are from
  older or 0112 candidates and cannot fill these gaps.

The source-level reason for rank payload work is now clearer. `RankCandidate`
scoring uses route score, path and metadata; `support::apply` also uses source
ranges. `decode_rank_entity` parses the canonical payload to recover source
ranges and fragment identities and to enforce entity/content/fragment
invariants. The body text itself is not a score input, but current synchronous
all-candidate validation is why its bytes are read. After ranking, only the
selected top-K are passed to `load_search_hits`, which fetches canonical entities
again for full result hydration. Thus the duplicate payload read is only for
selected hits; the much larger first batch is validation/field extraction, not
rank-score computation.

Architectural options, not implementations:

1. Under the present synchronous integrity contract, preserve the all-candidate
   rank validation but retain zero-copy/native row handles through selection so
   top-K hydration can reuse the already fetched rows. This can remove the
   second top-K IPC fetch; its memory lifetime and actual savings need a profile.
2. A larger representation/lifecycle change would split a compact rank header
   (identity, file, metadata, source range, fragment ownership, payload digest)
   from content blobs and bind both to an immutable index generation. Rank reads
   only the header; generation creation validates content/fragments; a verified
   generation token and background/full scrub preserve integrity. This shifts
   detection timing and requires immutable generation/invalidation guarantees.
3. Merely storing a digest or lazily validating only returned top-K cannot detect
   corruption in an unread candidate body. It weakens the current query-time
   corruption behavior and is not authorized. If strict failure on any corrupt
   candidate remains required, body bytes must still be read/validated or a
   stronger independently verified immutable-generation contract must be
   adopted.

The new measurement gate at 19:46 was MemAvailable 2.29 GiB, disk free about
24 GiB, memory-full PSI avg10 0.00, and I/O-full PSI avg10 1.21. The existing B2
minimums (4 GiB available, 20 GiB free, memory/I/O full avg10 below 0.5) fail on
memory and I/O. No query, index, build, or test was run at this gate. For the
next cost-map pass, use a freshly compiled test binary from clean HEAD with the
Round26 SDK; disable native/stage tracing and full-content prehashes, record
manifest plus file-metadata identity, process CPU/read_bytes/PSS/RSS/swap, and
page residency without evicting global cache. Classify process-cold separately
from actual page-cache-cold. Use a disposable non-canonical workspace for
freshness/full/incremental runs because `RefreshPolicy::Wait` can update a stale
index; never run it against canonical Ricons until a safe no-update path exists.

## 2026-12-24 20:09 +07:00 — attempted clean-HEAD profile start

After the user authorized proceeding, the clean-HEAD/0111 test-binary build was
wrapped in the same resource guard. The guard stopped before invoking Cargo:
MemAvailable was 2,161,232 kB (2.06 GiB), below the 4 GiB threshold; disk was
24 GiB and I/O-full avg10 0.18. A later check at 20:09 showed 2,540,420 kB
(2.42 GiB) available and I/O-full avg10 0.32, still below the memory gate.
No build or query started. The query runner now has opt-in switches to skip
full index/model hashing and build-target `du`, pins source HEAD `cd1dd5a2b0da`,
and captures PSS/swap for top processes; `bash -n` passes. Runtime behavior is
not yet tested. Do not retry until an immediate preflight passes.

## 2026-12-24 20:20 +07:00 — first clean-source combined query sample

The immediate gate passed, then the clean-HEAD binary was built against Round26
(0111): SDK SHA `56d6ea12…f53bbe`, executable SHA
`522749d318c29d84da786533d976de341d923eef84beaf4035be1f07c4440315`, and
`ldd` resolved the exact Round26 library. Build succeeded in 2m16s with
`CARGO_BUILD_JOBS=1`.

One combined, session-cache-off, `RefreshPolicy::Off` query window ran for 5s
with stage/native trace and index/model prehash disabled. `runtime_starvation`
passed; first-result SHA matched the prior expected value and canonical
manifest/index-directory/lock metadata was unchanged. The query measurement is
usable despite the wrapper returning failure afterward: a remaining unconditional
index-content comparison tried to open intentionally skipped snapshot files.
That runner branch is now conditional, and the route-mode environment is
explicitly unset for combined runs; `bash -n` passes.

Observed in this sample: first query 1.77s (`load_results` 1,006 ms, `recall`
544 ms, embedding 131 ms, ranking 1 ms); 11 queries over 5s, p50 274.9 ms,
p99/max 1,773.5 ms. Process `read_bytes` was 2,101,583,872 bytes; sampled peak
RSS/PSS were 1,277,200/1,185,273 kB, swap 0; `/usr/bin/time` reported 5.54s
user + 5.41s system over 5.18s wall. This was process-cold/session-cache-off
with no forced OS-cache eviction, so call it partially page-cold rather than a
controlled disk-cold case. It shows substantial initial result-loading and
physical-read cost, but the 544 ms recall and 131 ms embedding remain material;
it still does not isolate entity payload parsing from the broader load-results
phase.

The distinct warm-session-cache follow-up was gated before launch: MemAvailable
2,480,092 kB, below 4 GiB; I/O-full avg10 0.15 and memory-full avg10 0.19.
No second query run occurred. Full/incremental indexing and freshness remain
unrun. Preserve the first sample receipt at
`receipts/integrated-query-cost-map-20261224/combined-0111-clean-head-cache-off-r2-cache-off/`;
keep the failed earlier wrapper receipt separately as harness-debug evidence.

## Additional low-overhead route matrix (2026-12-24)

All runs below use the clean `cd1dd5a2b0da` test binary and Round26/0111 SDK,
with native and stage tracing off, no index/model content prehash, `RefreshPolicy::Off`,
indexing skipped, and 5 s per run. Every first-result SHA matched its route's
recorded expected hash. Percentiles below exclude the first query in each process;
they are single sequential runs, not randomized or repeated A/B estimates.

| Route | Read-session cache | steady p50 | p90 | p99 | first query | read_bytes | sampled peak PSS |
|---|---:|---:|---:|---:|---:|---:|---:|
| combined | off | 272.4 ms | 288.1 ms | 288.1 ms | 1,773 ms | 2,101,583,872 | 1,185,273 kB |
| combined | on | 49.9 ms | 57.5 ms | 60.5 ms | 1,616 ms | 2,101,436,416 | 1,383,944 kB |
| FTS | off | 89.4 ms | 102.6 ms | 106.7 ms | 140 ms | 0 | 1,059,024 kB |
| FTS | on | 31.1 ms | 35.1 ms | 39.4 ms | 130 ms | 61,440 | 835,601 kB |
| vector | off | 235.8 ms | 249.8 ms | 251.4 ms | 430 ms | 0 | 716,133 kB |
| vector | on | 36.3 ms | 41.9 ms | 47.8 ms | 653 ms | 16,384 | 1,033,163 kB |

First-query stage timings: combined cache-off `load_results=1006 ms`, recall 544 ms,
embedding 131 ms, ranking 1 ms; combined cache-on `load_results=965 ms`, recall
450 ms, embedding 161 ms, ranking 1 ms. FTS first queries were ~130–140 ms;
vector first-query stages were `load_results=44–60 ms`, embedding 146–174 ms,
recall 182–394 ms. Sampled swap was zero in all six runs.

Interpretation is provisional: the repeated-query cache-on p50s are much lower,
while combined first-query `load_results` remains about one second and both
combined processes read about 2.1 GB. This narrows the work to first-query
materialization/validation plus session-lifecycle effects, but does not isolate
payload parsing from cold-page reads or collection setup. Runs were sequential,
cache state was not controlled, and no page-cache eviction was performed; do not
claim an accepted speedup from this matrix. Receipts are under
`receipts/integrated-query-cost-map-20261224/` with route-specific directories.

## Isolated full, incremental, and freshness passes (2026-12-24)

To avoid changing or copying the canonical Ricons index/data, indexing was run
against a disposable detached worktree of this code repository at `cd1dd5a2b0da`
(6,658 checkout entries; one controlled root-level Rust probe). The worktree and
its generated `.zvec-grep` index were removed after receipts were written.

- Full rebuild: 20.80 s engine pass / 20.88 s process wall; 2,931 files and
  77,410 entities. Largest reported stages were `index_commit=18.5 s`,
  `index_streaming=10.6 s`, `index_optimize=9.3 s`,
  `index_forced_seal_fragments=8.5 s`, and `index_prepare=4.9 s` (these timings
  overlap/nest; do not sum them). `/usr/bin/time`: user 57.37 s, system 2.82 s,
  max RSS 1,047,392 kB. Per-process PSS during this pass was not sampled.
- One-file incremental update on the same 2,931-file index: 806.9 ms; result
  reported 1 file and 1 entity. `index_streaming=0.4 s`, commit/scan/optimize
  about 0.1–0.2 s each; max RSS 263,220 kB.
- No-change pass immediately afterward: 95.8 ms; 0 files/0 entities; max RSS
  61,704 kB and no file input reported by `/usr/bin/time`.
- FTS-only verification query `stage1_costmap_probe` returned exactly one hit
  at `stage1_costmap_probe.rs` after the update (48.3 ms); the changed marker
  was discoverable. The scratch output, before/after probe bytes and hashes,
  harness patch, timing logs, and host snapshots are preserved under
  `receipts/integrated-query-cost-map-20261224/incremental-harness/`.

The incremental opt-in was a two-line change to the ignored-measurement test
harness; its patch is preserved (SHA-256 `87fc0bf6…ecb63fe7`) and the source was
restored after the pass. These indexing numbers describe a code-repository
scratch workload, not the Ricons production corpus. They support a baseline
cost map but do not settle B2 across representative production scales.

## 2026-12-24 — 0111 query-load attribution and candidate disposition

Added `findings/integrated-0111-query-load-attribution-20261224.md`. The trace-off
fresh-session combined sample has `load_results=1,006 ms` and ~2.10 GB process
reads; the warm traced Round29 sample has `load_results=217 ms`. Three native
Collection::Open intervals total ~5.98 ms, so Collection::Open alone is not the
one-second cause. The warm trace exposes 292 entity rank-row requests across 137
IPC batches (43,267 persisted rows; 76.3 MiB projected input buffers) plus 12
single-row entity hydration fetches. Source confirms row selection occurs after
reading each touched RecordBatch, but the trace's projected buffer total is not
an actual physical-read count. Candidate payload validation remains required.

The vector route cache-off/on p50 gap (235.8/36.3 ms) persists with OS page cache
warm. Native trace shows 20 Proxima index opens (403.8 MiB mapped; 45.1 ms event
span) and vector recall IPC activity spanning 125.3 ms. Native Collection::Open
is ~6 ms. Reopening/reinitializing native vector state is the strongest
explanation, but the exact setup/search split is not isolated.

The batch32→64 rank-fetch candidate passed its focused test and result-hash
check but showed no valid matched performance gain; it was reverted to 32. B2
is parked for the current 807 ms one-file update: optimize is about 0.1 s, while
streaming and commit dominate the measured path. No source optimization is
accepted. Next source-level target is persisted IPC record-batch sizing or
selective row access, preserving validation; vector setup timing remains an
instrumentation question. No B2 or new build was run after this assessment.

Follow-up source check: Arrow `BuildArrayFromIndices` iterates requested row
indices and copies only selected string values from mmap-backed arrays. Thus the
Round29 43,267 batch-row span and 76.3 MiB full-buffer sum are **not** evidence
that all those values were copied/read. The writer uses a `max_buffer_size / 100`
cache-flush threshold (default constructor implies 1 MiB; call-site value remains
to be confirmed). Before trying smaller IPC batches, instrument selected output
bytes and per-file resident deltas; otherwise batch-size changes may add writer
and metadata overhead without reducing physical reads.

## 2026-12-24 — direct vector-init and physical-read attribution

Added `findings/0111-vector-init-and-physical-io-attribution-20261224.md`.
The trace-enabled first vector query read 2,017,632,256 bytes by process phase:
35.96 MB embedding, 1.213 GB recall, 768.70 MB rank load, 0 hydration. After
access, 20 Proxima mappings totaled 423.4 MB (423.3 MB resident), 18 fragment
IPC files 854.8 MB resident, and 14 entity IPC files 766.9 MB resident. Total
IPC mapped/resident was 1.622 GB. These are mapping/residency/I/O counters, not
copy counts or proof of whole-table materialization. Selected RecordBatch buffer
spans averaged 17.6 MB/query in recall and 58.1 MB/query in rank; the first
query's 185 rank entities surfaced 186,270 payload bytes.

The 235.8/36.3 ms vector cache-off/on gap is supported by a later profiler-only
warm sample (209.3/65.0 ms among zero-read queries). Nearly all the gap is recall
(145.4/27.2 ms); rank load is ~29/30 ms. Major faults were zero, while minor
faults were ~109.6k/817. Native traces show cache-off reopening 20 vector
indexes and 32 IPC files per query versus once across a 20-query retained
session; fetch counts per query were nearly equal. This points to repeated
native open/remapping/state setup, with exact `Index::Open` versus `Search`
duration still unisolated. The prior demand-paging experiment remains NO-GO on
its controlled 0106 evidence; a 0111 reprofile was blocked before compilation
by stale external build paths/ccache setup. Temporary patch was reversed and
the 0111 SDK is unchanged; details are in the findings and candidate receipt.

New physical-I/O evidence justifies a narrow source investigation of persisted
IPC batch layout/selectivity, but no batch size changed. The main
`ChunkedFileWriter` path writes Arrow tables directly; its row-batch boundary is
not a simple exposed knob. Keep Rust batch32→64 and B2 parked. No integrity
contract was weakened and no source optimization is accepted. The trace used
refresh-off, indexing-skipped reads against the existing HIS_EMR index; no
index/dataset copies were made. The trace run skipped content prehashing to
avoid warming the cache.

## 2026-12-25 — IPC metadata prefetch attribution (checkpoint)

Added `findings/0112-ipc-metadata-prefetch-attribution-20261225.md`. Reprofiled
current combined query route with selected rank-payload bytes and per-phase
process resource samples. Result SHA stayed `f45455…50b9`; canonical manifest
SHA stayed `6d8a5f…da22`. First query remained ~2.0–2.1 GB process reads; selected
rank payload was 524,599 B for 294 validated candidates. Native per-file mincore
trace found +342.59 MiB residency during 34 IPC opens (1,611.24 MiB mapped), and
+361.41 MiB net IPC residency by max observed fetch samples. Projected IPC
buffer spans remain logical input accounting, not physical reads/copies.

Source correlation: patch 0109's row-count metadata loop calls Arrow 21
`ReadRecordBatchNumRows` once per batch; Arrow `MemoryMappedFile::ReadAt`
explicitly calls `MemoryAdviseWillNeed`. This may explain metadata-open
read-ahead, but exact causal attribution is unproven. The planned scoped Linux
`MADV_RANDOM` candidate was evaluated in the 2026-12-25 update below and showed
no standalone gain. No accepted optimization yet. Existing dirty profiling
instrumentation passed its 11-test focused suite; all run receipts are
preserved under
`receipts/selected-output-instrumentation-20261224/`.

## 2026-12-25 — bounded IPC prefetch candidates

0112 (`MADV_RANDOM` only) built and ABI/stamp checks passed (SDK SHA
`7a7c3689…cefb3f9`). It preserved result SHA `f45455…50b9`, but at 2 seconds
read 2,100,461,568 B versus Round31's 2,102,218,752 B: no demonstrated physical
read reduction. The 355.58 ms p50 is not comparable because an unrelated
`core_grammar_qualification` process was using ~100% CPU; a later 68-open trace
was page-cache warm and showed zero residency delta despite `madvise_random=1`.
0112 alone is not accepted. Details and receipts are in
`findings/0112-ipc-metadata-prefetch-attribution-20261225.md` and
`receipts/0112-ipc-metadata-random-advice-20261225/`.

Prepared 0113 to retain scoped random advice and skip Arrow's explicit
`POSIX_MADV_WILLNEED` only for sub-page mmap reads. This is grounded in the
measured open-time row-count scan: one `ReadRecordBatchNumRowsImpl` call per
batch reaches `MemoryMappedFile::ReadAt`, which currently issues WillNeed for
all ranges. Next is a generated 192-batch synthetic IPC probe (scratch-file
cache eviction only), followed by the patched build and canonical parity/query
checks. The 0113 synthetic scan will use normal and random-advice modes to
separate the small-read patch from MADV_RANDOM. The first 0113 SDK build exited
0 but reused the 0112-only Arrow library (same SHA as Round33) because 0113
lacked the `diff --git a/thirdparty/arrow/` header used by `native/build.sh` to
invalidate Arrow's ExternalProject stamps. Caught before measurement; header
fixed. Round34 is stale, preserved as evidence; rebuild to a new SDK path and
require the Arrow library hash to change. Do not start comprehensive
qualification or audit. No accepted optimization yet.

## 2026-12-25 01:30 — synthetic IPC probe and corrected rebuild

A generated 50,364,210-byte IPC file (192 batches × 65,536 int32 rows; SHA
`5f253ec5…b7089d`) was scanned only for batch row counts. With baseline
0112-only Arrow and normal advice, start residency was 0 B, end residency
50,364,416 B, and process `read_bytes` rose by 50,360,320 B. This proves the
baseline metadata-only path pages in essentially the whole synthetic file;
normal mmap readahead vs explicit WillNeed remains to be separated by the
0113-normal condition. No canonical data was read or evicted in this probe.

The first 0113 SDK build exited 0 but was stale: `libarrow.a` and SDK hashes
matched Round33 because the patch lacked the `diff --git a/thirdparty/arrow/`
marker used by `native/build.sh` to invalidate Arrow ExternalProject stamps.
Added the marker, recorded the failed semantic check, and started a new build to
`round35-ipc-subpage-willneed-sdk`. Next gate is a changed `libarrow.a` hash,
then SDK stamp/symbol verification and synthetic normal/random candidate scans.

## 2026-12-25 01:43 — 0113 candidate result and IPC body-read root cause

Round35 rebuilt Arrow after fixing the 0113 patch header; `libarrow.a` changed
from the baseline hash to `0de5955d…ccd8d15`, and SDK stamp/symbol verification
passed. The same 50,364,210-byte generated IPC file still paged in 50,364,416
bytes in both 0113 normal and random modes, so 0113 is not accepted by itself.
`strace` showed 193 WillNeed calls: a 7,976-byte footer plus 192 262–266 KiB
batch ranges. Source inspection explains this: the 0109
`ReadRecordBatchNumRowsImpl` calls the file-based `ReadMessage`; Arrow's
file-based overload reads each message body after metadata, even though this
API only needs `batch->length()`. 0113 skips sub-page metadata advice, but the
body reads are much larger.

Next bounded change (0114): read only the block metadata buffer and call the
documented `ReadMessage(metadata, nullptr)` overload, which skips the body.
Keep 0112/0113 for the first test, build to a new SDK output, and rerun the same
scratch IPC scan in normal/random modes. Preserve canonical index/cache; verify
row counts and unchanged query result before any acceptance. No accepted source
optimization yet.


## 2026-12-25 01:46 — Round36 0114 build started

The metadata-only patch 0114 passed patch application/check. Started a fresh
GCC 10 native SDK build to `.tmp/build/round36-ipc-rowcount-metadata-only-sdk`
with one `nice -n 10` worker. Pre-build snapshot: 36 GiB disk free, 9.1 GiB
available RAM, CPU PSI avg10 0.00, IO PSI avg10 0.24, load 3.26; an existing
zvec server was using about 107% CPU, so the build is deliberately low-priority.
Build and host before/after receipts are in
`receipts/0114-rowcount-metadata-only-20261225/`. Do not interpret the build as
complete until its exit status, Arrow hash, stamp and ABI checks are verified.


## 2026-12-25 01:50 — Round36 synthetic read-amplification result

Round36 0114 SDK passed `native/build.sh --check` and `native/verify.sh`; its
Arrow hash changed from Round35 and the synthetic probe linked to it. All
conditions returned the correct 12,582,912 rows. The 0112–0114 normal scan
still read 50,364,416 B, but with MADV_RANDOM it read/resided only 815,104 B
(98.38% below baseline normal). The traced random scan made one 7,976-byte
footer WillNeed and no batch-body WillNeed; 0114 stopped the 192 full-body
reads and 0112's random mapping advice prevents normal mmap readahead. This is
synthetic-only evidence, not a canonical query result. Next: build/run focused
engine tests against Round36, then use the safe read-only query runner for result
parity; do not evict or otherwise manipulate canonical cache/index. No broad
qualification or audit.


## 2026-12-25 02:02 — 0114 canonical parity passed; next bottleneck remains

Round36's release `runtime_starvation` test binary loaded the exact Round36
SDK and the read-only canonical query passed: first-result SHA equals the
verified baseline (`f45455b3…50b9`), 9/9 queries had hits, and manifest plus
canonical file stats were unchanged. Refresh/indexing were off; no OS cache drop
or full index snapshot occurred. One-run process read_bytes at elapsed 2 s was
1.205 GB vs Round31's 2.102 GB, but the later candidate may have had warmer OS
cache and more available RAM, so this is not causal evidence. Detailed receipts
are in `receipts/0114-rowcount-metadata-only-20261225/canonical-query/`.

0114 remains the current research candidate based on the isolated synthetic
98.38% byte reduction and query correctness. Next Stage 1 bottleneck to
attribute: the current first query reports ~463 ms recall, ~358 ms load-results,
~198 ms embedding, and ~1.205 GB process reads by elapsed 2 s. Reuse existing
traces/findings, choose a minimal read-only measurement, preserve canonical
cache, and continue with the largest avoidable work. Do not start comprehensive
qualification/audit/RAG.


## 2026-12-25 02:13 — normalized patch stack rebuilt and verified

Normalized the 0112–0114 unified diffs without changing applied source. All
three patches reverse/apply cleanly; `git diff --cached --check` is clean.
Round37 rebuilt from the normalized artifacts; `native/build.sh --check` and
`native/verify.sh` passed, and its C API library SHA is exactly Round36's
`4d55ea4d…6057b39e`. The prior canonical test therefore loaded byte-identical
code. Keep Round37 as the active SDK and continue profiling the remaining
recall/load-results cost.

## 2026-12-25 02:58 — 0115 vector lifecycle/fetch attribution

Round38's diagnostic trace passed native SDK verification and canonical result
parity (9/9 queries, first-result SHA `f45455b3…50b9`; canonical before/after
files unchanged). It records 20 distinct Proxima files opened and searched once
per cache-off query (180 events over nine calls; 403.8 MiB aggregate file size,
not a physical-read claim). Repeated-call event spans: vector open median
159.4 ms, vector search 129.7 ms, native fetch 130.1 ms; these segment events
overlap, so they are not additive. Detailed attribution and limits are in
`findings/0115-vector-open-search-timing-20261225.md`.

The new actionable cache-independent bottleneck is early per-segment row
materialization: 11 segments each fetch 200 rows × five columns, 2,200 rows
before the global native top-200 merge. Keep top-k=200 and cache behavior
unchanged. Next: prototype post-global-top-200 scalar fetch for the plain vector
case, with a fallback for grouped/vector-output/field-dependent query forms;
add multi-segment result-parity tests first. Do not run performance timing while
the unrelated CPU-heavy test remains active.

## 2026-12-25 04:20 — 0116 deferred scalar fetch after global top-k

Implemented and packaged `native/patches/0116-late-vector-topk-materialization.patch`.
For plain vector queries only, segment id/local row id/score cross the native
global top-k; selected scalar rows are fetched afterward and restored to global
rank order. Existing field-dependent, grouped, and vector-output paths retain
the old materialization path. The expanded native regression covers two
populated segments, an empty segment, ties across segments, multiple returned
rows per segment, requested-field correctness, score association, and global
ordering. `VectorRecallTest.*` passed 9/9, `ForwardRecallTest` 37/37, and
`InvertRecallTest` 32/32; the Rust storage API regression passed 1/1. The
separate native `sqlengine_test` target does not compile because its existing
`MockSegment` leaves several pure `Segment` methods unimplemented; 0116 does not
modify either interface or mock. Native SDK stamp/ABI checks passed; SDK SHA is
`8fd1e25ed42c505636deb9b7341ffe7a875ef80e2e21d6ae7199602ec4b296dc`.

Canonical result parity held (`f45455b3…50b9`) and the manifest SHA remained
`6d8a5f2d…da22`; before/after canonical metadata snapshots matched. Round38
0115 cache-off materialized 2,200 rows/query (19,800 across 9 queries); Round39
0116 materialized 200/query (2,200 across 11 queries), an 11x / 90.9% reduction.
The summed segment fetch spans fell 5.803 s to 0.209 s across runs but overlap
and are not wall-clock or physical-I/O evidence. End-to-end cache-off p50 was
281.848 ms vs 280.933 ms; no demonstrated median speedup, and Round39 host load
was higher. Keep 0116 as a work-elimination improvement, not a latency claim.

A separate cache-on run (36 queries, p50 51.403 ms) emitted only 20 native
vector-index opens total, versus 20/query cache-off. The read-session cache
retains the `IndexStore` for 60 s and the daemon enables it; no cache-policy
change is proposed. Follow-up attribution found 20 distinct sub-index files,
one search per file/query, with no duplicate opens; see the 0117 checkpoint and
`findings/0117-recall-depth-probe-20261225.md`.
Detailed 0116 evidence: `findings/0116-late-vector-fetch-20261225.md`.

## 2026-12-25 04:50 — 0117 maps the remaining vector-search cost

The Round39 cache-on trace maps 20 distinct Proxima sub-index files to 11
native segments. Each path is opened once per cached session and searched once
per query; `CombinedVectorColumnIndexer::search` loops distinct block indexers
and translates disjoint block-local ids. No duplicate file search was found.
Inner index-search spans sum 4.878 s/36 queries; enclosing vector-recall spans
4.946 s/36, a 68 ms aggregate difference (about 1.9 ms/query) before allowing
for nested timing/overlap. Post-global-top-k scalar fetch is 108 ms/36 queries.
The large recurring work is therefore the Proxima searches, not their native
merge.

A temporary depth override compared initial recall depths 50/100/150 against
the committed 200 on `pdf export controller`, cache-on, one run each. All three
lower depths changed the exact first-result SHA from `f45455b3…50b9` (candidate
SHAs `e46e13ae…cafa68`, `f133adcf…ef24a8a`, `ac3ee5dc…9f29759`) while still
returning 10 hits. Their p50s (25.304/32.424/37.591 ms) are not wins because
results differ. For this query, 200 is required under the current exact-result
contract. No production code or setting changed; source and original test
binary were restored. Detailed evidence: `findings/0117-recall-depth-probe-20261225.md`.

Next: inspect Proxima search internals for structural, semantics-preserving
work elimination and resume investigation of the unisolated cold IPC/read path.
Do not lower recall depth, broaden cache policy, or claim cold physical-I/O
benefit without evidence. No comprehensive audit/qualification/RAG work.

## 2026-12-25 05:40 — 0118 moves unique C API result payloads

Packaged `native/patches/0118-c-api-move-unique-doc-results.patch`: move uniquely owned `Doc` values through the C query/fetch wrappers, retain copy fallback for shared pointers, and move the fetched result map into conversion. Docker SDK build and native ABI/symbol verification passed (SDK SHA `32e9a1cb…8fdda98`). Round40 against the unchanged canonical index returned 35/35 positive queries and preserved the full serialized first-result items hash (`f45455b3…50b9`). This proves output parity and deterministic deep-copy elimination on the unique-owner path, not an end-to-end speedup; there is no matched timing control.

Round40 vector trace: 20 distinct vector-index opens total across 35 warm-cache calls, but 700 searches (20/query), 385 segment-recall events, and 350 post-top-k fetch events. The active persisted indexes are Flat (`IndexType=1` in Round49). Runtime dispatch is through `FlatStreamer::search_bf_impl`, not `FlatSearcher`; the latter's context instrumentation is not on this query path. Round52 found 756 `FlatStreamerContext` rebinds over 780 searches, but their instrumented span (including trace formatting/writing) was only 0.565 ms total versus 5.258 s of summed vector-index search spans. Do not optimize context ownership on this evidence. The active Flat path performs exact search and local top-k; do not reduce recall depth or substitute an approximate index. Details: `findings/0119-flat-streamer-context-rebind-20261225.md`.

Next: attribute the exact `FlatStreamer` feature-scan work and resume the unisolated cold IPC/read path using synthetic files only. Preserve canonical index and current recall depth. Keep timing claims separate from summed nested native spans.

## 2026-12-25 06:49 — 0119 attributes the live FlatStreamer context rebind

Round49 confirmed all 20 opened vector indexes report `IndexType=1` (`kFlat`). Correct dispatch tracing showed `Index::_execute_dense_search` reaches `FlatStreamer::search_bf_impl`; prior `FlatSearcher` and HNSW hooks were not on this path. Round52 (cache-on, 4 s, 39 queries) recorded 780 counted searches and 756 context resets across 20 worker threads. The reset trace span had p50 0.673 µs, p90 1.127 µs, max 3.134 µs, 0.565 ms total; this includes trace formatting/writing and is an upper bound. Summed `vector_index_search` spans were 5.258 s (nested/concurrent, not wall time), so rebind is not a worthwhile target. Full first-result hash matched `f45455b3…50b9`; all 39 queries had positive hits; canonical manifest was unchanged. See `findings/0119-flat-streamer-context-rebind-20261225.md` and receipts under `receipts/0119-flat-context-rebind-20261225/round52-flat-streamer-context-trace-cache-on/`.

One earlier `a5be…` result-hash outlier did not reproduce in 14 subsequent short/long baseline repeats or an instrumented repeat; keep it noted as low-reproducibility output variance, not attributed to an SDK change. Next: measure Flat feature scanning / cold IPC on synthetic files; no context-owner or recall-depth change.

## 2026-12-25 09:25 — 0124 removes IPC body copies for sparse row fetch

The synthetic IPC attribution isolated projected-body materialization: for
200 scattered rows across 32 batches, 4 projected columns and 11 cold 54.28 MB
files, the body-copy + `MADV_RANDOM` control read/resided in 20,594,688 bytes;
zero-copy mapped bodies + `MADV_RANDOM` used 2,998,272 bytes (6.87x lower) with
identical validated selected values. Zero-copy + normal mmap advice reached
54,280,192 resident bytes (18.10x the random-advice candidate), so random advice
remains necessary. Added native patches 0119/0120; native `mmap_store_test`
passed 45/45 and SDK/ABI verification passed. A guarded canonical warm query
preserved the first-result hash and positive 10-hit outputs, but the 13-vs-14
query windows are not a timing comparison. Details and receipts:
`findings/0124-selected-row-residency-20261225.md` and
`receipts/0124-selected-row-residency-20261225/`.

No cold canonical eviction was attempted: host availability was about 2.6 GiB
with elevated I/O and memory PSI. Next, only when pressure is low, consider a
matched read-only baseline/candidate check with targeted eviction of the 31
scalar IPC paths in the prior query trace (1,559,608,822 bytes), and pre/post
residency verification (never global `drop_caches`). Keep
working on the separate Flat exact scan; earlier scratch-reuse and batch-kernel
probes did not show a repeatable wall-time gain. No broad Stage 1 completion or
end-to-end speedup is claimed.

Source-level next lead (unmeasured): once the Flat top-k heap is full,
`ailego::Heap::emplace` constructs an `IndexDocument` before comparing score
with the root; `IndexDocument::operator<` compares score only. The source audit
found no custom comparator path, and the threshold check precedes base-heap
insertion. A strict score precheck appears equivalent but still needs tie,
threshold-boundary and non-finite-score tests before measurement. The earlier
0111 query trace identifies 31 scalar IPC fetch paths (1,559,608,822 bytes) for
a narrower eventual cold-read allowlist; do not evict anything while host
I/O/memory pressure remains elevated.

## 2026-12-25 09:59 — 0124 targeted-cold canonical follow-up

The cold scalar-IPC pair actually ran (Round67 baseline, Round68 candidate)
after both resource gates passed. The 31 historical query-touched scalar IPC
files were at 0 resident bytes before each run. First-result SHA and all 10-hit
query outputs matched; canonical manifest/index/lock metadata stayed unchanged.
Afterward, targeted IPC residency was 689,895,940 B baseline vs. 33,841,152 B
candidate (20.39x lower). `/proc` process `read_bytes` was 1,117,216,768 B vs.
33,841,152 B, but the baseline also faulted vector-index pages that stayed warm
for the candidate; do not attribute that 33x difference to 0124. Query p50 was
303.1 vs. 277.6 ms with 10 vs. 11 queries, a single non-matched pair; no latency
claim. Candidate major faults were higher (8,251 vs. 4,361) while bytes moved
were lower. The prior Round65 attempt was rejected before query due to a
full-vs-short HEAD guard mismatch; corrected Round67/68 passed. Full evidence is
in `findings/0124-selected-row-residency-20261225.md` and
`receipts/0124-selected-row-residency-20261225/cold-canonical/`.

Next: proceed with the already-prepared, unmeasured `IndexDocumentHeap`
full-heap score precheck and direct tie/threshold/NaN tests; do not reuse the
confounded process-read ratio as an optimization result.

## 2026-12-25 10:47 — 0125 heap precheck correctness checkpoint

- Prepared `native/patches/0121-indexdocumentheap-fast-reject.patch` (SHA-256
  `b18738f4a27b968dc23e9dc8b40dcf179aa5f1b8f6ca683bc8839526136417cb`). It
  moves the existing strict top-k comparison ahead of `IndexDocument` construction
  after the heap is full; threshold acceptance remains first and unchanged.
- Source proof: `IndexDocument::operator<` compares only score; the base max-heap
  rejects a full-heap candidate unless `score < front().score()`. The precheck
  duplicates that exact predicate before constructing the temporary object.
- Focused test binary passed 5/5, including root ties, strict replacement,
  threshold equality, the indexed overload, above-threshold values, and NaN.
  Receipt: `receipts/0125-indexdocumentheap-fast-reject-20261225/manual-test.log`
  plus `manual-test-environment.txt`. This is correctness evidence only; no
  performance claim yet.
- Official pinned-container native SDK build is running from this research
  worktree with the complete patch stack. A first build invocation was
  accidentally launched from the main worktree's scratch path; its generated
  SDK was removed and is excluded from evidence. The main tracked worktree state
  was unchanged. Use only outputs under this research worktree from here onward.

Next: finish the official SDK build/test, then paired exact-query measurements
against the pre-0121 SDK. Accept the heap change only if exact-result parity and
repeatable end-to-end benefit survive controlled conditions; otherwise remove
it. Continue the integrated `cd1dd5a2` comparison and assess the remaining core
costs before declaring Stage 1 complete.

## 2026-12-25 10:57 — 0125 pinned native build checkpoint

- The complete pinned Docker build (GCC 10 / CMake 3.31.6) succeeded through
  1,108/1,108 tasks. SDK: `.tmp/build/0125-indexdocumentheap-fast-reject-candidate-sdk/`,
  C API SHA-256 `4bd4f4db07c136c44d4ec94bf1fc643afb239781a883ff71dad336cc15d6c047`.
  `native/build.sh --check` and `native/verify.sh` passed.
- Compiled the focused native test with the pinned GCC 10 toolchain and ran it:
  5/5 passed. Receipt includes build log, compiler-10 test log, SDK and patch
  hashes, and verifier output under
  `receipts/0125-indexdocumentheap-fast-reject-20261225/`.
- `ZVEC_SKIP_TESTS=ON` correctly omits the CMake `search_heap_test` target in the
  SDK build, so the focused test was compiled/linked directly against the
  just-built native sources and libraries; this was not a test failure.
- A clean detached baseline worktree at `cd1dd5a2b0da82654a9aeafee2c0495cfb443d27`
  now exists under `.tmp/baseline-cd1dd5a2`. The retained Round26 baseline SDK
  passes that commit's `native/build.sh --check`; no dataset/index was copied.

Next: build baseline and candidate `runtime_starvation` test binaries from their
exact Rust commits; run matched cache-on/off query arms with result-hash and
canonical-content checks. Separately measure the pre-0121 SDK against 0121 on
the same current Rust binary to isolate the heap patch. Retain the 0121 patch
only if repeated measurements support a meaningful E2E win.

## 2026-12-25T11:52:42+07:00 — Stage 1 convergence closeout

- Final integrated candidate is Rust 3db4a6eb1f48a23191e576d8b9b3633f1468a705 with Round62 SDK SHA-256 4f167fe25f177fb0b0ebfb4ab80bbe90f1461b8dfbd569dc0bdbcac0126f996f; baseline is cd1dd5a2b0da82654a9aeafee2c0495cfb443d27 / Round26 SDK. Report: findings/stage1-convergence-closeout-20261225.md.
- Integrated warmed E2E query p50 improved 11.4% (read-session cache off) and 30.8% (cache on), with exact 10-hit expected result hashes in both measured runs per arm. Targeted-cold 51-file A/B read counters fell about 79.5%; one baseline ordered hash anomaly was not repeated and follow-up order-insensitive item hashes matched across four runs. Report retains the anomaly caveat.
- Synthetic index/update probe generated 240 files / 38,400 entities in .tmp and cleaned its temporary indexes. Initial build was effectively tied. One-file update timings were noisy (candidate median 498ms vs baseline 395.5ms over four each); the matched stage pair was 376ms vs 388ms. No update speedup/regression attribution is claimed; per-file seal remains no-go.
- 0121 heap precheck passed native correctness 5/5 but showed no repeatable normal cache-on E2E benefit; removed from active patch stack, exact patch/hash retained in the 0125 receipt. Final Round62 native patch-stack check and symbol verification passed.
- No canonical data/index was cloned or written. Read-only query metadata inventory was unchanged. Removed the task-created baseline worktree, rejected 0121 builds, and temporary test executables; available disk increased about 1.30GB. Preserved raw receipts, probe diffs, research tools, Round26 baseline and Round62 final SDK.
- **Engine-core Stage 1 convergence complete; ready for independent core audit, not whole-application qualification.** There was no single app-lifecycle run combining indexing, incremental maintenance, and query: query used the engine test API on the real read-only Ricons index; indexing/update used generated synthetic data. The audit, formal qualification, and RAG have not started. Remaining limits: exact 20-index Flat scan/676,984 vectors, non-zero filesystem freshness floor, no production-scale ingestion run, synthetic incremental timing variance, and the single non-repeatable baseline ordering hash.

Next: independent core audit is a separate activity; do not treat this Stage 1 closeout as audit or formal qualification.

## 2026-12-25 — Application-level lifecycle measurement (0127)
- Completed a public-path run on candidate `7a4705981324aaea0424738249b60a817c512c46`: release CLI → daemon → stdio MCP `agent` toolset. Workspace and app home were isolated; the local `embeddinggemma-300m` Q8 model ran on CPU.
- Full synthetic index (126 Rust files + `Cargo.toml` = 127) took 334.607 s in the index job and 334.95 s at the CLI. Daemon CPU was 1,317.23 s; process read/write counters were 2.98/44.22 MB. Result: 1,213 entities, zero failures. No per-phase embedding/native timings.
- Five warm MCP searches: 65.1–96.9 ms, median 74.3 ms. One targeted source/index page-cache cold/warm pair: 136.276/97.106 ms; cold process reads 3.37 MB, warm 0. Six-file add/modify/delete CLI times: 1.982/1.302/0.414 s; daemon writes: 14.63/14.12/18.15 MB. Modify CLI reported 5 modified/55 entities despite six source edits; all six new markers verified afterward, watcher boundary unresolved.
- Idle for 40.48 s with no requests: 0.09 daemon CPU-s; PSS 649.4 MiB, RSS 653.8 MiB, 102 threads stable. Scratch-only idle TTL was 15 s (production default 4 h). Restart’s first MCP query took 551 ms and found a persisted marker; daemon status was 127/127. Scratch server stopped.
- Absolute synthetic run only; no baseline A/B, cold-model read, real-repository full application lifecycle, phase timing, or device-level I/O attribution. No optimization applied. Details: `findings/application-level-performance-20261225.md`; one-page: `findings/application-level-performance-20261225.html`; raw receipt: `receipts/0127-application-level-lifecycle-20261225/`.

## 2026-12-25 — Application-level root-cause follow-up (0128)

- Report: `findings/application-level-rootcause-20261225.md`; raw stage, process, model and read-only-query receipts: `receipts/0128-production-config-rootcause-20261225/`.
- Corrected interpretation: the prior 334.6 s / 1,213-entity run used non-production `local/embeddinggemma-300m` Q8 CPU. Reproduction was 319.138 s engine; `index_embedding` accumulated 317.466 s (99.5%). Same-shape synthetic Model2Vec/CPU run was 0.860 s engine. Ricons workspace manifest has no persisted embedding-model ID, so current worktree default is confirmed, but historical index provenance is not.
- Model2Vec full 43,013 entities: 3.498 s engine / 4.032 s MCP wall; prepare 755.8 ms, embedding 258.4 ms, commit 2.483 s, optimize 1.893 s (spans overlap). Forced fragment seal 1.272 s is the leading named substage. Production-model indexing is native-storage dominated at this scale.
- Six-file add/modify/delete daemon writes on 1,213 vs 43,013 entities were 19.08/26.02/18.36 MB vs 20.28/24.02/18.06 MB. Retained index growth was 5.615/5.487/0.129 MB in both sizes. Fragment store accounts for most add/modify retained growth; writes do not scale linearly with the 36x corpus size through 43k. Exact physical bytes per component remain unmeasured.
- 0127 idle 649.4 MiB PSS / 102 threads was the EmbeddingGemma scratch process: 338.3 MiB file-backed, 311.1 MiB anonymous. Model mapping is 327.1 MB; allocator reported 59.1 MB in-use + 97.9 MB retained-free after indexing. Model2Vec after incremental work: 167.5 MiB PSS at 40 s idle, 33.9 MiB file-backed, 133.6 MiB anonymous; after 43k full indexing internal PSS was 307.9 MiB and allocator retained-free 293.1 MB. This supports full-index allocator retention; no leak conclusion.
- Successful read-only candidate direct CLI query on existing Ricons index (746 files / 3.06 GB) took 2.370 s with refresh off; before/after inventory hashes matched. One query only; cache state uncontrolled. A separate installed-daemon CLI attempt failed before returning a result and is not counted as a successful query.
- Measurement-only source hooks were reverted and pre-hook hashes match. The initial 0128 outer process deltas sampled the stdio bridge, not daemon; those fields are invalid. We use internal daemon resource-profile intervals and corrected-PID large modify/delete measurements; caveat is documented. No optimization implemented; no canonical index mutation.

Cleanup completed and recorded in `receipts/0128-production-config-rootcause-20261225/cleanup-result-20261225.md`: task scratch, stale round SDKs and old `build-native` output removed; active target/round62 SDK/source and all receipts preserved. No optimization, audit or RAG started.

## 2026-12-25 — Potion-only lifecycle rerun (0129)

- Corrected model chronology in `findings/potion-only-app-rerun-20261225.md`: assistant explicitly hard-coded `local/embeddinggemma-300m` in 0127 CLI commands because its local Q8 artifact was available, incorrectly treating it as representative. No user-approved model change occurred; no source/default/installed runtime was changed. The current work remains on Potion.
- Fresh Potion/Model2Vec CPU application run, same generated workload shape (127 indexed files, 1,213 entities): initial 847.867 ms engine / 1,197.961 ms MCP; five repeated post-index query median 21.039 ms; restart-to-first-query 291.024 ms. Index status confirms local `potion-code-16m-v2`, dimension 256.
- Add/modify/delete (6 files each): 244/493/407 ms engine, 18.03/26.60/19.07 MB daemon writes, 5.615/5.492/0.129 MB retained growth. Initial native optimize span 615.5 ms; embedding span 5.91 ms. Single run, shared host; no cold-query claim.
- Idle after the full synthetic lifecycle: 404.0 MiB PSS, 370.6 MiB anonymous / 33.4 MiB file-backed, stable over 40 s; 104 threads at final snapshot, including 3 profiler writers. One separate raw MCP search response returned `freshness: fresh` and five hits.
- Exact runner, profiles, process/host snapshots, queries and workload provenance: `receipts/0129-potion-only-app-rerun-20261225/`. No canonical/runtime changes.

## 2026-12-25 — Native write-path cost-floor campaign (active)

Mission: optimize only the native write/commit/seal/maintenance path using Potion Code 16M v2 / Model2Vec / CPU with effective config unchanged. No read-side work, production/canonical index mutation, RAG, or security audit. Preserve durability, freshness, recovery, query results, and avoid shifting cost to deferred maintenance, queries, disk growth, or memory. Update this section at each decision/measurement boundary.

### Starting evidence and provisional gates

- Current baselines: 0129 Potion app rerun, 127 files / 1,213 entities: initial 847.867 ms engine; modify six files 493.154 ms; delete six 407.485 ms. 0128 Potion large generated corpus, 4,307 files / 43,013 entities: initial 3.498441 s; modify 644.046 ms; delete 377.956 ms. Current worktree HEAD is 3e4bee25; baseline candidate binary provenance and SDK are in the 0129/0128 receipts.
- User's provisional gates: initial 1,213 entities ≤730 ms; initial 43,013 entities ≤3,140 ms; modify ≤440/590 ms; delete ≤345/320 ms, respectively. Estimate the attainable floor from profiled mandatory work; adjust only with explicit evidence and record the reasoning.
- Fresh 0129 initial spans: prepare 15.462 ms, embedding 5.910 ms, Rust `index_commit` batch timer 81.947 ms (4 commit-sink batches, not 4 native durable commits), streaming 207.627 ms, optimize 615.507 ms; forced fragment/scalar seal 259.212/248.078 ms. These spans overlap. 43k evidence: prepare 755.816 ms, embedding 258.419 ms, Rust `index_commit` batch timer 2.483477 s (135 commit-sink batches, not 135 native durable commits), streaming 1.515480 s, optimize 1.892776 s; forced fragment/scalar seal 1.271912/239.892 ms.
- Incremental six-file writes are ~18–27 MB but retained growth is ~5.5 MB for add/modify and ~0.13 MB for delete at both 1.2k and 43k corpus sizes. `/proc` `write_bytes` is process-attributed, not device or per-component physical I/O. No full-corpus-size-proportional rewrite is established through 43k entities.

### Preserved prior outcomes

- Native per-file eager seal (B2) is NO-GO: eight `Collection::seal` calls cost 1.927 s; initial index 0.936→2.065 s and whole probe +44% for ~0.19 s update savings. Do not repeat absent a different mechanism/evidence.
- Rust per-file window flush did not create native boundaries and still compacted the mixed segment (NO-GO). The current native-algorithm E1 in `docs/native-algorithm-opportunities-20261213.md` is an unrun per-thread CPU attribution diagnostic; it is not permission to change HNSW parameters. Separately, historical bounded:4/deferred-maintenance results in `docs/premerge-recovery-20261204/D3-REGRESSION-EVIDENCE.md` are ineligible under this campaign's no-deferral/no-query-cost/no-disk-growth constraints.
- B2 source profile: default maintenance thresholds min_garbage=0.40 / min_efficiency=0.50; evacuation must rewrite live rows before reclaiming dead rows. Finish selects a maintenance plan and calls native `optimize_segments`; segment composition is a plausible amplifier, not yet an exact cause.

### Current work plan (updated after the FlatStreamer 256 KiB matched campaign)

1. **Done:** read architecture/native contracts, trace Rust finish into C++ `CollectionImpl`/segments/storage, and build the profile-only native SDK in COW scratch.
2. **Done, partially:** capture lifecycle-aggregate native write counters and one baseline large-corpus strace with syscall payload grouped by storage family. Remaining: explain the ~12.6 MB `write_bytes` gap and obtain component attribution for the candidate/small corpus if a clean, safe window is available.
3. **Done for one bounded mechanism:** reduce FlatStreamer reservation from 4 MiB to 256 KiB; keep the patch integrated because it preserves format/read compatibility and deterministically reduces retained capacity. It is not a latency promotion: full-index gates and cost-floor evidence remain open.
4. **Done:** two counterbalanced baseline/candidate lifecycles across 1.2k and 43k synthetic corpora with matched add/modify/delete, plus a warm-query guard and third build/correctness-only pass. Preserve the timing caveats and do not treat noisy trends as causal.
5. **Next:** split native commit/optimize/seal costs per operation and storage collection; separate required payload, ID-map/SST maintenance, and mmap/page-writeback effects. Only propose another non-deferred change if this attribution supports a floor-reaching hypothesis. Keep durability, freshness, recovery, query-result and compatibility gates.
6. Clean only unreferenced build/scratch artifacts and record exact paths/bytes. Main evidence: `receipts/0130-native-write-campaign-20261225/`; current report: `findings/native-write-path-campaign-20261225.md`.

### Historical native timeline checkpoint — 2026-12-25 (later superseded by the FlatStreamer matched campaign below)

- The existing E1/M4 profile is diagnostic, not a matched speed comparison. A 1,213-entity E1 sample was 791.711 ms and the separately isolated native-profile sample was 975.521 ms; 43,013 entities was 3,158.633 ms. The 0129/0128 baselines remain 847.867 ms / 3,498.441 ms. Do not infer improvement/regression from these unpaired runs; small-run spread alone is material relative to the 730-ms gate.
- Diagnostic sample stage totals (overlapping): 1.2k `prepare=19.9 ms`, `embedding=7.1 ms`, `streaming=236.3 ms`, `optimize=707.5 ms`, forced fragment/scalar seal `289.7/279.3 ms`; 43k `prepare=654.8 ms`, `embedding=227.5 ms`, `streaming=1,368.5 ms`, `optimize=1,732.2 ms`, forced fragment/scalar seal `1,181.2/206.1 ms`. These are E1-specific observations, not new baseline gates.
- Existing native counters identify work but not ownership yet. At 43k, cumulative `staging_write_total` was 1,717 ms wall / 1,587 ms thread CPU across 412 batches; FTS finish 964 ms wall / 356 ms CPU (merge 335 ms; final batch writes 227 ms over six calls); forward batch was 327 ms. At 1.2k, FTS finish was 60.6 ms wall / 26.6 ms CPU; staging-write spans were 47.3 ms across 19 batches. Sum of per-batch wall spans can overlap and is not application wall time.
- Full-index process `write_bytes` was 43.91 MB / 168.05 MB, while net retained index grew 9.18 MB / 133.87 MB. Retained deltas by component (1.2k → 43k): fragments 7.36 → 86.65 MB; entities 1.34 → 43.25 MB; files 0.36 → 3.85 MB; directories 0.126 → 0.126 MB. This ratio is only process-write-bytes/net-size, not physical-device amplification or proof of a redundant rewrite.
- C++ source inspection confirms `close_unsafe()` calls `flush_unsafe()` during close; the prior eight collection-flush events include four close-time empty flushes, so they are not evidence of repeated expensive optimize work. Existing profile logs put those later empty flushes below 0.2 ms aggregate.
- Per-collection/segment `CollectionImpl::optimize` phases and `SegmentImpl` forward/scalar/FTS seals were not separately timed at this checkpoint. The profiling-only applier remained confined to the COW native source copy `.tmp/build/round63-native-finalize-profile-source`. Docker job `job-3072301-682` was active at that point; it later completed, and the official patch-stack build/check passed as recorded in the latest section. No canonical index/data or installed runtime was touched.
- This historical next-step note was superseded by the subsequent 0121 FlatStreamer campaign: matched A/B and correctness verification are now recorded below. Per-operation finalize phase attribution and full physical-write attribution remain open; no cost floor has been proven.

## 2026-12-25 — Native write-path continuation: FlatStreamer reservation (supersedes the prior “no matched A/B yet” note)

- Stayed on Potion Code 16M v2 / Model2Vec / CPU. Read the architecture + native specification, E1/native profile, B2 status, previous forced-seal and storage-amplification evidence. Did not reopen read-side optimization, did not repeat rejected per-file seal or deferred-maintenance variants, and did not touch canonical/production indexes.
- Identified a concrete persisted-capacity cost: `FlatStreamer::kDefaultSegmentSize` was 4 MiB; `FlatStreamerEntity::alloc_segment` appends that capacity, and `IndexMapping::append` extends the file with `truncate`. Added `native/patches/0121-flatstreamer-segment-reservation-256k.patch` (256 KiB, still block/page aligned). Official pinned build, `native/build.sh --check`, and `native/verify.sh` passed. SDK SHA `38f01349bb8a9112c40d8e54301437004034b2802d9af3c8f99723202f101737`, matching the directly built candidate. Build had warnings in untouched native files only.
- Corrected an invalid earlier label: receipt `candidate-256k/` was actually a 4 MiB control because its build wrapper reset the COW source before compiling. Do not use it as 256 KiB evidence. The true candidate is `effective-candidate-256k/`; second valid lifecycle is `repeat2-*`. Both valid pairs are counterbalanced and use Potion/CPU. Full receipt and correction are in `receipts/0130-native-write-campaign-20261225/flat-streamer-256k-pair/`.
- Storage: six-file add/modify `index/fragments_bf8b` net growth fell exactly 3.932 MB (5.615→1.683 MB and 5.487→1.555 MB); small initial −3.424 MB, large initial −2.261 MB, delete unchanged. Process `/proc` write-byte deltas were mixed (modify ~26 MB either way); do not claim physical-I/O reduction.
- Two-valid-pair engine medians: initial small 809→866 ms (+7%), initial large 3.945→3.534 s (−10.4%, high spread); add small 214→213 ms, add large 223→236 ms; modify small 398→423 ms, large 415→429 ms; delete small 327→319 ms, large 334→321 ms. Query warm p50 did not regress in an 8-sample interleaved guard. All full-index latency gates remain unmet; no 80%-of-gap claim.
- Native lifecycle profile counters are identical between valid control/candidate. At 43k entities: 412 batches, 90,340 staged docs, 1.755M FTS tokens / 1.048M terms, 86.0 MB FTS finish-batch bytes, 125.0 MB forward appended-doc memory, 69.7 MB evicted batch bytes; zero FTS spills and zero segment rollovers. Observed stage times are lower/mixed in candidate but not causal; profile is lifecycle aggregate and spans overlap.
- Reused existing `cpp-finalize-profile-v1/strace-modify/` trace for one 4 MiB baseline large-corpus six-file modify: 462 successful index `write/writev` calls = 5.369 MB (`fragments_bf8b` 2.449 MB, `entities` 2.003 MB, `files` 0.910 MB, directories 7 KB); largest outputs were IDMap SSTs 2.291 MB and 1.945 MB. There were 36 ftruncate calls including Flat `embedding.index.7.proxima` = 5,263,360 bytes, and 204 fsync/fdatasync calls = 148.5 ms. Inventory changed 172 files, net +5.170 MB; fragments +5.289 MB, files −0.126 MB. Process `write_bytes`=18.006 MB while path syscall payload was 5.369 MB; the ~12.6 MB gap (mmap dirty writeback/kernel accounting likely, not proven) is still not assigned by component. This is one baseline trace only, not a matched candidate or small-corpus component trace.
- A third official-SDK initial-only run confirmed the build and full-index correctness, but is excluded from latency due recorded host contention (load 2.8–4.5, installed `zg-2c93560` ~109% CPU plus other active processes). Second lifecycle thread sampler had a non-fatal `/proc/<pid>/task` disappearance race at shutdown; core API/process/I/O data remains usable, per-thread attribution excluded.
- Cleanup audit: removed only completed `.tmp/native-write-campaign-0131-repeat3-baseline-4m` (221,356,572 logical bytes), `.tmp/native-write-campaign-0131-repeat3-candidate-256k` (215,671,424), and `.tmp/patch-check-0121` (13,531); total 437,041,527 logical bytes. Available space rose 25,989,738,496→26,214,354,944 bytes (+224,616,448). Kept raw receipts, referenced baseline/candidate/profile SDKs, COW source, 0130 strace workspace and active Cargo target.
- Detailed report: `findings/native-write-path-campaign-20261225.md`. Campaign is **still open**: 1,213-entity ≤730 ms and 43,013-entity ≤3.140 s full-index gates are not met; exclusive cost floor is not established because stage timings overlap and full physical write bytes remain unassigned. Next work: explain the ~12.6 MB gap (especially mmap/writeback accounting), obtain a matched candidate/small-corpus component trace if host conditions permit, and split native commit/finalize phases per operation; only then pursue an evidence-backed non-deferred optimization. Preserve durability, freshness, recovery, results and compatibility.

## 2026-12-25 — 0132 targeted-writer preservation verification

- Added `native/patches/0122-preserve-unselected-writer.patch`: targeted optimize flushes (rather than seals) an unselected, below-target writer only when WAL is enabled. The regression covers live and tombstoned active writers, target tombstone removal, query filtering, reopen, and append durability.
- Full `zg_engine` suite passed twice against the exact candidate SDK: direct binary **912 passed / 0 failed / 33 ignored**; Cargo via pinned runner **912 / 0 / 33**. Candidate SDK SHA-256 `950f21ce721b45fc9ff8a9e3823116777018d6755edf98aa44230c9af58c3cc6`.
- Explained the earlier 911/1 Cargo result: Cargo's injected loader path selected stale `.tmp/build/cargo-target/debug/libzvec_c_api.so` (SHA-256 `04a7acd3be27d5c6b53d6f7feb41ede644e914a24960a4dedd95d131cc8baf5b`) ahead of the requested SDK. `verification/run-with-candidate-sdk.sh` pins the runtime path; details and logs are in the 0132 verification receipt.
- Campaign remains open. This targeted correctness change does not satisfy or revise the 0121 latency gates or establish the unresolved native write-cost floor.

## 2026-12-26 — 0133 targeted-writer evaluation and convergence

- Retained `native/patches/0122-preserve-unselected-writer.patch` (SHA-256 `68033698de3f1cc8ef80edacf99e3d6050a9e7d12534fd54a99c5810c75a3229`) as a scoped candidate/stack patch. Its predicate only applies to WAL-enabled targeted snapshot optimize when the active writer is unselected and below a positive output target; otherwise old seal behavior remains. Direct 0131 native spans show baseline writer seals of 127–360 ms (including a 6-physical/0-live tombstone-only writer) versus candidate preserved-writer flushes of 1.2–1.5 μs. This removes essentially all of the specifically identified avoidable seal cost, not 80% of total indexing.
- Candidate correctness: exact SDK SHA `950f21ce...58c3cc6`, negative control distinguishes baseline/candidate, full suite 914 passed/0 failed/33 ignored (including process-kill/reopen crash test). Live and post-restart add/modify/delete canaries pass; no machine/power-loss claim.
- Production-default work remained Potion Code 16M / Model2Vec / CPU. `model-provenance.json` verifies all ten copies' model/tokenizer payloads against the local source; source manifests match across each pair. Loaded SDK maps are recorded per run.
- Five unprofiled lifecycle pairs were attempted. Candidate `index_optimize_files` was generally lower for modify/delete, but none is a valid clean end-to-end pair: candidate I/O pressure rose in pair1 and unrelated `code-outline` Rust compilation overlapped baseline sides in pairs2–5. Do not claim stable end-to-end latency. A further run was not started while that external build was active. The candidate’s after-close index size/segment counts matched control in pairs1/3; pair2 varied by only 4,178 bytes/two RocksDB files. No write-byte or PSS penalty is established; PSS varied and swap remained zero.
- Residual audit from 0130 native profile: 43k bulk work is representation construction (FTS finish, forward/scalar/vector batches) with zero FTS spills/rollovers; IDMap batch and collection-lock wait are small. Correction from 0134: `segment_lock_wait` (~189 ms/563 calls) includes lazy scalar/FTS/doc-ID loading before the mutex acquisition; it is not a true lock-wait measurement. Finalization spans overlap, so no global cost floor is asserted. No additional patch candidate meets the evidence/ROI bar.
- 0121 remains a separate capacity improvement (4 MiB→256 KiB, 3,932,160-byte saved reservation per six-file add/modify), not a demonstrated latency change. Current state: 0122 is kept with its Rust lifecycle/crash tests; global write-path latency/floor remains unproven and would need a genuinely uncontended measurement window to close.
- Receipts: `.research/bottleneck-core-optimization/receipts/0133-targeted-writer-0122-evaluation-20261226/`; detailed evidence in its `performance/README.md`. Cleanup completed: removed only `.tmp/native-write-0133-paired-repeat` (1,076,595,541 logical bytes) and `.tmp/native-write-0133-quiet-confirmation` (717,732,265 logical bytes); receipt manifests preserve results. Retained baseline/candidate SDKs, Cargo target, prior profile source, and unrelated work.


## 2026-12-26 — 0134 matched phase evidence and residual audit

- 0122 causal native phase evidence: on two counterbalanced 128-file diagnostic profiles, writer-seal phase was 92–111 ms per modify/delete; the safe candidate's preserve-flush phase was 1–2 μs. CPU PSI was near zero, but I/O PSI avg10 was 0.78–1.71% with active `zg` daemons, so whole `c_api_optimize_segments` observed means are descriptive, not production-latency estimates. Counterfactual floor is baseline total minus measured baseline writer-seal, holding other phases fixed. Wall baseline/floor/80%-target/candidate mean: modify 228.9/127.4/147.7/138.4 ms; delete 229.5/127.5/147.9/113.8 ms. Thread-CPU: modify 117.5/60.3/71.8/66.0 ms; delete 116.8/59.2/70.7/54.2 ms. Means clear the flexible component target, but one modify pair misses; this is not a stable hard gate or a global write-path floor. Remaining 111–160 ms is selected tombstone-segment compaction; plan and manifest publication are sub-ms.
- Flush lifecycle is understood: Rust `run_maintenance` flushes dirty fragments/scalars before the planned optimize. At the targeted native optimize, the active writer is already clean, so `SegmentImpl::flush_impl` short-circuits; this avoids seal without adding deferred flush/WAL work. `collection_flush` lock waits are microseconds; actual `flush_unsafe` and selected compaction remain required.
- Large 4,300-file spans from both 0131 and 0134 are not qualified for end-to-end latency: 0131 host snapshots show concurrent `resource_boundary`/`large_components` near 100% CPU, `qmd.js embed`, and load >6; 0134 pairs 6–8 add unexplained variance, `qmd.js embed`, and a concurrent `grammar_codegen --help`/`cargo run` (~94.5% CPU). Do not average or claim end-to-end improvement. The code-outline process was left untouched; wait for a clear resource window before any further production A/B.
- Across all large attempts, post-reopen add/modify/delete text canaries pass, fragment counts/bytes and net growth match control (no segment accumulation or disk penalty), PSS varies without a candidate trend, and swap remains zero. The process `write_bytes` gap remains an accounting-domain difference (mmap/writeback/kernel metadata), not an unparsed write/pwrite path. Existing syncs are durability-related and not shown redundant.
- 0121 stays for the measured FlatStreamer reservation reduction only. 0122 stays as the safe native candidate. Native tests/SDK identity and crash-recovery evidence remain in 0132/0133; 0134 contains the additional raw profile and host receipts. Global uninstrumented end-to-end latency remains open pending an uncontended window; no further low-risk native optimization is evidenced.


## 2026-12-26 — 0135 production-size ABBA attempt and blocker

- After the first code-outline compiler exited, a follow-on `grammar_codegen --help`/`cargo run` restarted before and during 0135. The predeclared four-run 4,300-file ABBA completed, but operation host snapshots show that compiler/generator overlapping every measured modify/delete (and pair 9 add); its 90–100% CPU invalidates the full A/B. Do not average its `index_optimize_files` or mutation-to-reply values. Scratch was removed only after preserving evidence: `.tmp/native-write-0135-clean-window-abba` (717,731,949 apparent / 732,545,024 allocated bytes; free space 25,388,376,064→25,846,398,976 bytes).
- 0135 verifies both loaded SDKs by `/proc` maps and SHA-256, the same 4-file/33,514,702-byte model payload, equal per-operation source manifests, live and post-restart query canaries, identical fragment-file deltas (82→90, +1,358,849 bytes on modify; 90→92, +495 bytes on delete) and net index growth (+1,555,239 bytes modify; +128,821 bytes delete), and zero swap. PSS varied 270–334 MiB; this contaminated run does not establish a memory trend. Full details/analysis/checksums are in `receipts/0135-clean-window-large-abba-20261226/`.
- The test was not a correctness failure; it is a performance-qualification failure. A 180-second monitor now requires no `cargo`/`rustc`/`grammar_codegen` and CPU/I/O/memory PSI avg10 <1% before any new production-size A/B. The long-lived `zg-2c93560` server is not stopped; retain host evidence and rerun only when this stable resource window is achieved.
- 0136 pair11 (baseline→candidate) and 0137 pair13 (candidate→baseline) are the two qualified 4,300-file production-SDK pairs. Pair12 baseline from 0136 is excluded: I/O PSI avg10 1.58% before add and 1.21% before modify; no compiler/generator signature. Balanced means: `index_optimize_files` −32.6% modify/−67.8% delete; total `index_optimize` −10.9%/−65.6%; mutation→MCP reply +8.6% slower modify/−36.5% delete. The first arm was slower in both pair orders and modify reply reverses direction, so do not claim stable full-write latency or the 80% global-floor target. Candidate PSS is consistently +12.4–25.4 MiB at operation endpoints, mostly anonymous; two-pair means +19.8 MiB modify/+18.2 MiB delete (about 7–8%). This is consistent with the intended retained under-target writer, although exact allocation attribution/byte ceiling is not measured; process swap is zero and disk/segment growth is unchanged. SDK maps/hashes, model/source identity and all canaries pass; receipts 0136/0137 preserve raw outputs and clean scratch; full suite/crash-reopen proof remains from 0133. Keep 0122 for the directly proven seal elimination with this modest memory cost; 0121 for capacity only. Existing 0130/0134 evidence leaves required selected compaction/flush and unisolated commit/representation work; no additional low-risk native patch has demonstrated ROI. One predeclared additional ABBA is justified to test the first-arm effect; any broader latency conclusion still needs cold/warm and phase attribution.

## 0138 — quiet-window qualification explicitly pending

Owner instruction on 2026-12-26 cancelled the 180-second quiet-window wait. The watcher is stopped and must not be replaced by another watcher or PSI threshold. The predeclared 0138 ABBA was not run; clean end-to-end qualification remains **PENDING**. CPU/I/O/memory PSI and process snapshots remain telemetry for measurement interpretation, not a gate on continuing native-write investigation. 0121/0122 remain at their existing checkpoints.

## 0139 — IDMap known-empty preflight elimination (verification in progress)

The 0130 large initial-index profile reports 412 `staging_id_preflight` calls / 57.389 ms wall / 57.012 ms thread CPU over 90,340 rows. All rows are owned inserts, there are no replacements or segment rollovers, and fresh bulk IDMap buffers 262,144 keys before commit. Thus the RocksDB side is still empty through all preflight calls; the stage’s total is an upper bound (pending-overlay lookups remain), not a `MultiGet`-only measurement. Added uncommitted native patch 0123: mark a map possibly nonempty only for an existing path or after successful DB mutation, preserve pending-overlay hits, and short-circuit `has`/`multi_get` against a known-empty DB. 0121 and 0122 source are unchanged.

The isolated patched IDMap object compiled and linked into a temporary candidate against existing native archives; all **914 passed / 0 failed / 33 ignored** in the engine test binary, and `LD_DEBUG=libs` confirmed the exact temporary candidate path. That is a functional diagnostic only: the host clean SDK rebuild hit the current image’s incompatible OpenSSL/Thrift toolchain, and the temporary relink used the newer host crypto library. A full pinned build is now running in the existing `zvec-grep-sdk:20.04` image (GCC 10 / OpenSSL 1.1), with the actual 0123 stack and isolated scratch source. No component A/B or global latency claim has yet been made for 0123. Existing 0138 clean E2E remains pending, with no waiting gate.

The other large profiled costs remain classified rather than optimized speculatively: canonical vector preparation/fingerprints are reused for index insertion; FTS finish/merge and forward/scalar/vector batches are required construction; IDMap flush is tied to dirty writes and publication durability; segment no-op flush already returns early; Rust collection handles are cached across batches. The selected-writer seal tradeoff for 0122 remains separately measured (latency direction mixed end-to-end; +12–25 MiB candidate PSS in the two clean pairs). Final convergence and achievable-floor claims remain open until 0123 exact-SDK verification and the residual-cost assessment are recorded.

## 0138 watcher cancellation and continued mission (2026-12-26)

Owner directive supersedes earlier 0134–0138 prose that described a quiet 180-second interval as the next step. The owner explicitly stopped that watcher, prohibited replacement watchers/PSI thresholds, and reclassified CPU/I/O/memory PSI as telemetry only. No 0138 clean E2E ABBA was launched; that qualification remains **PENDING**, but is not an execution gate. No quiet-window watcher is active. Continue the other native write-path investigation rather than waiting.

## 0139–0140 IDMap/RocksDB fresh-preflight candidate

- Added `native/patches/0123-skip-empty-idmap-preflight.patch` after 0122. It skips RocksDB `Get`/`MultiGet` only while a newly created IDMap is known empty; it preserves the pending overlay, existing/reopened DB reads, writes, tombstones, flush, and publication semantics. No on-disk format change.
- Built the complete pinned patch stack into `.tmp/build/round70-native-0123-sdk` (SHA-256 `4404788131a018ed302c8c431366ac77b81e8020a95661006bd1dd28f80c5fc9`; stack stamp `linux-x86_64-02bc12efbd2950976df105ddd198a2cf751ebb4f10002ebdfee43da19fd67cac`). Runtime identity was checked from loader logs/maps.
- Exact candidate verification: focused native `test_fresh_staging_publish_gate` **1/1 passed**; direct serial `zg-engine` suite with round70 loaded **914 passed, 0 failed, 33 ignored**. One earlier Cargo launch loaded stale `cargo-target/debug/libzvec_c_api.so` and is excluded, not counted as candidate evidence.
- Receipt 0140 ran two paired component diagnostics in reversed orders over the same generated 4,307-file source (same manifest, Potion Code 16M v2/Model2Vec CPU). Each arm had 412 preflight calls. Candidate mean was **30.891 ms wall / 30.711 ms thread CPU**, baseline **79.114 / 78.320 ms**: component reductions **61.0% wall / 60.8% CPU**. Candidate values remained ~30–32 ms in both orders. This removes the RocksDB-read portion only; pending-overlay work remains. It is not an end-to-end latency claim.
- Whole-operation times were slower for candidate in both exploratory pairs (5.739 vs 4.844 s; 5.893 vs 5.456 s), with large, variable finalize/seal stages outside the changed branch. This is a counter-signal, not a stable regression verdict. Receipt 0140 explicitly keeps E2E unqualified.
- After daemon restart, each arm added one synthetic file, left 4,307 unchanged, had zero failures, and passed an FTS query canary. Final indexes had 221 files and 79 fragment-store files in every arm; pair-2 byte totals differed by one byte. This is short lifecycle/disk evidence, not a long-run debt qualification. PSS/RSS snapshots vary by order/allocator; no memory-neutrality conclusion is accepted.
- Cross-path audit: `IndexStore::close` repeats native collection flush calls after finalize, but 0130 shows the four repeated native calls at ~93 μs total (no-op scale); retaining close durability is preferable to this negligible saving. The preceding finalize flush (~255 ms across fragment/scalar collections) and forced seals are required work. The read-only no-op preflight is a separate lock-mode check that reuses its plan; fragment handles are lazy there. No writer-cache or flush-elision patch is justified from current evidence.
- 0121 remains a FlatStreamer capacity-growth improvement without stable E2E latency evidence. 0122 remains a targeted writer-seal component improvement, with clean E2E still pending. 0123 is retained as an experimental component candidate; this checkpoint is not promotion or mission completion.

Next: continue investigating material, attributable costs in commit/finalize and collection/segment lifecycle using existing profiles and source ownership/lock boundaries. Do not rerun the same full E2E study or wait for PSI. Do not declare cost-floor convergence yet.

## 0141 pending-IDMap lookup-buffer candidate (2026-12-26)

- Added `native/patches/0124-reuse-idmap-pending-lookup-buffer.patch`. In `IDMap::multi_get`, reuse one `std::string` lookup buffer for the pending-map probe across the batch, rather than construct/destroy one temporary per key. This preserves the lock, duplicate semantics, key bytes, and RocksDB behavior.
- Evidence: 412 preflight calls / 90,340 IDMap rows per matched arm. Source-based estimate: 90,340 per-key string temporaries → about 412 reusable-buffer allocations (~99.54% fewer for fixed-width ID batches); no allocator interposition was used. Two reversed-order pairs show mean preflight **34.224 → 28.450 ms wall** (5.774 ms / 16.9% lower) and **33.960 → 28.324 ms thread CPU** (5.636 ms / 16.6% lower). Both pairs favor 0124, though the baseline varies by order.
- Round71 0124 SDK SHA `49c382f09a81b04300569d7f1d33c9b4e98bccdc47a9ac19325cebdd4e24d7fd`, stack stamp `linux-x86_64-280a57f0faad63f184fef808a5f2030913392090f665b1b7ae77005384a2d780`. Native patch-stack check passes. Focused fresh-staging C API test **1/1 passed**; serial `zg-engine` suite **914 passed, 0 failed, 33 ignored**, with loader trace confirming round71. Post-restart add and FTS query canaries passed on both SDKs.
- Disk file counts and fragment-store counts match. Candidate PSS/VmHWM were higher in both sampled build pairs by several to ~15 MiB; the changed buffer is only a few dozen bytes per batch, so attribution is unknown. Do not claim memory neutrality. Whole MCP times were 0.67–0.99 s lower for candidate, but commit/stream/seal timings differed by hundreds of milliseconds; this does not support E2E attribution. Receipt 0141 is component evidence only.
- Retain 0124 for the repeatable ~5.8 ms component saving and very small code surface. Keep 0138 clean E2E qualification pending; no quiet-window watcher/gate is active. Campaign is **not converged**. Continue with attributable commit/finalize and collection/segment costs; PSI remains telemetry.


## 0142 — reuse queued commit accounting (2026-12-26)

- **Code:** `crates/zg-engine/src/pipelines/indexing/commit_sink/sink.rs` now `mem::take`s the queued file/row/payload-byte counters at flush rather than walking every `PendingFileCommit` again to recompute them. Admission still computes the required totals once; debug assertions retain the invariant checks in test/debug builds. No batch shape, ordering, admission, persistence, or memory-budget policy changed.
- **Verification:** exact round71 native SDK (`49c382f0…`) loaded by the test binary: `914 passed, 0 failed, 33 ignored`. A first cargo-wrapper run loaded stale `target/debug/libzvec_c_api.so` and failed two native writer tests; excluded from verdict and preserved. `cargo fmt --all --check`, `git diff --check`, release build, and `cargo clippy -p zg-engine --all-targets` passed. Clippy emits 249 existing warnings (137 duplicated); none are at the edited flush-accounting lines.
- **AB/BA:** two counterbalanced pairs on the production-default model, exact shared native SDK, and same 4,307-file generated corpus. Each side had 98,945 native rows and 135 bulk flushes; each completed 4,307 initial additions and, after daemon restart, one addition with 4,307 unchanged and zero failures. Initial MCP wall deltas candidate-minus-baseline: **+345.4 ms** (candidate first), then **−195.1 ms** (baseline first); process CPU deltas **+64**, then **−33 ticks**. The native staging-preflight control likewise changed sign (**+3.14 ms**, then **−0.67 ms**). This is order-sensitive/noisy; **no causal end-to-end latency effect demonstrated**.
- **Disposition:** retain as a low-risk source-level work elimination; claim only the removed release-mode traversals, not an E2E win. The final post-rustfmt release rebuild passed; the A/B runs used the preserved pre-rustfmt artifact (the intervening source change was formatting-only inside debug assertions). Receipt: `receipts/0142-queue-accounting-scan-20261226/`.
- **Next lead (0143, not yet patched):** `RocksdbContext::flush_unlocked()` loops over every `cf_handles_` and calls `DB::Flush(flush_opts_, cf)`, then calls `DB::Flush(flush_opts_)` once more. Pinned RocksDB 8.1.1's no-argument overload flushes only the default CF; the loop already includes that handle, and `FlushOptions.wait` defaults true. Writable open/create paths populate all CF handles; `atomic_flush` defaults false and is not overridden. `Segment::flush_impl` calls these contexts under collection write/maintenance exclusion. This appears to be a repeated default-CF flush; quantify with direct native-stage profiling and validate durability/cross-CF behavior before accepting any patch. Clean E2E qualification for 0122 remains pending; do not wait on PSI as an execution gate.


## 0143 RocksDB default-CF flush and close lifecycle checkpoint (2026-12-26)

- Added `native/patches/0125-skip-redundant-default-cf-flush.patch`: pinned RocksDB no-argument `Flush` targets only the default CF, which `RocksdbContext::flush_unlocked()` has already flushed in its per-handle loop. Default is present in that list; wait remains enabled; no flush/WAL semantics change beyond removing the duplicate call.
- Candidate round74 SDK SHA `db7eb58f…`; baseline round73 SHA `43af0958…`; loader trace confirms the full suite mapped round74. Native verify passed for both. Serial `zg-engine`: 914 passed, 0 failed, 33 ignored; existing process-kill/reopen writer regression included. Query canaries passed for measured pair1/2.
- Four counterbalanced production-model pairs (4307 files, 10,892,764 bytes) were run with host load roughly 3.98–6.14 recorded as telemetry, no quiet-window gate. Initial MCP candidate-minus-baseline deltas: +199.9, +46.8, +1131.1, −140.6 ms. Restart/add: −753.6, +112.2, +54.8, −57.8 ms (median −1.5 ms). Incremental storage_close substage: −230.1, −54.9, +13.8, −7.3 ms (3/4 lower, median −31.1 ms). IDMap flush stage was slower 3/4 and inverted-indexer stage slower 4/4; no stable E2E or physical-write reduction. Retain 0125 only as source-level redundant-call elimination, not as a speed claim. Raw files and identities are receipt 0143.
- The 0130 12.6 MB process `write_bytes` versus traced `write`/`writev` payload gap remains unattributed; process I/O and syscall payload are different units, and prior strace omitted mmap dirty-page and delayed writeback activity. Likely mmap/writeback but not proven. C++ `staging_docs` and Rust `native_rows` are also different counters (native docs versus entity+fragment+file+possible-directory queue rows), not physical bytes.
- Remaining cost shape from 0130: 2.150 s collection optimize, 1.630 s segment ensure/seal, 0.749 s collection flush (overlapping families). Large fragment FTS sealing consumes about 1.116 s; the matching 1.262 s rollover drain span overlaps the seal worker and is a wait (~45 μs thread CPU), not independent idle time. Clean repeated flush/optimize spans are near zero/sub-ms.
- Receipt 0144 completed that close-lifecycle follow-up: four native Collection flushes inside Store close total 0.097–0.222 ms; IDMap nested close flushes 6.7–9.1 μs; native destructor teardown is 7.244 ms across six collections, with 13.4 μs in rollover-builder stop and about 19 μs in maintenance/schema lock waits. No close-flush suppression patch is justified. The 77–227 ms Rust `storage_close` boundary is not accounted for by these native spans; Store integrity verification/trust-record work or related I/O remains unprofiled. Keep 0125 as structural duplicate-call elimination only; 0122 clean E2E remains pending.

## 0144 native close-flush lifecycle checkpoint (2026-12-26)

- Diagnostic-only native spans and exact SDK runtime maps are preserved under `receipts/0144-idmap-close-flush-diagnostic-20261226/`. Production-default Potion/Model2Vec CPU workload: initial 4,307 files plus three one-file incremental operations after restarts.
- Rust `storage_close` was 76.989 ms on initial and 149.221/165.596/227.232 ms on incremental runs. Four native Collection flush calls inside close totalled 0.097227/0.101936/0.139099/0.222125 ms. Incremental process write_bytes (~5.53–5.63 MB) exceeded wchar (~0.82 MB); this is not evidence that native close flush caused the residual.
- IDMap nested RocksDB close flush was 9.124 μs (initial) and 6.670 μs (incremental). Six destructor-path `CollectionImpl::close_internal()` calls totalled 7.244 ms; full `RocksdbContext::close()` totalled 4.516 ms across 12 calls. `stop_rollover_builder()` took 13.419 μs and both lock waits about 19.2 μs total.
- Decision: no close-flush suppression or lifecycle patch. The native path is too small to justify a durability/error-semantics change. The rest of the Rust close boundary (including `files.list`, `directories.load`, `fragments.verify_storage`, and trust-record writing) was not individually timed; do not attribute it to native flush. Mission remains open; no 0122 clean E2E qualification was performed here.


## 0145 forced-finalize redundant-work audit (2026-12-26)

Re-aggregated ten existing 4,300-file operation traces from 0135–0137 and reviewed the Rust/native call chain; no new benchmark ran. Forced seal stages are large (fragment seal 1.111–1.530 s; scalar seal 219.5–329.0 ms), while the following build-index stages are 49–153 μs for fragments and 117–338 μs for scalars. No material ROI in combining those calls. The native writer dump calls `flush_locked`, but `SegmentImpl::flush_impl` early-outs after the successful explicit flush when there are no unflushed changes or WAL records, so the later dump does not repeat component/IDMap I/O. Removing preflush would move persistence into dump, not eliminate it, and alters failure boundaries. Decision: no code change; preserve seal/build ordering and durability. Reproduction and source references are in `receipts/0145-forced-finalize-no-op-audit-20261226/`. The 0122 clean E2E gate remains pending; no watcher/PSI gate is active.


## 0146 0122 no-gate ABBA result (2026-12-26)

Completed four counterbalanced 4,300-file lifecycle arms (B→C, C→B) without a PSI or process gate. All used the same pinned Rust release binary (SHA `bce022df…`) and exact runtime-mapped SDKs: round66 baseline (`c5f6d8…`) and round68/0122 (`950f21…`). Model payload, paired source manifests, and live/post-restart query canaries matched/passed. Native `index_optimize_files` was 52.8–107.9 ms faster in all four operation pairs. Total reply latency was mixed (+54.3/−10.2 ms for modify; −57.6/+33.5 ms for delete); candidate PSS was +6.1–23.6 MiB. Index file counts/net inventory growth matched pairwise; no disk/segment growth difference. I/O PSI rose to 1.28% avg10 and memory PSI varied; telemetry was recorded, not gated. Thus 0122 remains retained for direct targeted work elimination, but no stable overall E2E latency claim; clean E2E qualification remains pending. Full details in receipt 0146.


## 0147 cumulative 0122–0125 native-stack ABBA (2026-12-26)

Completed a no-gate four-arm lifecycle comparison using the same pinned Rust binary (`bce022df…`, with 0142 common), round66/0121 baseline SDK (`c5f6d8…`) and round74/0121–0125 candidate SDK (`db7eb5…`). Exact per-arm runtime maps, model payload, paired source manifests, and live/post-restart canaries pass. First launch failed before workload due a stale copied runner path; all failure artifacts are preserved, the path was fixed, and all four retry arms exited 0.

Pair16 (low I/O PSI, but still a single pair) summed four operation reply times 4.7034 s baseline vs 4.6019 s candidate (−101.5 ms/−2.16%). Modify+delete `index_optimize_files` was 434.1→253.8 ms (−180.3 ms). Add and modify reply time were slower, so the point estimate is not a stable E2E claim. Pair17 candidate coincided with I/O PSI rising 0.54→3.04% and an unrelated `kaggle kernels status` process at 91% CPU; candidate times were +0.50–1.40 s per operation and PSS up to +70 MiB. I/O PSI later reached 4.62% in the baseline arm. Preserve as telemetry; do not attribute pair17 deltas to the candidate. File counts match (0→179→229→272→295); initial inventory differs only 1–2 bytes and later inventory sizes match.

0123/0124 component floor remains ~79.114 ms baseline → 30.891 ms (0123) → 28.450 ms (0124); residual pending-overlay work is necessary. 0122 removes the 127–360 ms unselected seal span to ~1.2–1.5 μs and showed 53–108 ms lower target optimize stage in 0146. 0125 structurally removes a duplicate default-CF flush without a robust end-to-end or physical-write claim; 0142 removes duplicate queue traversals without an E2E claim; 0121 is capacity/memory, not latency. Native profile's large rollover/seal waits include required FTS/scalar construction. The remaining 77–227 ms Rust `storage_close` is post-write verification (`files.list`, directory load, `verify_storage`) plus a trust fingerprint/record written after native drops; no redundant step is demonstrated. The 12.6 MB `write_bytes` vs `wchar` gap is unattributed; mmap/page-cache attribution is plausible but unproven.

**Convergence decision:** keep the evidence-backed, narrow changes and report their costs separately. No further safe high-ROI redundant native write operation was established. The total write path does not have a stable measured E2E floor: one low-I/O cumulative pair suggests ~2.2% saved, the reversed pair is contaminated, and shared measurement noise prevented promotion. Clean E2E qualification remains explicitly pending, with no watcher/PSI gate. Further changes to integrity/trust verification or required FTS/IDMap flush semantics would weaken guarantees without causal evidence; do not patch those paths on this evidence. Receipt 0147 contains exact raw data and analysis.


## 0148 final mission convergence decision (2026-12-26)

The native write-side has converged reasonably at the **component** level. Fresh-empty IDMap preflight is 79.114 ms baseline → 30.891 ms (0123) → 28.450 ms (0124); code and stage evidence put ~28.45 ms at necessary pending-overlay duplicate work, so the component clears an 80%-of-estimated-avoidable-work target (cross-receipt estimate). The 0122 unselected-writer seal span fell from 127–360 ms to 1.2–1.5 μs; 0146 target-stage deltas were −52.8 to −107.9 ms, and pair16 of 0147 showed modify+delete optimize-files total 434.1→253.8 ms. 0121 is capacity, not latency. 0125 and 0142 remove identified duplicate operations/scans without a robust E2E latency claim.

No global 80%-of-avoidable-work or full-path latency claim is supported. 0147 pair16's four-operation point was −101.5 ms/−2.16%; pair17 was contaminated by I/O PSI to 3.04% and an unrelated high-CPU Kaggle status process. 0122 measured PSS +6–24 MiB in 0146; disk inventory/file counts did not grow beyond expected. Exact-SDK serial suite is 914 passed/0 failed/33 ignored; 0147 all runtime SDK maps, model/source parity and live/post-restart canaries pass.

Residuals: 77–227 ms Rust `storage_close` is file/directory/native verification and post-drop trust fingerprint/record work; no redundant step established. Native flush/close spans are ≤0.222 ms total across four collections. Large FTS/seal/rollover and durability writes remain required. Process `write_bytes` vs traced `wchar` gap (~12.6 MB) remains unattributed; no syscall omission or redundant write proven. No further safe high-ROI redundant native write operation is supported by current evidence.

**Closeout:** component-level convergence reached with explicit caveats. Clean global E2E qualification remains pending and no stable production-latency distribution is claimed, but PSI is telemetry only, the stopped watcher is not replaced, and no further work is being blocked on a quiet window. No more code change is justified without new causal evidence. Receipt 0148 contains the structured floor calculations and this disposition. The currently modified/untracked `.github/workflows/native.yml`, `docs/specifications/native.md`, `native/README.md`, `native/build.sh`, `native/ci-sdk.sh`, `native/cache-lock.py`, and `native/test-cache.py` are unrelated concurrent work and were not staged or changed by this closeout.
