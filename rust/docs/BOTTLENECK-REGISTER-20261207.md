# Engine bottleneck register — 2026-12-07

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
| EMB-06 | PARTIAL | No substage breakdown. Main con2 profile: 2,021.70 s cumulative embedding timer. Candidate branch: 1,207.305 s. Tokenize/lookup/pool/allocation/queue/orchestration shares remain unknown. |
| EMB-07 | PARTIAL | Direct runtime handoff probe sub-ms; paused-parent test observed 30.382 ms after a 30-ms no-poll window. This validates a possible measurement mechanism, not attribution of the full 2.528 s aggregate or full-Ricons critical path. |
| EMB-08 | DONE (investigated; no change) | Runtime probe did not show a direct handoff bottleneck. Do not alter runtime based on the summed worker-finish-to-resume metric alone. |
| EMB-09 | DONE (investigated; no change) | No larger batch-size optimization selected; full profile did not test larger sizes. The over-limit single-file path remains distinct from normal batch size. |
| EMB-10 | DEFERRED | SIMD pooling remains unimplemented; prior probe puts pooling near 17%, insufficient to justify work without new evidence. |
| EMB-11 | UNKNOWN | No memory-bandwidth saturation measurement located. |
| EMB-12 | PARTIAL | Candidate measured CPU seconds +0.31%, average cores 1.983→2.709, RSS +3.57%; host pressure differed and only one comparison exists. Resource efficiency is not formally qualified. |

### Commit / storage write pipeline

| ID | Status | Evidence / boundary / remaining |
|---|---|---|
| CMT-01 | PENDING | Commit is 456.275 s in local-main con2 run and 469.594 s in experimental candidate; not fully decomposed. Different runs; do not combine. |
| CMT-02 | EXPERIMENTAL | Batched exact-owner stored-vector readback implemented/tested in experiment worktree. Full run counted 732,907 requested/returned/owner-matched/fingerprinted rows; timing was host-confounded and did not show benefit. Candidate patch remains uncommitted. |
| CMT-03 | PENDING | Manifest publication measured 68.69 s (main con2) / 60.94 s (intra-batch candidate); no serialization/write/sync/rename/lock breakdown. |
| CMT-04 | PENDING | Native insert/upsert/delete cost is not isolated in current profile. |
| CMT-05 | DEFERRED | `replace_file` remains file-level replacement; fragment-level delta is not implemented. GC/write-amplification effects are a hypothesis, not measured on a matched workload. |
| CMT-06 | PENDING | Reconciliation is not independently attributed beyond aggregate readback/fetch/publish timers. |
| CMT-07 | IMPLEMENTED, NOT QUALIFIED | Main HEAD used `hit_files` as count despite readback duration on cold builds. Working-tree patch counts actual `load_reusable_vectors` calls; focused regression passes (1/1). Still uncommitted; no full-suite/CI/release qualification. Receipt: `/home/masis/.cache/zvec-grep/cmt07-telemetry-fix-20261207/receipts/`. |
| CMT-08 | UNKNOWN | No Rust/native boundary allocation/copy profile found. |
| CMT-09 | IMPLEMENTED, NOT QUALIFIED | Source tracks dirty collection bits and generation/debt; GC coverage exercises paths. No independent workload/resource qualification found. |

### Prepare / extraction

| ID | Status | Evidence / boundary / remaining |
|---|---|---|
| PRE-01 | PENDING | Main con2 `index_prepare=324.37 s`; branch candidate `320.172 s`. Aggregate only. |
| PRE-02 | UNKNOWN | File read/decode not separately timed in current profile. |
| PRE-03 | UNKNOWN | Parser/AST construction not separately timed. |
| PRE-04 | UNKNOWN | Entity extraction not separately timed on current main. Historical pipeline profile is not current-main evidence. |
| PRE-05 | UNKNOWN | Fragment construction not separately timed. |
| PRE-06 | UNKNOWN | Hash/fingerprint cost not separately timed. |
| PRE-07 | PARTIAL | Earlier G1/G3 copy/ownership candidates are not merged; current-main benefit is not established. |
| PRE-08 | PARTIAL | Source confirms `prepare_candidate(...).await` is inline before polling `running.next()` in `index_candidates_inner`; possible overlap/poll-cadence effect is demonstrated by probe, full impact remains unknown. |

### Workspace scanning and incremental indexing

| ID | Status | Evidence / boundary / remaining |
|---|---|---|
| INC-01 | PARTIAL | Clean-scan/no-op fast paths exist, but no evidence that a one-file change avoids workspace discovery/scanning; full-scan cost for incremental workloads remains unquantified. |
| INC-02 | PENDING | Changed-file path still calls canonical file replacement; no fragment-level delta implementation found. |
| INC-03 | DEFERRED | Same as CMT-05; intentionally outside current GC scope. |
| INC-04 | IMPLEMENTED, NOT QUALIFIED | No-op fast path and trust-record verification exist on main; `noop_fast_path` 11/11 locally under default parallelism. This does not mean full source scanning is eliminated. |
| INC-05 | PARTIAL | Daemon lifecycle has idle maintenance and watcher/index code, but end-to-end watcher-to-visible-index latency not measured in the evidence reviewed. |
| INC-06 | UNKNOWN | Workspace/application lock exists; no current lock-contention profile quantifies its share on user workloads. |
| INC-07 | PARTIAL | Historical FTS max ~14.2 s under indexing; no post-merge query-tail/latency qualification. |
| INC-08 | PARTIAL | Earlier memory/cache work exists; no current read-cache residency measurement tied to this Ricons profile. |
| INC-09 | PENDING | Unattributed wall remains; stage counters overlap and omit substage/critical-path attribution. |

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
| GC-25 | EXPERIMENTAL | Optimize 37.17→100.34 s is from the single intra-batch candidate comparison with increased host pressure; cause unknown, not established regression. A separate single parallel-arm profile measured `index_optimize=220.356 s` with after-run CPU/I/O PSI elevated; it had no serial control and does not explain the cause. |
| GC-26 | PARTIAL; SOURCE VERIFIED | Native collection constructors receive the persisted workspace cap; mismatch with a configured cap fails closed. The test override is a process-global `#[cfg(test)] AtomicU64`; setter tests use `M3_TEST_LOCK` and most use an RAII reset, but the mutex does not serialize every store test and two tests manually reset. Treat parallel test isolation as unresolved; no per-store override exists. |

### Search performance and availability

| ID | Status | Evidence / boundary / remaining |
|---|---|---|
| QRY-01 | PARTIAL | Historical FTS spike observed; no current-main latency-tail remeasurement. |
| QRY-02 | PENDING | Application/workspace lock remains; impact on search under scan/index is not quantified or resolved. |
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
  pairs (-45.9%, -42.1%); wall was faster (-29.3%, -17.5%). The owner accepts
  attempt-002 as valid qualification evidence; host pressure remains recorded
  context for interpreting generalization. Receipts:
  `/home/masis/.cache/zvec-grep/model2vec-p0-qualification-20261207/runs/attempt-002/`;
  owner amendment: `.../receipts/owner-amendment-001-20261207.md`. All 53
  entries in `receipts/attempt-002-all-runs-SHA256SUMS` verify. The result is
  still experimental, not a release or merge decision.
- Focused verification on 2026-12-07: `cargo test -p zg-engine
  storage::store::tests::gc_ -- --test-threads=1` passed **10/10**. The daemon
  `idle_sweep_settles_only_markers_older_than_the_quiet_period` test passed
  **1/1** with the current native library. That daemon test uses a recording
  executor; it does not close the real daemon→engine integration gap.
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
- Intra-batch Model2Vec: exploratory report `/home/masis/src/zvec-grep-batched-readback-20261206/rust/docs/model2vec-intra-batch-parallel-profile-20261207.md`; four-arm run summaries, host snapshots, time receipts, and hashes under `/home/masis/.cache/zvec-grep/model2vec-p0-qualification-20261207/runs/attempt-002/`. All four runs completed, but host pressure differences prevent a formal qualification claim.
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
Its correctness results pass, but measured host-pressure changes leave the
performance result directional rather than qualified. Raw profiles, CPU/RSS,
host snapshots, source verification, and hashes are preserved externally.
No deployment or release operation occurred, and the experiment worktree was
not removed.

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
4. **Keep the residual queue, prepare, commit and optimize causes open.** Existing
   stage totals are not causal decomposition; no full-Ricons critical-path
   profile closes them.
5. **Release / CI blockers remain:** GLIBC-target verification and full
   default-parallel test reliability are unresolved in the cited local reports.

---

*Audit authoring did not modify pre-existing working-tree files. This file is a
new register; the working tree was already dirty before it was created.*
