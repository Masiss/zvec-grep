# Bottleneck and GC handoff (2026-12-05)

Status legend: **DONE** = implemented and verified; **PARTIAL** = implemented,
verification incomplete; **PENDING** = decided but not implemented; **BRANCH** =
implemented only on a branch; **REJECTED** = measured and rejected; **BLOCKED** =
external/pre-existing failure.

Repository: <https://github.com/Masiss/zvec-grep>  
Main snapshot when this was written: `ac530a14` (CI run after it was still
pending; the previous "native success" was a stale cache — see §7).

> **Companion status:** `CURRENT-ENGINE-BOTTLENECK-STATUS-20261206.md` is the
> source-inspection reconciliation against `0781df6e` and already carries the
> archived pipeline-profile bottlenecks (§1b). This file adds the implementation,
> branch, native-build and CI/pending-work view. Read both; if they conflict,
> current `main` plus the run/receipt logs win. Both files were untracked in the
> working tree when this was written. Commit them only after review.

## 0. TL;DR

The **historical** bottleneck on the immediate-maintenance path was native
`optimize()` rewriting an entire collection on every incremental pass, not the
row write. A one-line edit on the 2.72 GB Ricons-derived index took 39.99–53.68
s; optimize was 84–85 % of the pass and wrote ≈3 GB of filesystem output. The
row commit itself was 525.8 ms; flush-only was 634.7 ms and +1 MB. Main's
plan-based GC treatment below addresses that specific path. The separate
2026-12-07 Model2Vec experiment and still-unresolved prepare/commit costs are
summarized in §12; they are not mainline measurements.

The treatment on `main` is a **plan-based GC path**:

- native read-only segment plan;
- flush every actually-dirty collection on each write pass;
- exactly one global action per pass: `SEAL`, `BUILD_INDEXES`, `EVACUATE`,
  `CONSOLIDATE`;
- dynamic segment target, garbage/ROI admission, segment cap for new
  collections, one maintenance lease (process mutex + `flock`);
- daemon settles deferred debt after 10 quiet minutes.

This is **not** "run optimize every time". The old immediate/bounded
maintenance and the first GC implementation are documented in §2–§4.

Remaining work is in §8, including one production-critical item: the segment
cap is **not yet the default for newly created collections**.

## 1. Runtime bottlenecks and their status

| # | Bottleneck | Evidence | Treatment | Status |
|---|---|---|---|---|
| B1 | Native `optimize()` full-collection rewrite; write amplification | `D3` §2, §3e | GC plan: flush + one bounded action; no full merge on a small edit | **DONE (main)** |
| B2 | `optimize()` seals the writing segment on every call → +1 segment/pass, tiny segments | `GC-DESIGN` §9–12 | `FLUSH` does not seal; `SEAL` only at cap; `BUILD_INDEXES` has `build_indexes_only_` | **DONE (main)** |
| B3 | Garbage accumulates; no reclamation policy | `GC-DESIGN` §9–13 | `EVACUATE` eligible segments by `g`/efficiency; `CONSOLIDATE` small segments; `DROP` flag | **DONE (main)** |
| B4 | Reader/iterator blocking during maintenance; workspace lock/residency | `GC-DESIGN` §10, `receipts/concurrency-probe-20261205.txt` | maintenance `RwLock`; iterator APIs take shared gate, finalize takes exclusive; lock order gate→state; backoff/defer | **DONE (main)** |
| B5 | Deferred debt can be stranded on an idle workspace | `D3` §3b; `receipts/daemon-idle-maintenance-20261205.txt` | daemon sweeps resident workspaces; marker quiet ≥10 min and no active index job → `maintain()` | **DONE (main)** |
| B6 | `verify_storage` native probe on every pass | branch `fix/verify-trust-20261205`; `receipts/verify-trust-checks.txt` | trust record + fingerprint; verify inline in `close()`; probe only on missing/mismatch/24 h | **BRANCH (+1)** |
| B7 | An oversized segment cannot be split by `CompactTask` (N inputs → 1 output) | `GC-DESIGN` §11 | segment cap for **new** collections + one-time rebuild; partition works only when inputs are bounded | **PARTIAL / OPEN** — cap is env-only for creation; engine `SEAL` bounds new writes at 65,536, but the native schema stays 10M and legacy segments cannot be split (§8.2) |
| B8 | GC itself is expensive (CPU/RSS/wall) | `GC-DESIGN` §13 | G_min 40 %, E_min 50 %, budget 65,536 docs, one collection, native concurrency 1, nice 10, RAM/disk guards | **DONE (main)**; production validation pending |
| B9 | `--maintain` as a manual CLI knob | design discussion | **Rejected** as a user-facing flag; `maintain()` is internal, daemon calls it | **REJECTED**; CLI has no maintain flag |
| B10 | Gating writes during native optimize | native source phase 2 lock-free; tests | **Rejected**; would block writes up to 97 s with no benefit. Only iterators are gated | **REJECTED** |
| B11 | `DropTask` variant for fully dead segments | `GC-DESIGN` §12 | **Rejected**; `CompactTask.drop_only_` flag is O(1) and the commit loop already handles null output | **REJECTED** |

### 1b. Additional pipeline bottlenecks (archived profile)

Source: `../index-engine-pipeline-profile-audit-20261204.md`, reconciled in
`CURRENT-ENGINE-BOTTLENECK-STATUS-20261206.md`. The profile binary was
`e783d594` plus audit instrumentation and the unmerged ASCII fast path, so these
are not current-main measurements.

| # | Bottleneck | Measured / interpretation | Treatment | Status |
|---|---|---|---|---|
| B12 | Optimize memory peak / possible leak | Old full-merge profile: 2.626 GiB peak, +578 MiB derived file-backed PSS (+92 MiB anonymous) around optimize; current plan-based Ricons run peaks 1.78 GB but has no comparable cold-run profile | Native page/segment activity, not a demonstrated Rust heap leak; profile current main before claiming a fix | **UNQUANTIFIED** |
| B13 | Large single-file embedding queue | Archived profile: 339.690 s residual wait at `embedding_concurrency=1`; over-limit file is a separate future. Dec 7 experiment tested per-input intra-batch parallelism at concurrency 2, not this concurrency-1 queue shape. | Specific single-file/queue A/B remains unrun; do not treat the intra-batch result as resolving B13. | **PENDING / NOT REPRODUCED** |
| B14 | Prepare/commit pipeline bound | Archived profile ~869 s. Separate Dec 7 experiment-branch profile: `index_prepare` 320.17 s, `index_commit` 469.59 s; readback 108.15 s and manifest publish 60.94 s are inside commit. | Measured on a non-main candidate, but prepare and remaining commit work are not decomposed; stage times overlap. No fix established. | **PARTIAL (MEASURED, ROOT CAUSE OPEN)** |
| B15 | Foundation G1–G4 / cgroup-aware pools | Microbenchmarks only; branches/candidates not main | Requalify G1/G3 on current profile; G2/G4 unproven; cgroup commit `2e7d0f90` was removed by the Dec 3 reset | **BRANCH / NOT MAIN** |
| B16 | Model2Vec per-input CPU work inside a batch | Intra-batch Rayon candidate: full Ricons 18:39.91 vs serial baseline 25:25.08; cumulative embedding stage 1,207.30 vs 2,267.87 s. One cross-time run. | Candidate is an uncommitted experiment worktree, base `3fd2ae8c`; keep default concurrency 2; not main or qualified. | **BRANCH / EXPLORATORY** |

### Suspected bottlenecks that were cleared

| Suspicion | Measurement | Verdict |
|---|---|---|
| Rust heap leak behind optimize RSS | old full-merge 2.626 GiB, PSS +578 MiB; one profile supports native page activity, not a leak; no current cold profile | not proven, not disproven; defer until profiled on current main |
| Merge/upstream regression | main 39.99 / 51.57 / 53.68 s on identical input; pre-merge 50.09 / 60.09 s; pre-merge Rust + 0.8.1 native 51.13 s | indistinguishable on this noisy host; no Rust-side change on write→optimize; `D3` §2 |
| Native 0.8.1 library caused it | 51.13 s vs 50.09 s with 0.8.0 | not supported; `D3` §2 |
| Row write/delete is the cost | `index_commit` 525.8 ms; flush-only 634.7 ms, +1 MB, +0.27 % | not the bottleneck; `D3` §3e |
| Unoptimized data is not searchable | FTS 4/4, vector 4/4, hybrid 3/4 top-10 parity; flush-only marker found by FTS+vector | false; `D3` §3e, §4 |
| Native reader/writer concurrency is the blocker | optimize phase 2 is lock-free; searches do not create iterators; only `DocIterator` exclusion and app workspace lock | app lock protocol, not native concurrency; `D3` §3d, `GC-DESIGN` §10 |
| GC `ROI = g/(1-g)` is correct | at g=30 % ROI 0.43, so `ROI>1` rejects what 30 % admits; ignores index rebuild | wrong; corrected to `g/((1-g)(1+f))`; `GC-DESIGN` §13 |

## 2. Treatment directions (chronological, with outcome)

### 2.1 E1 — bounded deferred maintenance (`BRANCH`, not main)

- Branch: `recovery/e1-bounded-20261204` @ `7e580ae0` (+2 vs main)
  <https://github.com/Masiss/zvec-grep/tree/recovery/e1-bounded-20261204>
- Tests: `test/e1-wal-debt-20261205` @ `55330e02` (+4)
  <https://github.com/Masiss/zvec-grep/tree/test/e1-wal-debt-20261205>
- Policy: defer optimize for `K` passes (`bounded:4`), durable debt marker,
  age backstop, force maintenance on rebuild/clean-scan hit.
- Measurements: one edit 9.87 s / 0.039 s optimize / 0.56 GB peak / 91,928 FS
  blocks vs 39.99–53.68 s; amortized 4 edits 15.3 s/edit; `D3` §2–3 and
  `receipts/e1-*`.
- Status: **not merged**. Main now uses the GC plan (§2.3), not the E1 counter.
  Decide whether E1 is superseded, merged as a fallback, or closed. The WAL
  crash test (`interrupted_wal_keeps_deferred_debt_and_settles_after_recovery`)
  is valuable independent of the policy and should be merged if the branch is
  kept.

### 2.2 First GC implementation — rejected shape

- Native `optimize()` as the GC vehicle; immediate/parallel optimize.
- Problems: seals the writing segment every pass; merges every collection;
  parallel collections multiply CPU/RSS; native `CompactTask` cannot split one
  segment; empty compact wastes I/O for fully dead segments.
- Evidence: `GC-DESIGN` §9–11, `receipts/gc-spike-native.patch`,
  `receipts/gc-stage2-native.patch`.

### 2.3 Final GC plan (main)

Native side (`native/patches/0001-maintenance-plan-wal.patch`, pin
`native/zvec-pin.txt`):

- `Collection::maintenance_plan()` read-only: writing docs + per-segment
  physical/live/vector-indexed;
- `seal()`, `build_indexes()` (no seal), `optimize_segments(ids, target)`
  (forced inputs, bounded outputs);
- `CompactTask.drop_only_` for fully dead segments;
- WAL recovery guard and read-only open path.

Rust side (`rust/crates/zg-engine/src/storage/store/mod.rs`):

- `run_maintenance`: flush every dirty collection; collect plans; choose one
  global action; clear acted dirty bits;
- `MaintenanceAction`: `Seal`, `BuildIndexes`, `Evacuate(ids)`,
  `Consolidate(ids)`;
- `MaintenanceLease`: process mutex + `flock`; one action across processes;
- `segment_cap_docs()` default **65,536** for the planner;
- `gc_policy`: `ZVEC_GREP_GC_MIN_GARBAGE` (0.40),
  `ZVEC_GREP_GC_MIN_EFFICIENCY` (0.50), `ZVEC_GREP_GC_BUDGET_DOCS` (65,536);
- dynamic target: `base = ceil(live/cap)`, `target = clamp(base + max(2,
  ceil(base/4)), 2, 64)`;
- `ZG_SEGMENT_MAX_DOCS`: creation-time cap, **optional**; unset = native 10M
  cap (`storage/zvec.rs`);
- `ZG_GC_LAYOUT` sticky manifest field; newer layout → rebuild; old binary
  fail-closed;
- dirty bits: content vs add/remove vs directory, no `DIRTY_ALL`.

Daemon (`workspace_runtime/lifecycle.rs`): `settle_idle_maintenance` every
interval, marker quiet ≥10 min, no active index job → `maintain(root)`.

What the implementation does **not** do: native multi-output split of one
oversized segment; default creation cap; automatic dedicated GC lane separate
from a pass (plan actions run from `finalize_writes`).

## 3. Measurements (source of truth)

All paths below are in `rust/docs/premerge-recovery-20261204/`.

| Measurement | Result | Source |
|---|---|---|
| One-file Ricons edit, immediate optimize | 39.99 / 51.57 / 53.68 s; optimize 33.54 / 44.54 / 44.57 s; 5.95 M FS blocks; 1.95 GB peak | `D3` §2 |
| Same, E1 `bounded:4` | 9.87 s; optimize 0.039 s; 0.56 GB; 91,928 blocks | `D3` §2 |
| Four deferred edits | 61.4 s total = 15.3 s/edit; catch-up 39.55 s | `D3` §3 |
| flush-only edit | 634.7 ms; +1 MB; searchable | `D3` §3e |
| Medium corpus, 4,417 files, 366 MB | FTS 4/4, vector 4/4, hybrid 3/4 top-10 parity | `D3` §4 |
| Capped rebuild, 4,418 files, cap 20k | 3 m 14 s; 64,506 entities; 375 MB; fragments 6, entities 5 | `GC-DESIGN` §12 |
| Partition after 2,000 edits | 536→403 MB; 10.8 s; every output ≤20k live | `GC-DESIGN` §12 |
| DROP test | fragments 2→1; 2.2→0.672 MB; verify OK | `GC-DESIGN` §12 |
| Ricons full rebuild, cap 65,536 | 48 m 37 s; 1,133,460 entities; 4.9 GB; fragments 21, entities 19 | `receipts/ricons-final-planner-20261205.txt` |
| Forced GC at 1 % (upper bound, not policy) | 34.08 s wall; 187.9 s user; 2.08 GB peak; 564 % CPU | `receipts/ricons-valid-cycle-20261205.txt` |
| Policy GC on capped copy (1,800 edits) | 9.75 s; 185 % CPU; 1.10 GB peak | `GC-DESIGN` §13 |
| Real Ricons plan cycle | 9.92 s; 244 % CPU; 1.78 GB peak | `CURRENT-ENGINE-BOTTLENECK-STATUS-20261206.md`, `receipts/ricons-final-planner-20261205.txt` |
| Acceptance tests | 20 pass | `receipts/maintenance-acceptance-20261205.txt` |
| Daemon idle settle | 1 episode/observation; no premature optimize | `receipts/daemon-idle-maintenance-20261205.txt` |

E1 / verify / WAL receipt names: `e1-bounded4*`, `e1-immediate*`,
`e1-default-bound-checks.txt`, `e1-hardening-checks.txt`,
`verify-trust-checks.txt`, `wal-recovery-native-port-20261205.txt`.

## 4. What is on `main` (implemented)

Key commits:

- `9a820fa5` GC layout guard + iterator/maintenance serialization
- `fb33f848` segment cap for newly created collections
- `aaaf3581` sequential one-collection GC + persisted rotation
- `c97cee8a` read-only native maintenance plan
- `6712fbed` plan-based maintenance: flush all, one global action
- `c9fb02ae` fair plan actions: seal, build, evacuate, consolidate
- `93d51df6` daemon settles idle deferred maintenance
- `bdb348e6` configurable GC thresholds + idle sweep coverage
- `321a87f3`, `9d95fb7c`, `fcfa3892` native patch/build/stamp/CI
- `2692e65c` Linux-only CI, no macOS/Windows native jobs
- `bab4dc41` Arrow/Boost.Locale backport
- `2d2c8eab` RaBitQ GCC 9 AVX-512 shim
- `86a446ed` GCC 10 in the Linux native build
- `01eccc21` committed ONNX Runtime 1.21.0
- `0781df6e` removed the host prebuilt SDK (wrong glibc)
- `80951526` fp16 raw-pointer syntax + test error output
- `ac530a14` glibc 2.31 guard + cache key v2 (fixes stale-host-SDK cache)

Merged GC branch: PR #1 / `ea270189` (`fix/gc-stage1-20261205`).

Local tests from the implementation phase (not a CI claim): storage 202,
workspace 80, daemon `workspace_runtime` 59, acceptance 20. Re-run before
citing after further changes.

## 5. Branch inventory (not merged into main)

| Branch | Tip | Ahead | Note |
|---|---|---:|---|
| `recovery/e1-bounded-20261204` | `7e580ae0` | 2 | E1 bounded:4 + age backstop |
| `test/e1-wal-debt-20261205` | `55330e02` | 4 | E1 + WAL crash test + default bounded:4 |
| `fix/verify-trust-20261205` | `3e1eb6b9` | 1 | trust record for `verify_storage` |
| `feat/ascii-wordpiece-20261205` | `24234c9c` | 1 | ASCII wordpiece |
| `audit/premerge-recovery-20261204` | `d39a9f49` | 40 | audit/docs/experiments; D1–D6 and GC docs were copied to main in `d7a3d225` |
| `work/foundation-opt-20261110` | `05cf15a7` etc. | — | G1–G4 microbenchmarks; not merged; see current status file |
| cgroup-aware pools | `2e7d0f90` | — | was removed by the Dec 3 reset; not on main |

Links: `https://github.com/Masiss/zvec-grep/tree/<branch>`.
`fix/gc-stage1-20261205` is merged (0 ahead).

The E1 vs GC overlap is an **open decision**: main's GC plan defers optimize
by policy, not by a `bounded:K` counter. Do not merge both blindly; decide
which default write path is canonical.

## 6. Documentation map

Directory: `rust/docs/premerge-recovery-20261204/`
<https://github.com/Masiss/zvec-grep/tree/main/rust/docs/premerge-recovery-20261204>

- `README.md`, `MANIFEST.md` — index/provenance
- `CURRENT-ENGINE-BOTTLENECK-STATUS-20261206.md` — current-main source-inspection status; also the pipeline-profile bottlenecks (untracked when this was written)
- `../index-engine-pipeline-profile-audit-20261204.md` — recovered profile report (untracked; source hash in the status file)
- `../model2vec-intra-batch-parallel-profile-20261207.md` — separate experiment-branch A/B, full Ricons profile, and controlled async-poll probe
- `D1-GIT-ARCHAEOLOGY.md` — history
- `D2-CAPABILITY-MATRIX.md` — native capabilities
- `D3-REGRESSION-EVIDENCE.md` — the core regression evidence and E1
- `D4-UPSTREAM-VALUE.md`, `D5-RECOVERY-STRATEGY.md`, `D6-LAYER-HANDOFF.md`
- `GC-DESIGN.md` — design, spike, stage 2, ROI correction, policy
- `GC-MAINTENANCE-SPEC.md` — implementation contract (some §13 "remaining"
  notes are older than the final code; reconcile before treating as spec)
- `GC-LEASE-CONTENTION-20261206.md` — root cause and fix plan for the global
  maintenance-lease skip (open; separate session)
- `SEGMENT-CAP-SWEEP-20261206.md` — cap-config candidate and ws2 sweep
  (only on `experiment/segment-cap-config-sweep-20261206`, not main)
- `GC-IMPACT-ANALYSIS.md`, `GC-DESIGN-REVIEW.md`
- `receipts/` — raw logs/patches/measurements

Historical bound sweep: `rust/docs/e1-bounded-maintenance-results-20261110.md`.

## 7. CI / native build state (infrastructure, not runtime GC)

Current workflow `.github/workflows/rust-ci.yml`:

- Linux-only test matrix; macOS/Windows native jobs removed.
- `native-sdk-linux` builds with GCC 10 in Ubuntu 20.04 (glibc 2.31); cache key
  `native-sdk-v2-...`; `native/verify.sh` now rejects any SDK requiring
  GLIBC > 2.31.
- Quality/test jobs use the committed ORT 1.21.0 at
  `native/prebuilt/onnxruntime/linux-x86_64/libonnxruntime.so.1` (glibc 2.27).
- Committed host SDK `native/prebuilt/linux-x86_64` was **removed**; it required
  GLIBC 2.44 and could not load on the runner.

**Cache-poisoning lesson:** the earlier "native SDK success" was a stale
`actions/cache` entry from the host prebuilt. The test job then failed at link:
`undefined reference: cosh@GLIBC_2.44` / `sinh@GLIBC_2.44`. This was not a GC
code failure. `ac530a14` invalidates the cache and adds the glibc guard; the
next native build is the first real GCC 10/20.04 build.

Known red jobs as of this writing:

- `rust quality`: clippy `-D warnings` finds pre-existing `context.rs` lints and
  dead code left by the GC transition: `optimize`, `optimize_dirty`,
  `optimize_one`, `next_gc_target`, `gc_sequential_enabled`, `gc_cursor`,
  `needs_optimize`.
- `ORT on glibc 2.31`: the upstream ONNX Runtime release URL in
  `rust/scripts/onnxruntime-distributions.json` returns 404; quality/test no
  longer need it because the ORT library is committed, but this audit job is
  still broken.
- `rust test`: blocked by the stale SDK, now that the cache is invalidated the
  next run should reach actual tests; do not assume green until observed.

### 7b. Latest CI observation (after native + jieba fixes)

Run `47603924432`: the native SDK is genuinely green (GCC 10, glibc 2.31, all
five patches). The test job ran 1,557 tests: **1,554 passed, 3 failed, 29
skipped**. The three are real GC integration tests, not environment failures:

| Test | Observation | Likely area |
|---|---|---|
| `zg-engine::engine_storage::one_text_model_indexes_text_and_skips_images_without_embedding_them` | `embedding` completeness is `0.0` after a default build; expected complete | The GC plan does not seal/build the writing segment on a full build. The unmerged E1 branch has `force_maintenance` for exactly this (`7e580ae0`); main does not |
| `zg-engine::noop_fast_path::changed_files_take_the_full_path_and_publish` | changed-file full path does not complete/publish | Same full-build/finalize gap; check `force_maintenance` and the plan action |
| `zg-engine::noop_fast_path::repeated_noop_passes_leave_manifest_and_index_untouched` | native index files changed on a no-op | maintenance path opens/writes on a pass that should hit the clean-scan fast path; E1's `maintenance_owed` check (`7e580ae0`) is a candidate |

The other two noop tests pass on this run. Quality is now **154/156 npm tests
pass**; the remaining failure is the fake `llama-cpp-sys` fallback source test
(`FileNotFoundError .../build/llama-cpp-sys-2/.../output`), which is a
packaging/toolchain test, not GC. Do not call the workflow green until the three
tests are fixed or explicitly triaged.


## 8. Pending work (prioritized)

1. **P0 — finish CI truth.** After `ac530a14`, confirm the cold GCC 10 build
   produces a GLIBC ≤2.31 SDK and the test job links/runs. If it fails, capture
   the printed JSON errors. Then fix `rust quality` dead code/context lints or
   explicitly relax the quality gate; decide whether the ORT audit job should be
   removed or repointed. Do not report "native success" from a cached run.
   **Update 2026-12-06:** the native SDK is green (GCC 10, glibc 2.31). `rust
   quality` is red only on the known npm `llama-cpp-sys` fallback test. `rust
   test` is red because of a real product defect: `finalize_writes_detailed`
   takes the machine-wide maintenance lease before flushing and returns `Ok`
   when it is busy, so marker settlement and fresh-build seal/build are
   skipped. Root cause, evidence and fix plan: `GC-LEASE-CONTENTION-20261206.md`.
   Fix it before merging any of the branches below.
2. **P0 — OPEN DECISION, NOT CHOSEN: production segment cap.** There are three
   distinct controls and they do not agree:
   - `segment_cap_docs()` in the planner defaults to 65,536 and is used for
     `SEAL`/GC budgets;
   - `ZG_SEGMENT_MAX_DOCS` is optional at **creation**; unset keeps the native
     schema cap at 10M, and changing it cannot change an existing collection;
   - `CompactTask` is N→1, so a legacy segment (e.g. 1.1M docs) cannot be split
     by GC.

   New collections written through the current plan tend to seal at 65,536 even
   without the env, but a native full `optimize`/merge can still create a
   larger segment, and existing collections are not changed by config. This is
   an **open decision**, not a selected direction. The two options are:
   - **A:** make 65,536 the default/config for new collections and rebuild the
     existing Ricons index once. No native split work; verified by stage 2.
   - **B:** add native multi-output split so an existing oversized segment can
     be partitioned without a rebuild. More invasive; not implemented.

   Do not record A or B as chosen until the owner says so.
   **Update 2026-12-06:** an uncommitted candidate implementing A (persisted
   `MaintenanceConfig`, GC layout v2, explicit `INDEX_INCOMPATIBLE` on a
   native/config mismatch, `gc-cap-sweep` feature) plus the four-cap ws2 sweep
   was committed and pushed as `experiment/segment-cap-config-sweep-20261206`
   (`05f97139`). It is not merged; the report is
   `rust/docs/premerge-recovery-20261204/SEGMENT-CAP-SWEEP-20261206.md` on that
   branch.
3. **P1 — release native SDK.** The release path (`native/ci-sdk.sh`, Ubuntu
   20.04) must produce and verify a glibc 2.31 SDK with GCC 10. Do not commit a
   host-built lib; check GLIBC with `native/verify.sh`. Decide whether to cache
   the CI-built artifact as a prebuilt or build in release CI.
4. **P1 — merge/close branches.** E1/WAL test, verify trust, ASCII. Resolve E1
   vs GC as the canonical write path. Keep the WAL crash test regardless.
5. **P1 — production validation.** One Ricons cycle with the final policy
   (G_min 40 %, E_min 50 %, budget 65,536), measure wall/CPU/RSS/query p95/p99
   and disk; validate the daemon idle path. Existing numbers are from capped
   copies and forced thresholds.
6. **P2 — default/config cleanup.** Make the segment cap an engine policy (not
   env-only), update `GC-MAINTENANCE-SPEC`/`GC-DESIGN` §13 stale "remaining"
   text, and document `ZVEC_GREP_GC_*`.
7. **P2 — platform scope.** CI is Linux-only; macOS/Windows package targets
   still compile the new native calls. Either add a `cfg(target_os = "linux")`
   fallback to the old `optimize_dirty` path or formally drop those targets.
8. **P2 — dead code cleanup.** Remove/allow the old GC functions and stale
   `gc.cursor` field; run clippy with the pinned 1.98.0 toolchain.
9. **P2 — pipeline-profile follow-ups.** B12's cold optimize-memory question
   remains unqualified. B13's specific concurrency-1 single-file queue case
   remains untested; a separate Dec 7 experiment tested per-input intra-batch
   parallelism at concurrency 2, not that queue. B14 now has aggregate
   experiment-branch measurements (`prepare` 320.17 s, `commit` 469.59 s,
   `optimize` 100.34 s), but preparation, remaining commit work, and optimize
   have not been root-caused; readback (108.15 s) and publish (60.94 s) are
   nested in commit. The controlled async probe confirms parent poll cadence can
   contribute to continuation delay, but does not quantify its full-scale share.
   Keep these results separate from main, and only requalify G1/G3 after a
   comparable current-main profile.
10. **P3 — ORT audit.** Fix or retire the 404 audit job; the committed ORT is
   only for quality/test.
11. **P3 — cleanup.** `worktree-wip-20261205/` archive and old worktrees were
    removed; keep the archive or delete after confirming branches. Only the
    main worktree remains.

## 9. Invariants and gotchas

- Native `optimize()` merges **all** persisted segments by default; do not use
  it as the incremental write path.
- `BUILD_INDEXES` must **not** seal; sealing on every pass was the first
  implementation bug.
- `CompactTask` is N→1; one oversized legacy segment cannot be split. Cap only
  applies when a collection is created; a rebuild is required.
- Do not gate writers around optimize; native phase 2 is lock-free. Gate
  iterators (`list_files` etc.) and keep lock order **gate → state**.
- One maintenance action globally; `SEAL` outranks; cursor rotation prevents
  starvation.
- `ZG_SEGMENT_MAX_DOCS` unset ≠ 65,536; see §8.2.
- Host glibc is 2.44; CI runner is 2.39; release target is 2.31. Never use a
  host-built SDK for CI/release.
- WAL/debt: marker is the retry barrier; WAL crash must not swallow debt.
- `--maintain` is not a CLI surface; `maintain()` is internal and the daemon
  calls it.

## 10. Verification commands

```bash
# Native SDK
bash native/build.sh --check dist/native/linux-x86_64
bash native/verify.sh dist/native/linux-x86_64   # symbols + GLIBC <= 2.31

# Rust tests with the patched SDK
cd rust
export ZVEC_LIB_DIR=/path/to/sdk
export LD_LIBRARY_PATH="$ZVEC_LIB_DIR:$LD_LIBRARY_PATH"
export ORT_DYLIB_PATH=/path/to/libonnxruntime.so.1
cargo +1.98.0 test -p zg-engine storage::
cargo +1.98.0 test -p zg-engine --test <name>
cargo +1.98.0 clippy --workspace --all-targets -- -D warnings

# CI
gh run list --repo Masiss/zvec-grep --workflow rust-ci.yml --limit 3
gh run view <id> --repo Masiss/zvec-grep --json jobs \
  --jq '.jobs[] | [.name,.conclusion] | @tsv'
```

## 11. Do not redo

- Do not re-investigate "merge caused the regression" without a clean host; the
  measured spread on identical input was ±29 % and no Rust write-path change
  exists (`D3` §2).
- Do not gate writes during optimize; it was measured/rejected.
- Do not add a `DropTask` variant; `drop_only_` is enough.
- Do not use `ROI = g/(1-g)`; use the corrected efficiency.
- Do not trust a green native job without checking the artifact's GLIBC and
  cache key (the stale-cache failure).
- Do not commit a host-built SDK; glibc 2.44 is not the runner/release target.
- Do not describe main as `bounded:4`; that is `test/e1-wal-debt-20261205`.
- Do not attribute ASCII/G1–G4/trust-record numbers to main.
- The 34 s / 2.08 GB / 564 % run was a forced 1 % threshold, not the final
  policy; the policy/capped and Ricons plan cycles are separate experiments.
- The Dec 7 Model2Vec/prepare/commit profile is from an uncommitted experiment
  worktree, not `main`; do not present its one-run wall-time delta as a
  qualified production speedup.

## 12. Model2Vec and pipeline bottleneck follow-up (2026-12-07)

This section records the latest authorized follow-up; it does not supersede the
mainline baseline or resolve the older P0/P1 items above.

- **Worktree/candidate:** `/home/masis/src/zvec-grep-batched-readback-20261206`,
  branch `experiment/batched-readback-20261206`, base HEAD
  `3fd2ae8c42e5e7053456e4214efd1a02afe714a3`. Model2Vec intra-batch Rayon
  implementation and tests are uncommitted. Runtime implementation and default
  embedding concurrency remain unchanged at 2.
- **Correctness evidence:** 9 Model2Vec tests pass (1 ignored); pinned
  TypeScript oracle passes bit-for-bit; `cargo fmt --check` and `git diff
  --check` pass. Temporary probe code and profile harness were removed after use.
- **Incremental pilot:** two reversed-order A/B pairs over the same 200 edited
  files showed 32–42% lower cumulative embedding-stage time. Wall-time deltas
  varied from −4.5% to −21%; one-run pairs and I/O variation make this pilot
  directional only.
- **Full Ricons run:** candidate completed 16,848 files / 641,709 entities / 0
  failures in 18:39.91 versus serial baseline 25:25.08; cumulative embedding
  stage 1,207.30 s vs 2,267.87 s (−46.8%). Process CPU was nearly unchanged,
  average cores 1.98→2.71. This is a single cross-time comparison: host I/O and
  memory pressure rose by the after snapshot, and optimize was 100.34 s versus
  37.17 s. Treat as exploratory, not a qualified speedup.
- **Other measured stages:** prepare 320.17 s; commit 469.59 s; readback 108.15
  s and manifest publish 60.94 s are components of commit, not extra wall time.
  Optimize is 100.34 s. Stage timings can overlap. Prepare, commit remainder,
  and optimize have only aggregate timings; their root causes are open.
- **Async continuation:** direct runtime handoff was sub-millisecond in the
  isolated probe. A controlled nested-`FuturesUnordered` test showed a 30 ms
  pause in parent polling yields about 30.4 ms before observing an already
  finished child. Source review found inline `prepare_candidate().await` and
  explicit later polls in `index_candidates_inner`. This supports parent poll
  cadence as a possible contributor to the 2.528 s summed incremental-probe
  gap, but does not quantify its share in full Ricons. No runtime change was
  made.
- **Still open:** B12 cold optimize-memory comparison; B13's specific
  concurrency-1 over-limit single-file queue A/B; B14 breakdown of prepare and
  non-readback commit/optimize time. The concurrency-2 intra-batch result does
  not close B13. No production change or mainline qualification is claimed.

Detailed report: `rust/docs/model2vec-intra-batch-parallel-profile-20261207.md`;
comparison and receipts: `/home/masis/.cache/zvec-grep/batched-readback-20261206/`.
