# Engine bottleneck register — 2026-12-07

# Status update 2026-12-11 (profile/bottleneck shifts since registration)

- **FTS tokenizer changed `jieba` -> `code`** (patches 0014+0015): the
  `code` tokenizer reuses StandardTokenizer's UAX#29 machinery with code
  break rules (dotted paths split, numeric decimals kept). Measured on
  the 677-file subset: commit stage 12.50s (jieba) -> ~5.6s (code);
  i18n battery 15/15. Details: investigation §14.
- **Extraction walk now threads frame context** (exported-object name,
  in-export flag, wrapper-doc cache): subset ast_walk -54%
  parse-normalized (suffix bucket ~0, js_facts -93%). Ricons e2e
  (release harness): pass 360.4s, prepare 135.4s (supersedes PRE-01's
  328.3s decomposition for current code), ast_walk 38.0s, commit
  148.4s, seal 61.7s, entities unchanged 1,166,508. Details:
  investigation §15.
- Parser pooling landed (+~6% parse); parser itself measured healthy
  (0.4us setup, 3.3-6.5 MB/s GLR). Flat/iterative/arena traversal
  variants measured neutral-to-slower and reverted.

## Purpose and authority

This is the canonical **audit snapshot** for the bottleneck IDs supplied in the
2026-12-07 review request. It does not authorize implementation or new
experiments. Status is grounded in source, local Git refs/worktrees, benchmark
reports and retained receipts inspected on 2026-12-07. When older handoffs
conflict, use this register for the snapshot and follow the cited primary
reports/receipts for detail.

**Code boundary:** local `main` HEAD `3fd2ae8c42e5e7053456e4214efd1a02afe714a3`,
not pushed; `origin/main` is `c6dd8137` (local main is ahead 9 commits). The
second worktree `/home/masis/src/zvec-grep-batched-readback-20261206` is on
`experiment/batched-readback-20261206`, based on the same `3fd2ae8c`, with
uncommitted Model2Vec, batching/readback and storage/pipeline changes. None of
those worktree-only changes is part of local main, a release, or production.
The main worktree also has pre-existing uncommitted documentation changes and
an untracked current-main profile report; these were preserved.

Allowed status vocabulary: **DONE**, **IMPLEMENTED, NOT QUALIFIED**,
**EXPERIMENTAL**, **PARTIAL**, **PENDING**, **DEFERRED**, **REJECTED**,
**UNKNOWN**, **NOT APPLICABLE**. `DONE` does not imply released or deployed.

## Executive reconciliation

1. The supplied `1,525.08 s → 1,119.91 s` Ricons comparison was the initial
   exploratory measurement, not current main. The machine-readable record gives
   profile wall `1,524.875 → 1,119.723 s`, CPU `3,023.44 → 3,032.91 s` (+0.31%),
   and RSS `3,123,384 → 3,234,964 KiB` (+3.57%). The human report's external
   wall values are `25:25.08 → 18:39.91`; these use a different timer.
2. The later owner-authorized attempt-002 completed four paired full-Ricons arms;
   its measurements and receipt hashes are recorded below. The owner accepts
   those results as valid performance qualification evidence. This does not make
   the candidate part of main or establish release/production status. **Do not
   report the candidate's 1,207 s as current-main remaining embedding time.**
   The separate local-main run at concurrency 2 measured
   `index_embedding=2,021.70 s` and wall `1,371.789 s` (one exploratory run).
3. The Model2Vec intra-batch Rayon implementation and batched-readback changes
   are present only as uncommitted changes in the experiment worktree. Unit
   tests/oracle/fmt results in its report apply to that reported source state;
   they do not establish merge, release, or production status.
4. Main HEAD had readback timing count tied to `hit_files` (zero on cold
   builds); a follow-up working-tree patch now counts actual
   `load_reusable_vectors` calls and adds a regression test. This fix is
   uncommitted and still needs focused verification; HEAD remains unchanged.
5. The readback change is an exploratory correctness-tested candidate, not a
   proven end-to-end speedup. It retains stored-vector readback because stored
   representations can differ from input vectors. Never remove that contract
   based on the timing table alone.

## Performance evidence ledger

| Evidence | Scope and status | Do not infer |
|---|---|---|
| `rust/docs/index-engine-current-main-ricons-profile-20261206.md`; `/home/masis/.cache/zvec-grep/engine-profile-ricons-20261206/comparison-summary.json` | local main `3fd2ae8c`; one cold run each at concurrency 1 and 2; same frozen 29,393-file input; exploratory | Not an intra-batch test, repeated A/B, exact vector parity test, release qualification, or production SLA. Concurrency 2 is already the model default. |
| `rust/docs/model2vec-intra-batch-parallel-profile-20261207.md`; `/home/masis/.cache/zvec-grep/batched-readback-20261206/model2vec-parallel-full-scale-comparison-v1.json` | experiment worktree; one serial-vs-intra-batch comparison at concurrency 2; exact cardinalities and source-tree comparison; exploratory | Not mainline speedup/qualification; stage timers overlap; observed wall/CPU/RSS are from distinct runs. |
| `rust/docs/batched-readback-experiment-20261206.md`; `/home/masis/.cache/zvec-grep/batched-readback-20261206/full-scale-comparison-v1.json` | experiment worktree; full-scale batched readback plus telemetry; correctness counters complete; exploratory | 25:25 vs 22:51.9 is host-confounded and does not show batching speedup. Old readback count 0 means missing telemetry, not zero calls. |
| `rust/docs/premerge-recovery-20261204/SEGMENT-CAP-SWEEP-20261206.md` and its external receipts | ws2, single sequential sweep by cap; candidate cap fix merged locally | Not Ricons scale, not randomized/repeated, not query-quality validation, not production-optimal cap. |
| `rust/docs/premerge-recovery-20261204/GC-TEST-COVERAGE.md`, `GC-LEASE-CONTENTION-20261206.md` | local source/tests/receipts | Tests and local receipts are not CI-green or release qualification; latest full default-parallel library run had 3 native collection-lock failures. |

Aggregate `index_prepare`, `index_embedding`, and `index_commit` counters may
overlap and are not additive wall-time partitions. Manifest readback and
publication are nested inside commit. Historical B13's `339.690 s` residual
queue estimate came from a different instrumented binary (including an
unmerged tokenizer fast path); it is not a current-main measurement and has
not been reproduced for the concurrency-1 case on the latest profile.

## Register

### Embedding pipeline

| ID | Status | Evidence / boundary / remaining |
|---|---|---|
| EMB-01 | EXPERIMENTAL | Intra-batch Rayon remains in the dirty experiment worktree, not main. Owner-authorized four-arm run completed with 16,848 files, 641,709 entities, and 0 errors in every arm; source manifest remained unchanged (29,393 files). Parallel embedding time was lower in both pairs: 1,299.428 vs 2,402.695 s (-45.9%) and 1,525.764 vs 2,634.223 s (-42.1%); wall was lower by 29.3% and 17.5%. Owner accepts these measured results as valid; host conditions remain recorded context for interpreting generalization. Receipts: `/home/masis/.cache/zvec-grep/model2vec-p0-qualification-20261207/runs/attempt-002/`. |
| EMB-02 | EXPERIMENTAL | Same within-batch input parallelism. Both full-Ricons pairs favor parallel timing; owner accepts the paired full-Ricons result as valid. No merge/default change is implied. |
| EMB-03 | DONE | Catalog default is `default_concurrency=2` (`models/catalog/entries.rs`). Main Ricons con1-vs-con2 was one exploratory comparison; no approved default increase. |
| EMB-04 | IMPLEMENTED, NOT QUALIFIED | Content-addressed dedup/reuse exists in main history (`0b1c6674` and follow-on); no current evidence that its contribution is independently qualified on the supplied Ricons run. |
| EMB-05 | IMPLEMENTED, NOT QUALIFIED | Embedding reuse sidecar and stored-vector validation exist in main; see `bind_manifest_to_stored_vectors` and E2/readback reports. Full general performance benefit is not qualified. |
| EMB-06 | PARTIAL | Direct full-Ricons cold run: `index_embedding=1,188.604 s` (641,709 entities). Instrumented 2,786 Model2Vec calls / 547,508 texts measured per-text worker sums: tokenizer 1,487.802 s, table-pool 379.173 s (79.69%/20.31% of measured work); Model2Vec function wall summed 375.176 s. The outer embedding-future sum exceeds function wall by 813.428 s; that includes `embed_with_retry`, scheduler waits, dedup/split and orchestration, so it is not all async-continuation time. Scaled allocation of outer time by worker-share (947.205/241.399 s) is explicitly an estimate, not direct stage wall. This full run closely matches prior 1,207.305 s; timer definitions still differ. Receipt `full-cold-ricons-model-stages/analysis.json`.
| EMB-07 | PARTIAL | Full Ricons async-instrumented run: 2,786 calls, 547,508 texts, 0 retries/failures; `index_embedding` accumulated 1,381.401 s over 1,155.225 s pipeline wall. Per-call worker queue sum 110.856 s (median 0.176 ms, p95 188.407 ms), worker sum 422.275 s, finish-to-resume sum 457.205 s (median 0.244 ms, p95 581.342 ms, max 9.614 s), caller total sum 990.338 s; scheduler-permit wait sum 3,156.971 s (median 0.015 ms, p95 5.599 s, max 13.049 s). These per-call sums overlap heavily and are accumulated task-time, not wall-critical-path shares. The 500-file probe additionally timed the main `FuturesUnordered.next().await`: 6.328 s across 44 saturated-slot waits plus 0.529 s across 2 final-drain waits, within 24.791 s pipeline wall. Full run did not contain this main-loop timer, so its exact full-scale blocked-wall share remains unmeasured. |
| EMB-08 | PARTIAL (investigated; no change) | Source confirms that when embedding futures saturate the configured concurrency, the indexing loop awaits `running.next()` before preparing more work. A direct 500-file timer measured 6.328 s of saturated-slot waits plus 0.529 s of final drain (6.856 s combined; 27.7% of this sample's pipeline wall). Full-Ricons per-call timing found long scheduler/resume tails, but those overlap; the full run lacks the main-loop wait timer, so do not transfer the sample percentage to Ricons. No optimization is selected. |
| EMB-09 | DONE (investigated; no change) | No larger batch-size optimization selected; full profile did not test larger sizes. The over-limit single-file path remains distinct from normal batch size. |
| EMB-10 | DEFERRED | SIMD pooling remains unimplemented; prior probe puts pooling near 17%, insufficient to justify work without new evidence. |
| EMB-11 | UNKNOWN | No memory-bandwidth saturation measurement located. |
| EMB-12 | PARTIAL | Candidate measured CPU seconds +0.31%, average cores 1.983→2.709, RSS +3.57%; host pressure differed and only one comparison exists. Resource efficiency is not formally qualified. |

### Commit / storage write pipeline

| ID | Status | Evidence / boundary / remaining |
|---|---|---|
| CMT-01 | PARTIAL | Direct full-Ricons cold commit `409.286 s`: native replace 284.284 s, manifest readback 109.117 s, publish 13.359 s, residual 2.526 s. Readback's storage 82.540 s and native-fetch 69.905 s overlap and must not be added. Earlier full profile had commit 497.936 s, readback 119.753 s, publication 68.997 s; the new run shows those aggregates vary substantially by run/definition. Cold-100 and cold-500 samples remain useful cross-checks. Receipt `full-cold-ricons-model-stages/analysis.json`.
| CMT-02 | EXPERIMENTAL | Batched exact-owner stored-vector readback implemented/tested in experiment worktree. Full run counted 732,907 requested/returned/owner-matched/fingerprinted rows; timing was host-confounded and did not show benefit. Candidate patch remains uncommitted. |
| CMT-03 | PARTIAL | Full-run publication 68.69 s main / 60.94 s candidate. Cold-100 publication 201.884 ms/readback 189.533 ms; full-index one-file tmpfs samples 0.138–0.565 ms publication and 0.911–1.632 ms readback. Serialization/write/sync/rename substeps remain unseparated; tmpfs timings do not qualify storage latency. |
| CMT-04 | PARTIAL | Source confirms whole-file replacement. Sample one-file: 15 old entities + 15 fragments deleted, then 16+16 written; another: 19+19 written with 15–18 vectors reused. Full-index tmpfs-copy update of `District.cs`: 14 old entity + 14 old fragment rows deleted; 15+15 rows written. Cold-100 wrote 1,766 entities/1,941 fragments over 73 files. Full-index strace for a 53-byte source append recorded 15,789,455 `write`/`writev` return bytes (~297,914:1) and 381 fsync/fdatasync calls; trace excludes pwrite-family calls, and tmpfs prevents interpreting this as physical-media writes. Earlier sample on a 38-byte append: 3,204,990 bytes/325 syncs; a separate Btrfs sample replacement deleted 16 old entities+16 fragments. Btrfs-backed 50-file update recorded 41,536 process filesystem-output blocks (~21.27 MB), but global NVMe counters rose 154.59 MB immediately/171.30 MB after `sync -f`; concurrent system activity prevents attribution. No physical write-amplification factor established. The new Btrfs-backed sample update (33-byte append) wrote 11 entities/17 fragments; `/proc/PID/io` recorded 25,108,480 process `write_bytes` vs 3,221,915 `wchar`, not hardware/media bytes. Receipt `sample-50/receipts/process-io-one-file/analysis.json`; prior process/device counters remain noisy.
| CMT-05 | IMPLEMENTED, NOT QUALIFIED | `replace_file` diffs existing canonical entity IDs and per-model fragment IDs, writes only changed entities/projections, and deletes stale IDs in native key batches. A fragment projection is skipped only when exact-key M2 reuse was verified against the stored vector and its non-vector fields match; missing reuse evidence or path changes force writes. The delta has focused regression coverage, but incremental write reduction and physical write amplification have not been measured on a matched workload. |
| CMT-06 | PENDING | Reconciliation is not independently attributed beyond aggregate readback/fetch/publish timers. |
| CMT-07 | IMPLEMENTED, NOT QUALIFIED | Main HEAD used `hit_files` as count despite readback duration on cold builds. Working-tree patch counts actual `load_reusable_vectors` calls; focused regression passes (1/1). Still uncommitted; no full-suite/CI/release qualification. Receipt: `/home/masis/.cache/zvec-grep/cmt07-telemetry-fix-20261207/receipts/`. |
| CMT-08 | UNKNOWN | No Rust/native boundary allocation/copy profile found. |
| CMT-09 | IMPLEMENTED, NOT QUALIFIED | Source tracks dirty collection bits and generation/debt; GC coverage exercises paths. No independent workload/resource qualification found. |

### Prepare / extraction

| ID | Status | Evidence / boundary / remaining |
|---|---|---|
| PRE-01 | PARTIAL | Direct full-Ricons cold prepare `328.284 s`: parse/extract 221.981 s, fingerprints 43.999 s, bind 15.475 s, source reads 5.548 s, snapshot hashes 4.857 s, fragment construction 7.265 s, decode 0.092 s, reconciliation 0.022 s; measured subtotal 299.239 s, residual 29.045 s. This directly decomposes the earlier 320–324 s aggregate, with normal run variation. A 500-file probe adds content setup 0.754 s and owner lookup 0.018 s; with all instrumented substages its residual is 6.5 ms, but that does not directly allocate the full run's 29.045-s residual. A targeted third full run adds content setup 29.278 s and owner lookup 1.056 s; prepare was 343.236 s with measured subtotal 342.879 s and residual 0.357 s (diagnostic timing, not performance comparison). Receipt `full-cold-ricons-model-stages/analysis.json` and `stratified-500/receipts/cold-500-slot-prepare/analysis.json`.
| PRE-02 | PARTIAL | Cold-100 sample: summed source reads 51.863 ms and decode 0.728 ms across 73 supported files; 50-file earlier sample was 18.97/0.083 ms. Full-run read-source portion is not directly measured. |
| PRE-03 | PARTIAL | Cold-100 sample parse/extract 213.937 ms across 73 supported files; parser and AST construction remain combined. |
| PRE-04 | PARTIAL | Candidate instrumentation measures combined parse/extract at 213.937 ms/73 supported files; parser vs extraction remains inseparable. |
| PRE-05 | PARTIAL | 50-file cold sample fragment assembly 3.15 ms/561 fragments; entity binding separately 10.39 ms/468 entities. |
| PRE-06 | PARTIAL | 50-file cold sample fingerprinting 29.36 ms/561 fragments; snapshot/content hashing 2.70 ms/50 files. Small C#-heavy sample only. |
| PRE-07 | PARTIAL | Earlier G1/G3 copy/ownership candidates are not merged; current-main benefit is not established. |
| PRE-08 | PARTIAL | Source shows `prepare_candidate(...).await` inline before polling `running.next()`. The full-Ricons async probe logged 2,786 calls: finish-to-resume sums 457.205 s (median 0.244 ms, p95 581 ms, max 9.614 s), scheduler waits sum 3,156.971 s (median 0.015 ms, p95 5.599 s, max 13.049 s); these overlap and are not wall-critical-path time. A 500-file direct main-loop timer measured 6.328 s saturated-slot waits and 0.529 s final drain. A targeted full run directly measured 237.075 s coordinator slot waits across 1,802 saturated batches plus 0.182 s final drain, 22.7% of its 1,043.978-s wall. These waits are sequential coordinator time included in wall, overlapping worker embedding; run is diagnostic, not a performance comparison. |

### Workspace scanning and incremental indexing

| ID | Status | Evidence / boundary / remaining |
|---|---|---|
| INC-01 | PARTIAL | Full-workspace 200-file receipts: 16,848 eligible files scanned in 4.637 s (reuse-enabled) / 10.590 s (reuse-disabled), 200 modified. A verified full tmpfs copy enabled two one-file full-index updates: both scanned all 16,848; `index_scan` was 3.410 s untraced and 4.710 s under strace. Raw visible inventory on source is 29,393 paths; scan timer includes walk/classification; skip samples cap at 20. Original index sentinels remain unchanged. Full-Ricons clone on Btrfs still fails metadata ENOSPC. Receipts under `full-ricons-tmpfs/receipts/full-index-*` and archived 200-file profiles. |
| INC-02 | PARTIAL | Source trace confirms changed files are re-extracted and replaced as whole file. New one-file commit probe: 18 existing fragment vectors reused, then 19 entity rows and 19 fragment rows written for the replacement; no fragment-level delta implementation found. Receipt: `/home/masis/.cache/zvec-grep/p1-20261207/sample-50/receipts/commit-substage-one-file/`. |
| INC-03 | PARTIAL | Env-gated delete-count instrumentation measured a one-file replacement directly: `delete_by_filter` matched 15 fragment rows and 15 entity rows, then the replacement wrote 16 fragment + 16 entity rows; 15 vectors were reused and one recomputed. This is exact for one C# sample file, not a Ricons-wide distribution. Native counters for the 200-file full-workspace update remain unavailable. Receipt: `/home/masis/.cache/zvec-grep/p1-20261207/sample-50/receipts/delete-count-one-file/`. |
| INC-04 | IMPLEMENTED, NOT QUALIFIED | No-op fast path and trust-record verification exist on main; `noop_fast_path` 11/11 locally under default parallelism. This does not mean full source scanning is eliminated. |
| INC-05 | PARTIAL | Daemon lifecycle has idle maintenance and watcher/index code, but end-to-end watcher-to-visible-index latency not measured in the evidence reviewed. |
| INC-06 | PARTIAL | Source: indexing holds exclusive lock; context search polls for a shared lock. Full-index tmpfs copy: 2.181 s lock wait/3.119 s query wall (70.0%). On Btrfs sample-50, five staggered queries during a five-file update recorded lock waits 1.235–1.698 s (median 1.474 s), post-lock FTS 0.551–0.562 s, and wall 2.012–2.508 s; 0 failed. Confirms the application lock causes most observed delay. This is a small index, one cohort, not full-Ricons latency-tail qualification. Receipts `sample-50/receipts/lock-tail-cohort/analysis.json` and `full-ricons-tmpfs/receipts/full-index-onefile-search/`. |
| INC-07 | PARTIAL | Historical FTS max ~14.2 s under indexing; synchronized 50-file sample added one 2.173 s FTS result vs 0.45 s idle. No p95/p99 or post-merge full-Ricons tail qualification. |
| INC-08 | PARTIAL | Earlier memory/cache work exists; no current read-cache residency measurement tied to this Ricons profile. |
| INC-09 | PARTIAL | Latest one-file sample wall 1.714 s; outer scan 27 ms + prepare 391 ms + embedding 1 ms + commit 64 ms + optimize 155 ms account for ~0.638 s, leaving ~1.08 s outside reported outer timers. This residual can include engine/storage open/close and API setup; timings do not identify it. Receipt: `/home/masis/.cache/zvec-grep/p1-20261207/sample-50/receipts/commit-substage-one-file/`. Full-Ricons incremental wall remains unexplained at this granularity. |

### Native GC / compaction / maintenance

| ID | Status | Evidence / boundary / remaining |
|---|---|---|
| GC-01 | IMPLEMENTED, NOT QUALIFIED | Plan-based segment-local maintenance/actions are in local main; local tests and historical cycles exist. No full maintenance lifecycle production qualification. |
| GC-02 | IMPLEMENTED, NOT QUALIFIED | Flush and bounded maintenance actions are separated in current implementation; verify end-to-end daemon path separately. |
| GC-03 | IMPLEMENTED, NOT QUALIFIED; SOURCE VERIFIED | Current `HEAD=3fd2ae8c` is descended from plan-based maintenance commits (`6712fbed`/`c9fb02ae`), not historical `bounded:4` commit `55330e02`. `git grep HEAD` finds `bounded:4` only in archival receipts/docs, not runtime source. No write-pass counter is in `finalize_writes_detailed`/`run_maintenance`; the four-pass policy is not active. |
| GC-04 | IMPLEMENTED, NOT QUALIFIED; SOURCE VERIFIED | `finalize_writes_detailed` invokes `run_maintenance`; normal writes flush dirty collections then select at most one native-plan action. `needs_optimize` is durable pending debt, not a full-optimize trigger. Forced seal/build-indexes is the fresh/rebuild path. Legacy scalar optimize helpers are private dead code with no non-test callers. Release behavior remains unqualified. |
| GC-05 | IMPLEMENTED, NOT QUALIFIED | Per-segment plan/garbage selection exists in current GC implementation and tests. |
| GC-06 | IMPLEMENTED, NOT QUALIFIED | Segment evacuation/compaction exists and was benchmarked in historical candidate runs; not a matched Ricons qualification. |
| GC-07 | IMPLEMENTED, NOT QUALIFIED | All-dead/drop-only behavior is covered by GC action selection/execution tests; production-scale qualification remains open. |
| GC-08 | IMPLEMENTED, NOT QUALIFIED | Seal/build-index paths and fresh-build completeness tests exist; full default-parallel engine reliability remains open. |
| GC-09 | IMPLEMENTED, NOT QUALIFIED | Bounded consolidation exists with native/action tests; no system-level qualification. |
| GC-10 | PARTIAL | Idle maintenance sweep exists; marker-age/runtime tests exist, but end-to-end daemon→settlement integration is not covered by a dedicated integration test in cited spec. |
| GC-11 | DONE (local implementation) | Global process mutex + cross-process `flock`, action-only lease semantics, durable deferral; contention/retry tests and `22c8b035`. Not a release/production claim. |
| GC-12 | IMPLEMENTED, NOT QUALIFIED | Product gates maintenance against readers/iterators; direct native reader/optimize conflict remains unsupported and several direct-handle tests are explicitly ignored. |
| GC-13 | IMPLEMENTED, NOT QUALIFIED | Sticky GC-layout compatibility guard is in current main; rebuild/fail-closed coverage exists, release validation remains open. |
| GC-14 | IMPLEMENTED, NOT QUALIFIED | Dirty-bit gating exists in store write/maintenance code; tests cover action/dirty-state cases. |
| GC-15 | DONE (local implementation) | Native/planner cap mismatch corrected using persisted `MaintenanceConfig`; tests cover schema/config. |
| GC-16 | IMPLEMENTED, NOT QUALIFIED | Configurable/persisted segment cap merged to local main; ws2 sweep favors 65,536 in one run. Not pushed/release-qualified or a universal optimum. |
| GC-17 | DEFERRED | Adaptive segment sizing not implemented. |
| GC-18 | DEFERRED | Native multi-output/split not implemented. |
| GC-19 | PENDING | Oversized legacy segments are not split/migrated; explicit rebuild is required for a new cap. |
| GC-20 | PENDING | Cumulative physical write amplification not qualified. |
| GC-21 | PENDING | Space amplification/anti-thrashing not qualified. |
| GC-22 | PENDING | GC CPU/RAM/I/O efficiency not qualified across representative runs. |
| GC-23 | PENDING | Concurrent FTS/vector/hybrid availability during maintenance not qualified at scale; gate behavior tests are narrower. |
| GC-24 | PARTIAL | Crash/reopen/debt tests exist and pass in cited local results; not a final qualification across supported native/runtime targets. |
| GC-25 | PARTIAL | Direct full-Ricons cold optimize `35.734 s`; forced fragment seal `34.140 s` (95.54%), fragment flush 0.731 s, scalar flush/seal 0.176/0.684 s. Targeted instrumented full run measured optimize `33.176 s`, forced fragment seal `31.364 s` (94.54%). Prior full runs attribute 98.6–99.4% to seal; another historical run had 100.3 s optimize with 98.2 s seal. Full indexes have 11 fragment segments and identical per-segment vector-index artifact sizes, so gross volume alone does not explain 37→100. Recorded IO PSI/CPU snapshots are unmatched and not explanatory; current cold run confirms seal dominance, not the historical variance cause. Source path `fragments.seal_all()` → native `zg_zvec_fp16::seal`; stage-aligned device/CPU cause remains unknown. Receipts `full-cold-ricons-model-stages/analysis.json` and `full-cold-ricons-slot-prepare/analysis.json`.
| GC-26 | PARTIAL; SOURCE VERIFIED | Native collection constructors receive the persisted workspace cap; mismatch with a configured cap fails closed. The test override is a process-global `#[cfg(test)] AtomicU64`; setter tests use `M3_TEST_LOCK` and most use an RAII reset, but the mutex does not serialize every store test and two tests manually reset. Treat parallel test isolation as unresolved; no per-store override exists. |

### Search performance and availability

| ID | Status | Evidence / boundary / remaining |
|---|---|---|
| QRY-01 | PARTIAL | Historical max ~14.2 s plus one synchronized small-sample FTS measurement (2.173 s vs 0.45 s idle); no latency distribution or full-Ricons tail qualification. |
| QRY-02 | PARTIAL | Five staggered Btrfs sample-50 queries measured lock wait 1.235–1.698 s and post-lock search 0.551–0.562 s; full-index tmpfs probe measured 2.181/3.119 s lock/wall. Lock delay dominates these observations, but five correlated queries do not estimate a statistical tail; full-Ricons normal-storage latency remains unmeasured. Source `indexed_search/service.rs:75-94`, `indexing/service.rs:98`; receipt `sample-50/receipts/lock-tail-cohort/analysis.json`. |
| QRY-03 | PENDING | Vector/hybrid latency during maintenance lacks current qualification. |
| QRY-04 | PENDING | Segment fan-out/query latency relation is not qualified at scale. |
| QRY-05 | PARTIAL | Some reader/maintenance gating and concurrent-reader tests pass; full concurrency availability qualification is absent. |
| QRY-06 | PARTIAL | FTS/vector parity tests across GC actions exist; no broad quality/relevance parity study. |
| QRY-07 | UNKNOWN | Retired/pinned segment resource growth not verified against final qualification evidence in this audit. |

### Release and integration

| ID | Status | Evidence / boundary / remaining |
|---|---|---|
| REL-01 | EXPERIMENTAL | Intra-batch Model2Vec patch remains uncommitted in the experiment worktree. The four-arm attempt completed; host-pressure variation limits performance interpretation. See attempt-002 receipts and owner amendment. |
| REL-02 | EXPERIMENTAL | Batched-readback patch and report exist in experiment worktree; uncommitted and not speed-qualified. |
| REL-03 | IMPLEMENTED, NOT QUALIFIED | Segment-cap config is on local main; not pushed/release-qualified. |
| REL-04 | PARTIAL | GC/maintenance implementation is in local main and runtime source routing is verified; native-target/release integration and full qualification remain open. |
| REL-05 | LOCAL SDK INCOMPATIBLE; PACKAGE TARGET DISTINGUISHED | Available `libzvec_c_api.so` requires GLIBC 2.44 and fails `native/verify.sh`'s SDK ABI ceiling of 2.31. `native/ci-sdk.sh` builds Linux SDKs in Ubuntu 20.04; the locally available Ubuntu 20.04 image is a possible build path, not a qualification result. Separately, RC3 release notes/qualification declare the packaged CLI's minimum glibc as 2.39. No target SDK was rebuilt or release-qualified in this pass. |
| REL-06 | PARTIAL | Serial library/integration evidence passes; latest full default-parallel library run had three collection-lock failures. No CI-green claim. |
| REL-07 | PENDING | Performance/resource qualification remains open; current comparisons are exploratory. |
| REL-08 | UNKNOWN | No production installed-binary/runtime/index inventory was found in this audit. |
| REL-09 | PENDING | Experiment worktree remains dirty with Model2Vec, batching/readback, storage, pipeline and documentation changes; no reconciliation/commit/release. |

### Other optimization dispositions from the supplied list

| Direction | Status | Evidence / note |
|---|---|---|
| Raise embedding concurrency to 4/8 | DEFERRED | No high-concurrency arm in the relevant latest comparisons; keep default 2. |
| Increase max batch size | DEFERRED | No new evidence showing benefit; not the same intervention as intra-batch parallelism. |
| SIMD pooling | DEFERRED | Prior probe estimated pooling as a minority of cost; no implementation/qualification. |
| Modify ModelComputeRuntime | REJECTED for now | Direct handoff probe is fast; no runtime change justified. |
| Remove stored-vector readback | REJECTED for now | Correctness contract requires validating stored representation; no parity proof for input-vector fingerprint. |
| Native-side fingerprint / write receipt | PENDING | Discussed alternatives, not implemented/verified in current main. |
| Streaming hash G5 | REJECTED | Historical benchmark found no useful benefit; do not reopen absent new evidence. |
| Multi-sequence / multi-context E7 | REJECTED | Historical experiments did not show sufficient benefit. |
| In-flight embedding coalescing | DEFERRED | Not implemented. |
| Selective/leaf-only embedding | DEFERRED | Not implemented. |
| Nullable-vector schema | DEFERRED | Not implemented. |
| Model distillation | DEFERRED | Not implemented. |
| ArcSwap/epoch redesign | DEFERRED | No evidence this is currently necessary. |
| Idle-triggered full optimize | REJECTED | Not the current plan-based bounded-action policy. |
| Pass-count-triggered full optimize | REJECTED | Legacy E1 policy is not current main policy. |
| Native split/multi-output | DEFERRED | No current native support/implementation. |
| Adaptive segment sizing | DEFERRED | Not implemented; current cap is a fixed persisted policy. |

## Audit reconciliation notes — 2026-12-07

This section records observed state and evidence only; it does not impose a
priority sequence, qualification threshold, or merge/release gate.

- Local `main` is `3fd2ae8c` (9 commits ahead of `origin/main`). Model2Vec and
  batched-readback changes remain uncommitted in the experiment worktree; CMT-07
  telemetry fix is uncommitted on local main. No candidate was merged during
  this audit.
- The four Model2Vec arms completed with 16,848 files, 641,709 entities, zero
  failures, and unchanged source tree. Parallel embedding was faster in both
  pairs (-45.9%, -42.1%); wall was faster (-29.3%, -17.5%). The owner accepts attempt-002 as valid evidence for the measured result; host
  pressure remains context for generalization, so this does not by itself make
  the performance result formally qualified. Receipts:
  `/home/masis/.cache/zvec-grep/model2vec-p0-qualification-20261207/runs/attempt-002/`;
  owner amendment: `.../receipts/owner-amendment-001-20261207.md`. All 53
  entries in `receipts/attempt-002-all-runs-SHA256SUMS` verify. The result is
  still experimental, not a release or merge decision.
- Focused verification on 2026-12-07: `cargo test -p zg-engine
  storage::store::tests::gc_ -- --test-threads=1` passed **10/10**. The daemon
  `idle_sweep_settles_only_markers_older_than_the_quiet_period` test passed
  **1/1** with the current native library. That daemon test uses a recording
  executor; it does not close the real daemon→engine integration gap.
- Follow-up candidate review: experiment worktree `experiment/batched-readback-20261206`
  at `3fd2ae8c` has 11 modified/untracked files (1,048 insertions, 154
  deletions); `git diff --check` passes. Static review of the changed paths and
  added tests found explicit coverage for intra-batch ordering/concurrency,
  foreign-owner readback rejection, readback telemetry, readback failure without
  reuse evidence, and stale-sidecar non-reuse. Focused tests were then run successfully with the source-compatible native
  library and explicit Jieba dictionary: `cargo test -p zg-engine --lib batched_
  -- --test-threads=1` **3/3 passed**; the owner-scoped storage test separately
  passed **1/1**; `cargo test -p zg-engine --lib
  embeddings_in_one_batch_run_concurrently_and_keep_input_order --
  --test-threads=1` passed **1/1**. The earlier failed link used a stale
  prebuilt native library; a first successful link/test attempt also exposed a
  missing `ZVEC_JIEBA_DICT_DIR`, corrected for the passing rerun. No candidate
  code was changed by this review.
- GC/maintenance receipts record 20 one-file passes and three real-corpus passes
  with the stated query-path results. Tests include the cited action/crash/lease
  coverage; the cited serial suites passed. Open evidence gaps include
  daemon-loop-to-real-engine integration, full default-parallel library
  stability, and measured write/space amplification and I/O efficiency. These
  are qualification gaps, not an automatically imposed release hold.
- Current-source audit found no active four-pass trigger or
  optimize-on-completeness path. `needs_optimize` persists retry debt; forced
  full sealing/index construction is selected on fresh/rebuild initialization.
- Native ABI evidence: local SDK requires GLIBC 2.44 and fails the SDK
  verifier's 2.31 ceiling; packaged RC3 minimum GLIBC 2.39 is a separate
  contract. The full C++ build was not run; the contemporaneous receipt records
  the resource observation and deferral. No artifact was produced.
- No commit, push, merge, or release occurred during this audit. This records
  what happened; it is not a prohibition or promotion decision.

## Evidence references and limits

- Current-main profile and receipts: `rust/docs/index-engine-current-main-ricons-profile-20261206.md`; `/home/masis/.cache/zvec-grep/engine-profile-ricons-20261206/`.
- Intra-batch Model2Vec: exploratory report `/home/masis/src/zvec-grep-batched-readback-20261206/rust/docs/model2vec-intra-batch-parallel-profile-20261207.md`; four-arm run summaries, host snapshots, time receipts, and hashes under `/home/masis/.cache/zvec-grep/model2vec-p0-qualification-20261207/runs/attempt-002/`. All four runs completed. The owner accepts the measured result as evidence, but host-pressure differences limit generalization; the performance result remains experimental, not formally qualified.
- Current-main GC source audit: `rust/crates/zg-engine/src/storage/store/mod.rs` (`finalize_writes_detailed`, `run_maintenance`, `finish_forced_maintenance`, `decide_maintenance_with_policy`, `open_tables`) at HEAD `3fd2ae8c`; `service.rs` calls `force_maintenance` only for `rebuilding || fresh_storage`. Historical `bounded:4` commit ancestry and `git grep HEAD` checked. This confirms current source routing only, not release qualification.
- ABI/target evidence: `native/verify.sh` enforces GLIBC ≤2.31 for the SDK; `native/ci-sdk.sh` uses Ubuntu 20.04 for Linux builds; local SDK verification receipt rejects host-built 2.44 SDK. Separately, `rust/docs/rc3-qualification-20261125.md` and `docs/release-notes-0.3.0-rc.3.md` state the packaged RC3 minimum is GLIBC 2.39. Treat the native-library build ABI and installed CLI support minimum as separate contracts. Build preflight/defer receipt: `/home/masis/.cache/zvec-grep/bottleneck-p0-20261207/native-sdk-compat/receipts/`.
- Batched readback report: `/home/masis/src/zvec-grep-batched-readback-20261206/rust/docs/batched-readback-experiment-20261206.md`.
- GC design/coverage, cap sweep, lease fix and general bottleneck reconciliation: `rust/docs/premerge-recovery-20261204/GC-MAINTENANCE-SPEC.md`, `GC-TEST-COVERAGE.md`, `SEGMENT-CAP-SWEEP-20261206.md`, `GC-LEASE-CONTENTION-20261206.md`, `CURRENT-ENGINE-BOTTLENECK-STATUS-20261206.md`, `BOTTLENECK-HANDOFF.md`.
- Principal source: `rust/crates/zg-engine/src/pipelines/indexing/pipeline.rs`, `storage/store/mod.rs`, `storage/fragments/mod.rs`, `models/catalog/entries.rs`; exact function identifiers are included above.

This is an evidence-bounded snapshot, not a claim that every release, production,
query-tail, or resource-qualification question has been closed. The first
Model2Vec attempt (`job-30754-108`) had a parser failure after one successful
parallel arm; that remains preserved as historical evidence. After the owner
revoked the agent-created PSI start gate, attempt 002 completed all four arms.
Its correctness results pass. The owner accepts the measured result as evidence; measured host-pressure differences limit generalization, so performance remains experimental rather than formally qualified. Raw profiles, CPU/RSS,
host snapshots, source verification, and hashes are preserved externally.
No deployment or release operation occurred, and the experiment worktree was
not removed.

## P1 execution checkpoint — 2026-12-07 (PARTIAL)

Execution covered every listed P1 area using retained full-run receipts, source
traces, focused tests, a cold stratified-100 sample, and task-owned 50-file
incremental probes. This is not full Ricons performance qualification.
Remaining gaps are full-scale prepare/commit substage shares, full-scale native
full-build tombstone totals and physical-media write attribution, full-Ricons query latency
tails on normal storage, and a matched cause for the 37→100 s optimize delta. Btrfs clone attempts remain blocked by metadata ENOSPC; the existing workspace root and its `.zvec-grep` child are not Btrfs subvolumes (`btrfs subvolume show` returned `Not a Btrfs subvolume`), so the snapshot alternative is unavailable. A full tmpfs copy of the 3.11-GB root enabled full-index probes, and the cold 100/500-file alternatives also succeeded. Do not rerun previously sufficient full builds merely
to improve metrics.
Receipts and hashes are under `/home/masis/.cache/zvec-grep/p1-20261207/`; no
parallel register was created.

| P1 area | Audit result | Evidence-based next engineering step |
|---|---|---|
| Cold-build embedding remainder (EMB-06/07) | Three full Ricons diagnostic runs, each 16,848 files / 641,709 entities / 0 errors, yielded `index_embedding` 1,188.604 s, 1,381.401 s, and 1,259.623 s; the latter runs had timing/logging instrumentation and are not performance comparisons. In the async-log run, Model2Vec function-wall sum was 421.851 s; tokenizer worker sum 1,675.484 s and table-pool sum 421.498 s (worker-time sums can exceed wall under Rayon parallelism). Scheduler wait and finish-to-resume are logged per call but overlap. Targeted run directly measured 237.075 s coordinator slot waits (1,802 batches) and 0.182 s final drain within 1,043.978 s overall wall. | Full-Ricons coordinator backpressure is measured; these waits overlap worker embedding and do not establish a performance regression or optimization target by themselves. |
| Commit (CMT-01..09) | Direct full cold commit 409.286 s: replace 284.284, readback 109.117, publication 13.359, residual 2.526 s. Readback storage/native-fetch counters overlap. Earlier full aggregate varied (497.936 s). One-file replacement deletes all 14–16 old entities/fragments and writes 15–16 new rows in measured samples; tmpfs strace recorded 15.79 MB syscall write/writev bytes for 53 B input. A separate Btrfs-backed 50-file update of a 33 B append recorded `/proc/PID/io` `write_bytes=25,108,480` (and `wchar=3,221,915`) for the indexing process. Kernel-accounted process writes, not device-media bytes; cannot call this physical amplification. | Full cold commit is decomposed; physical-media write volume and matched amplification factor remain open. |
| Prepare (PRE-01..08) | Direct full cold prepare 328.284 s: parse/extract 221.981, fingerprints 43.999, bind 15.475, reads 5.548, snapshot hash 4.857, fragments 7.265, decode 0.092 s; residual 29.045 s. Second full instrumented run reported 381.420 s (not a performance comparison). Added a 500-file breakdown: prepare 6.530 s with content setup 0.754, parse/extract 4.121, fingerprints 0.972, source read 0.075, bind 0.341, fragments 0.110, owner lookup 0.018 s; measured residual 0.0065 s. This identifies previously untimed work on the sample, but does not directly allocate the first full run's 29.045-s residual. | Full-scale major costs and sample residual are decomposed; exact full-run residual attribution and incremental readback remain open. |
| Optimize regression (GC-25) | Full cold optimize 35.734 s, 95.54% fragment seal (34.140 s). Earlier 37.2 and 100.3 s runs remain unmatched; host snapshots and stable gross artifact volumes do not explain the difference. | Seal is confirmed as dominant work; historical variance cause remains unresolved. |
| Incremental workload (INC-01..09) | Historical full-index/sample updates measured before the delta implementation: one-file edits scanned all 16,848 files (3.410 s untraced; 4.710 s under strace); lock wait 2.181/3.119 s. Five staggered queries on Btrfs sample-50 during a five-file update showed 1.235–1.698 s lock waits, 0.551–0.562 s FTS, 0 failures. Exact historical one-file old-row counts: 14 entity+14 fragment on full tmpfs index and 16+16 on Btrfs sample. Separate 33-B append on Btrfs sample: `/proc/PID/io` attributed 25,108,480 `write_bytes` to the indexing process, versus 3,221,915 `wchar`; this kernel counter is not a device-media counter. | Full-size scan, lock delay and process-attributed write volume remain evidenced; delta's write reduction, full-Ricons normal-storage tails and physical-media attribution remain unmeasured. |

### Source trace for the P1 paths

- `WorkspaceIndexService::index` acquires the exclusive workspace lock before
  planning/index work. `plan_pass` loads stored-file metadata, calls scanner
  `discover` with `scope.scan_paths()`, classifies/filter results, resolves IDs,
  then computes the diff. `run_index_pass` records separate `index_scan` and
  `index_diff` durations; `index_candidates_inner` records one broad
  `index_prepare` duration around the full awaited `prepare_candidate` call.
- For embedding, `index_candidates_inner` prepares candidates serially, batches
  pending fragments up to the model limit, pushes futures, and drains them when
  the scheduler reaches its task concurrency. Thus `index_prepare` includes
  serial reads/parsing and can overlap embedding futures already in flight;
  aggregate task durations are not disjoint wall-time shares. `index_embedding`
  is recorded on outcome application, so it is an accumulated task duration,
  not a standalone critical-path interval.
- Commit is recorded around per-file commit or the candidate's grouped
  `commit_files`; that function stages canonical file replacement, performs
  batched exact-owner readback, then publishes per-file reconciliation
  manifests. Existing full-run counters are nested/overlapping; new env-gated
  instrumentation counted old-row deletions for two representative files, and
  the full-index strace sample records syscall-level write/sync counts. This
  does not establish full-build tombstone totals or physical-media amplification. Candidate focused
  correctness tests passed in the compatible native environment; no merge
  decision is included in P1.
- `index_optimize` wraps `finalize_writes_detailed`; that path selects dirty
  collections, runs sequential maintenance stages, and reports stage wall
  durations. Fragment maintenance is outside the store state lock; scalar
  maintenance remains inside it. The 37→100 s aggregate comparison alone does
  not identify which stage or host effect explains the delta.
- Incremental flow acquires the same exclusive workspace lock, builds a scan
  scope from explicit `WorkspaceChange`s (or root-wide scope when absent),
  discovers/classifies files, computes the diff, then prepares candidates and
  commits. The archived priority report separately identifies a possible
  preflight + real-plan double scan for qualifying work-bearing refreshes; its
  measured impact on a fresh full build is zero. The direct sample timers quantify reader wait at both 50-file and full-index
  scales; the full-index observation is on tmpfs, so normal-storage latency
  tails remain unmeasured.

P1 continued with full-Ricons diagnostics on isolated tmpfs copies: async-attribution run indexed 16,848 files / 641,709 entities with 0 failures in 1,155.2 s wall; across 2,786 concurrent embedding calls worker queue/run/finish-to-resume sums were 110.9/422.3/457.2 s and scheduler-wait intervals summed 3,157.0 s (overlapping, not wall shares). A third targeted run directly measured 237.075 s coordinator slot waits across 1,802 saturated batches plus 0.182 s drain, 22.7% of its 1,043.978 s wall; waits are sequential coordinator time included in wall and overlap worker embedding. That run's prepare was 343.236 s, with 342.879 s measured substage sum and 0.357 s residual. Runs are diagnostic, not performance comparisons; original workspace/index untouched and tmpfs copies cleaned. Btrfs sample 33-byte append generated 25.1 MB process-accounted `write_bytes`, not physical-media bytes. Remaining uncertainties: full-Ricons normal-storage search tails; causal explanation for historical 37→100-s optimize variance; actual device-media write amplification. Receipts: `full-cold-ricons-slot-prepare/analysis.json`, `full-cold-ricons-async-attribution/analysis.json`, `sample-50/receipts/process-io-one-file/analysis.json`, `sample-50/receipts/lock-tail-cohort/`. No optimization implementation was started.

### P1 follow-up — offline profile `ricons-20261209` (host timestamp 2026-12-08)

The existing full-Ricons profile (26,170 scanned/added by CLI; 26,150 parse/extract and native-replacement operations; 1,140,020 entities) was analyzed offline; no second Ricons run was made. CLI skip-category counters were 20 each for binary/empty/unsupported; do not sum categories without file-level reconciliation. Its 1,947.017-s root span is accounted for by the serial coordinator path to 1,943.969 s (99.84%): plan 8.324 s, prepare 580.883 s, `FuturesUnordered::next()` slot waits 489.684 s, commit 810.682 s, final drain 0.175 s, finalize 54.222 s. These are not comparable to the 16,848-file historical runs.

- **Embedding:** 5,066 Model2Vec calls, 976,265 unique inputs / 1,265,889 requests; 289,624 same-pass duplicates avoided. Tokenizer accumulated time 3,040.947 s vs table pooling 853.814 s; accumulated per-text worker elapsed / summed batch wall = 5.03, consistent with exercised intra-batch Rayon parallelism. Async dispatch/queue/continuation are not split in this run.
- **Prepare:** 580.883 s; parse/extract 357.499, fingerprints 76.694, content setup 63.296, entity bind 29.326, remaining measured stages 44.009, residual 10.079 s. Parser vs extraction remains combined.
- **Commit:** 810.682 s; native replacement 517.561, manifest readback 180.319 (nested storage 135.136 / native fetch 114.033), publication 108.138, residual 4.663. Old-row deletion within native replacement, fsync cost and device-media writes are not recorded. Persisted content-addressed reuse=0 on this rebuild.
- **Maintenance:** 54.222 s; fragment seal 51.577 (95.1%). Cause of historic optimize variance remains open.
- **Profiler finding:** 451,572 resource samples equal two samples for each of 225,786 parentless spans. They synchronously reread three `/proc` files; `index_workspace` alone emitted 431,304 samples / 165.4 MB. 5,068 receipts are one workspace + 5,066 per-call model + one maintenance profiler. A first-span-only resource-sampling guard was probed in the experiment worktree (focused isolated test passes); original receipts/binary are unchanged. Exact overhead time is not separable, so absolute timings are diagnostic, not clean benchmark measurements.

Full breakdown and limits: `/home/masis/.cache/zvec-grep/p1-20261207/full-ricons-profile-20261209/ANALYSIS.md`; machine aggregates and parser are adjacent. Prior numeric run evidence remains separate; no speed comparison or optimization implementation is implied.

## Open evidence gaps (non-normative)

1. **Performance evidence:** Keep local-main `2,021.70 s` separate from
   experiment results. Attempt 002 shows parallel embedding reductions of
   45.9% and 42.1% across two pairs; host-pressure variation limits
   interpretation. This register makes no merge or release decision.
2. **CMT-07 focused check passed**: count is defined as calls to
   `load_reusable_vectors`, not hit files. The patch remains uncommitted; decide
   separately whether to commit/merge after reviewing the final diff.
3. **Treat both experiment-worktree patches as unfinished integration work.**
   Inspect the full diff/tests and decide their merge/qualification path; do not
   equate a successful candidate run with release readiness.
4. **Residual causes remain open after the 2026-12-09 full profile.** Coordinator path is now accounted within that instrumented run, but worker queue vs async continuation, the then-current native replacement/delete costs, durability/fsync cost, media-write amplification, and historic optimize variance remain unallocated. Fragment-level delta has since been implemented but has not been profiled or benchmarked. Treat the historical stage shares as diagnostic because the profiler sampled `/proc` per span.
5. **Release / CI blockers remain:** GLIBC-target verification and full
   default-parallel test reliability are unresolved in the cited local reports.

---

*Original audit authoring did not modify other pre-existing working-tree files; this register was new then. The offline full-profile P1 addendum was appended on 2026-12-08.*

### 2026-12-08 — approved implementation integration

- The plan-based GC implementation and coverage commits (`c9fb02ae`, `bdb348e6`, `5a86d912`) are already ancestors of local `main` and `origin/main`; no additional merge was needed. The direct E1 durable-debt/bounded:4 branch (`test/e1-wal-debt-20261205`, ending at `55330e02`) is intentionally not merged: its objective is addressed by the successor plan-based maintenance and daemon idle-settlement design, which is the canonical mainline policy. Do not merge E1 as a second write policy or attribute its specific benchmark numbers to main. Fragment-level delta is now implemented separately; its effect on write amplification remains unmeasured.
- Integrated the owner-approved ASCII WordPiece fast path as `d4f8882a` and intra-batch parallel embedding as `8af37aa5`. The intra-batch integration excludes profiler-only instrumentation from the dirty experiment worktree.
- Focused verification passed: 7 Model2Vec tests, 2 ASCII WordPiece tests, `cargo fmt --all -- --check`, and `git diff --check`. No Ricons run or performance remeasurement was performed; attempt-002 remains the accepted performance evidence.
- Batched-readback, profiler instrumentation, and other experiment-worktree changes remain unmerged; the experiment worktree was not modified by this integration.
