# Current engine bottleneck status — 2026-12-06

**Scope:** non-RAG indexing, native maintenance, verification, concurrency, and
build-path status. **Code baseline:** `main` / `origin/main` at
`ac530a1445f873537a9a65c0c770177a04783c82`.

D1–D6 and the early GC review are point-in-time audit documents. Later changes
were merged after those snapshots. This note reconciles their findings against
the current main source and retained receipts. It is not a fresh performance
campaign.

## Executive status

The measured incremental bottleneck—full native collection optimization after
each writing pass—has been **replaced on main** by plan-based maintenance. The
objective behind E1 is therefore addressed, but the direct E1 `bounded:4`
implementation is **not** what landed: current main uses flush plus a native
plan and at most one maintenance action per pass, with daemon idle settlement.

Several independently completed optimizations remain on remote-tracking branches
rather than main. In particular, the trust-record fast path, direct E1
`bounded:4` policy, ASCII WordPiece fast path, and cgroup-aware native sizing
must not be reported as mainline fixes.

**Open defect (2026-12-06):** the maintenance lease is acquired before the
per-workspace flush in `finalize_writes_detailed`, and a busy lease makes the
pass return `Ok` without settling the marker or running forced fresh-build
maintenance. This is the root cause of the four nondeterministic CI test
failures on `50967b47`; see
[`GC-LEASE-CONTENTION-20261206.md`](GC-LEASE-CONTENTION-20261206.md).

## Mainline disposition

| Bottleneck / fix | Current status | Evidence and limits |
|---|---|---|
| Full-collection `optimize()` after every writing pass | **Addressed on main by plan-based maintenance** | `finalize_writes_detailed()` flushes dirty collections, gathers native plans, then runs at most one planned action. Mainline commits `c97cee8a`, `6712fbed`, `c9fb02ae`, merged by `ea270189`. The historical measurements remain valid for the old path: [D3 §2 and §3e](D3-REGRESSION-EVIDENCE.md). Current source: [`store/mod.rs`](../../crates/zg-engine/src/storage/store/mod.rs). |
| E1 objective: avoid repeated full optimize while preserving maintenance debt | **Addressed by successor design; direct E1 policy is unmerged** | Main has durable `optimize.pending`, plan-based one-action maintenance, and daemon settlement of idle workspaces (10-minute marker threshold). It does not use the side branch's `bounded:4` pass counter or its 24-hour next-pass rule. See [GC spec §§2, 5, 14](GC-MAINTENANCE-SPEC.md), [daemon receipt](receipts/daemon-idle-maintenance-20261205.txt). |
| GC / segment growth | **Plan-based maintenance is implemented; default-created indexes still have a P0 cap gap** | Main has native plan/apply, seal/build-index/evacuate/consolidate, thresholds, and idle settlement. Planner budget defaults to 65,536 docs, but `ZG_SEGMENT_MAX_DOCS` at collection creation is optional; unset preserves native 10M. Thus normal new indexes can still create segments too large for the planner's bounded assumption, and one oversized segment cannot be split by current compaction. The 20-pass acceptance and 5.4 GB Ricons/9.92 s cycle used capped layouts; they do not prove the default layout is protected. See [handoff §2.3 and §8](BOTTLENECK-HANDOFF.md), [acceptance](receipts/maintenance-acceptance-20261205.txt), and [Ricons planner](receipts/ricons-final-planner-20261205.txt). |
| Native GC symbols and WAL guard | **Mandatory in app code; packaged build path is wired, qualification is partial** | No Cargo maintenance feature/fallback exists: Rust calls the patched FFI unconditionally. `native/patches/` and the zvec pin are in this repo; `native/build.sh` clones into the local cache and applies the checked-in patch (no upstream repo commit). Release package builds call `native/ci-sdk.sh` and cache per target; runtime packaging stages `libzvec_c_api`. Dedicated `rust-ci` native SDK verification is Linux x86_64 only. Other release targets are configured but lack equivalent receipts; `ci-sdk.sh` uses fixed `linux-x86_64`/`windows-x86_64` output names and `verify.sh` checks symbols, not architecture. Live run [`47548825028`](https://github.com/Masiss/zvec-grep/actions/runs/47548825028) was checked during this investigation: overall still in progress, `native-sdk-linux` build step in progress; `rust quality` failed at Clippy; both ORT audit jobs failed at "Prepare and audit official CPU runtime" (the handoff identifies the upstream URL 404). Do not claim the cold SDK build passed until its verify/artifact steps complete. See [native README](../../../native/README.md), [`ci-sdk.sh`](../../../native/ci-sdk.sh), and [handoff §7](BOTTLENECK-HANDOFF.md). |
| Per-pass `stored_index_unusable` native verification | **Still present on main** | The indexing service still calls the probe before each pass. The trust-record/fingerprint fast path is a completed side-branch candidate, not a mainline change. Its receipt measures about 198 MB lower RSS and a 420–460 ms in-process probe avoided; paired end-to-end wall time was host-noisy. See [`service.rs`](../../crates/zg-engine/src/pipelines/indexing/service.rs) and [trust receipt](receipts/verify-trust-checks.txt). |
| Query latency during maintenance | **Mitigated, not requalified** | The old probe recorded no errors but rare long stalls around pass boundaries; it predates the merged planner. Main serializes maintenance and limits each pass to one action; the store maintenance write gate means readers must not be assumed to overlap freely. No post-merge Ricons query-tail run is recorded here. See [concurrency probe](receipts/concurrency-probe-20261205.txt), [`store/mod.rs`](../../crates/zg-engine/src/storage/store/mod.rs), and [benchmark results](../../../docs/release/BENCHMARK-RESULTS.md). |
| Arrow/Boost.Locale CMake and RaBitQ compiler compatibility | **Addressed in current main build path** | `native/build.sh` applies the Arrow/Boost.Locale CMake backport and the RaBitQ intrinsic substitution; current native SDK CI config uses GCC 10 (HEAD `ac530a14`). Native README's older statement that the clean CMake 4.5 build fails is stale and is corrected separately. |
| Release/per-platform qualification | **Wired for release targets, not equivalently tested** | `rust-publish.yml` lists Linux x64/ARM64, macOS x64/ARM64, and Windows x64/ARM64; `rust-package-build.yml` invokes the per-target SDK builder and package staging. The dedicated test workflow has only the Linux x64 native SDK job. ARM output naming and architecture are not checked by `native/verify.sh`; require target-architecture/runtime smoke evidence before claiming all release targets qualified. No release-profile performance or production p95 is established. |

## Required GC-in-app redesign (from the session log)

The owner requirement was that GC **always ships with the app**—not a user-selectable
feature—and that changes remain in `Masiss/zvec-grep`. Current main matches the
core architecture: maintenance FFI is unconditional in Rust, the native patch and
pin are checked into this repository, and build/package workflows select that
patched SDK. `native/build.sh` patches only its local cached checkout of pinned
upstream source; it does not commit to or push changes to upstream.

**Not complete:** (1) collection creation still leaves the native 10M-doc cap
when `ZG_SEGMENT_MAX_DOCS` is unset, although the planner assumes 65,536; (2) the
post-`ac530a14` cold Linux SDK build result is pending in the latest handoff (it
points to run `47548825028`; live API still showed the SDK build in progress); and
(3) release targets are wired but only Linux x64 has a dedicated SDK verification
job. The older handoff suggests a `cfg`
fallback or dropping macOS/Windows because they call new symbols; current
`rust-package-build.yml` actually invokes the patched-SDK builder per release
target. Do not add an unpatched fallback without changing the owner's mandatory-GC
requirement; qualify the configured targets instead. These are rollout/correctness
gaps, not optional GC features. The newest checkpoint is
[BOTTLENECK-HANDOFF.md](BOTTLENECK-HANDOFF.md).

## Additional pipeline bottlenecks from the archived profile

The full [pipeline profile report](../index-engine-pipeline-profile-audit-20261204.md)
was recovered from the archived worktree bundle (original SHA-256
`5e7644deb1438959bcd4225bb5d2c6b0c1c363af9426b104ef407be839dc2d6d`). Its
profile binary used `main` `e783d594`, instrumentation, and the unmerged ASCII
WordPiece fast path; it is not a measurement of current main. The raw run files
at the report's external paths were not present in the archive and are not
currently available for independent recalculation.

- **Optimize memory:** the old full-merge profile observed 2.626 GiB peak and a
  +578 MiB derived file-backed PSS increase (+92 MiB anonymous) around optimize.
  This supports native index/page activity rather than a demonstrated Rust heap
  leak; one profile does not prove absence of a leak. Current plan-based GC has
  a separate 5.4 GB Ricons run peaking at 1.78 GB, but no comparable cold-run
  profile, so the change in peak memory on cold indexing remains unquantified.
- **Large single-file embedding queue:** the profile reports 339.690 s residual
  wait for the single-file shape at `embedding_concurrency=1`; this is derived
  from model wall minus measured tokenization/vectorization, with the scheduler
  path supporting the queue-wait interpretation. Current
  `pipeline.rs` still pushes an over-limit file as a separate future and bounds
  running futures by scheduler task concurrency. The proposed A/B at concurrency
  2/4 or splitting the file into ordinary model batches has not been recorded.
- **Prepare/commit pipeline bound:** that run measured prepare + commit at about
  869 s (65% of wall), including extraction, native writes, readback, and
  publish. No pipeline-overlap or commit-batching fix is established by the
  cited mainline commits. These timings are one instrumented debug run, not a
  general throughput guarantee.
- **Unit typo corrected:** the archived report printed `2,819,702,784 B = 2,626
  GiB`; the correct conversion is **2.626 GiB**. The original archived hash
  above identifies the uncorrected report.

## Completed candidates not merged to main

These are real, measured or tested fixes, but their results belong to their
branches and must not be attributed to current main:

| Candidate | Branch / commit | What it addresses | Mainline disposition |
|---|---|---|---|
| E1 default `bounded:4` plus age backstop | `origin/test/e1-wal-debt-20261205` / `55330e02` (based on `origin/recovery/e1-bounded-20261204`) | Defers optimize by pass count, persists debt, and tests WAL-crash debt recovery. | **Not merged.** Its core objective is covered by main's newer plan-based GC/idle-settlement design; do not describe main as running `bounded:4`. |
| Trust-record verification gate | `origin/fix/verify-trust-20261205` / `3e1eb6b9` | Avoids reopening native stores on a trusted no-op while preserving corruption rebuild checks. | **Not merged.** Main still runs `stored_index_unusable`. |
| ASCII WordPiece tokenizer fast path | `origin/feat/ascii-wordpiece-20261205` / `24234c9c` | Reduces tokenizer cost on ASCII indexing inputs; separate from the incremental full-optimize bottleneck. | **Not merged.** Do not include its measured speedup in mainline results. |
| Foundation G1–G4 | `origin/work/foundation-opt-20261110`; `05cf15a7`, `26df0035`, `c7e21c1d`, `e97f4e12` | G1 removes input copies; G2 uses typed scalar projections; G3 narrows ownership/vector fetches; G4 indexes manifest hashes and moves vectors. Microbenchmarks reported 0.80→0.55 µs/call, 0.26→0.21 µs, ~103→70 µs/fetch, and 47.4→9.7 µs for a 200-entry lookup, respectively. | **Not merged.** The new profile's 254 s extraction and 97 s readback make G1/G3 worth targeted requalification; those microbenchmarks do not establish end-to-end gains. G2/G4 remain unproven for this run (cold indexing has no reuse). |
| Cgroup-aware native pool sizing | `2e7d0f90` | Sizes native pools/cache to the process cgroup rather than host resources. | **Not on current main.** It was once committed, then removed by the Dec 3 reset; check current ancestry, not the old D2 row. |

Local refs at review time included these `origin/*` tracking branches. Their
continued existence on GitHub was not independently queried for this update.

## Measurement cautions

- The **34 s / 2.08 GB / 564% CPU** GC run was a forced 1% garbage-threshold
  experiment, not an upper bound and not the final policy. The capped-copy final
  policy measured 9.75 s / 1.10 GB; the later Ricons plan cycle measured 9.92 s /
  1.78 GB. Keep corpus, build, and policy attached to every number.
- The 2.72 GB one-file optimize run, 373 MB flush-only probe, capped-copy GC
  acceptance run, and 5.4 GB Ricons plan cycle are different experiments.
- The old query-concurrency probe describes the former optimize path, not a
  current-main latency SLO.
- Recorded test receipts establish only the stated test runs; they do not prove
  production p95, full retrieval parity, or all-platform support.

## Source anchors

- Current code baseline: `main` `ac530a14`; worktree was clean before these doc
  changes.
- Plan-based GC and daemon lane: mainline history `ea270189` and its first
  parent/feature commits.
- Native maintenance implementation:
  `rust/crates/zg-engine/src/storage/store/mod.rs` and
  `rust/crates/zg-engine/src/pipelines/indexing/service.rs`.
- Retained receipts: `receipts/maintenance-acceptance-20261205.txt`,
  `receipts/ricons-final-planner-20261205.txt`,
  `receipts/concurrency-probe-20261205.txt`,
  `receipts/verify-trust-checks.txt`, and
  `receipts/wal-recovery-native-port-20261205.txt`.

No performance benchmark was run for this status update. Conclusions are limited
to current-source inspection, commit ancestry, and the listed receipts.
> Historical status documents above predate later mainline merges. See this file
> before using their “not merged”, “next action”, or “open blocker” labels as
> statements about current `main`.
