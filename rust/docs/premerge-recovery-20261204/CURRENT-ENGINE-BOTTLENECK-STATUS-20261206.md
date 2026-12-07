# Current engine bottleneck status — 2026-12-06

**Scope:** non-RAG indexing, native maintenance, verification, concurrency, and
build-path status. **Code baseline:** local `main` at `3fd2ae8c`;
`origin/main` at `c6dd8137` (local main is 9 commits ahead; no push was made).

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

The cap mismatch, lease-contention correctness defects, and verified-storage
fast path are now fixed on local `main`; see commits
`05f97139`/`24aea7a4`/`f4b7819a`, `22c8b035`, and `d11c558f` + `22b69ccd`.
Remaining unmerged candidates include the ASCII WordPiece fast path and
cgroup-aware native sizing. The direct E1 `bounded:4` policy is superseded by
plan-based GC and should not be merged as a second canonical write policy.

**Lease fix (`22c8b035`):** flush and no-action settlement no longer require the
machine-wide maintenance lease. A selected action that loses the lease returns
retryable `RESOURCE_BUSY` and retains durable debt; forced fresh-build
seal/index maintenance remains unconditional per workspace so an incomplete
index is never published. See
[`GC-LEASE-CONTENTION-20261206.md`](GC-LEASE-CONTENTION-20261206.md).

## Mainline disposition

| Bottleneck / fix | Current status | Evidence and limits |
|---|---|---|
| Full-collection `optimize()` after every writing pass | **Addressed on main by plan-based maintenance** | `finalize_writes_detailed()` flushes dirty collections, gathers native plans, then runs at most one planned action. Mainline commits `c97cee8a`, `6712fbed`, `c9fb02ae`, merged by `ea270189`. The historical measurements remain valid for the old path: [D3 §2 and §3e](D3-REGRESSION-EVIDENCE.md). Current source: [`store/mod.rs`](../../crates/zg-engine/src/storage/store/mod.rs). |
| E1 objective: avoid repeated full optimize while preserving maintenance debt | **Addressed by successor design; direct E1 policy is unmerged** | Main has durable `optimize.pending`, plan-based one-action maintenance, and daemon settlement of idle workspaces (10-minute marker threshold). It does not use the side branch's `bounded:4` pass counter or its 24-hour next-pass rule. See [GC spec §§2, 5, 14](GC-MAINTENANCE-SPEC.md), [daemon receipt](receipts/daemon-idle-maintenance-20261205.txt). |
| GC / segment growth | **Planner and new-index cap now share one persisted `MaintenanceConfig` on main** | New workspaces default both native segment max and GC budget to 65,536; custom values are recorded in the manifest and applied to every newly created collection. Legacy indexes without a maintenance config retain their recorded native cap; config/native mismatches fail explicitly rather than silently changing an existing index. **Legacy indexes created with the native 10M cap may still contain oversized segments that `CompactTask` cannot split; changing their cap requires an explicit rebuild.** The cap sweep on `ws2` is one run per arm and is a candidate comparison, not a production optimum; see [segment-cap sweep](SEGMENT-CAP-SWEEP-20261206.md), [acceptance](receipts/maintenance-acceptance-20261205.txt), and [Ricons planner](receipts/ricons-final-planner-20261205.txt). |
| Native GC symbols and WAL guard | **Mandatory in app code; packaged build path is wired, qualification is partial** | No Cargo maintenance feature/fallback exists: Rust calls the patched FFI unconditionally. `native/patches/` and the zvec pin are in this repo; `native/build.sh` clones into the local cache and applies the checked-in patch (no upstream repo commit). Release package builds call `native/ci-sdk.sh` and cache per target; runtime packaging stages `libzvec_c_api`. Dedicated `rust-ci` native SDK verification is Linux x86_64 only. Other release targets are configured but lack equivalent receipts; `ci-sdk.sh` uses fixed `linux-x86_64`/`windows-x86_64` output names and `verify.sh` checks symbols, not architecture. No GitHub run status was checked for this update. Treat release qualification as unresolved until a pinned artifact is verified for each target; the historical stale-host-SDK/GLIBC mismatch remains a separate build-provenance risk. See [native README](../../../native/README.md), [`ci-sdk.sh`](../../../native/ci-sdk.sh), and [handoff §7](BOTTLENECK-HANDOFF.md). |
| Per-pass native `verify_storage` probe | **Trust-record fast path is now on main** | `health.json` fingerprints the schema and immutable native data-file metadata; an unchanged, recent, cleanly closed index skips the native probe. Known unusable storage triggers rebuild; indeterminate probe/close/fingerprint results fail closed to normal verification, not forced rebuild. Existing receipt measured ~198 MB lower RSS and avoided a 420–460 ms in-process probe; end-to-end wall time was host-noisy. The hardening landed as `d11c558f` + `22b69ccd`; final validation: 820 unit tests and all 12 integration targets pass serially. The hardened version was not separately benchmarked. See [`health.rs`](../../crates/zg-engine/src/storage/health.rs), [`service.rs`](../../crates/zg-engine/src/pipelines/indexing/service.rs), and [trust receipt](receipts/verify-trust-checks.txt). |
| Query latency during maintenance | **Mitigated, not requalified** | The old probe recorded no errors but rare long stalls around pass boundaries; it predates the merged planner. Main serializes maintenance and limits each pass to one action; the store maintenance write gate means readers must not be assumed to overlap freely. No post-merge Ricons query-tail run is recorded here. See [concurrency probe](receipts/concurrency-probe-20261205.txt), [`store/mod.rs`](../../crates/zg-engine/src/storage/store/mod.rs), and [benchmark results](../../../docs/release/BENCHMARK-RESULTS.md). |
| Arrow/Boost.Locale CMake and RaBitQ compiler compatibility | **Addressed in current main build path** | `native/build.sh` applies the Arrow/Boost.Locale CMake backport and the RaBitQ intrinsic substitution; the Linux native SDK path is configured for GCC 10. Native README's older statement that the clean CMake 4.5 build fails is stale and is corrected separately. |
| Release/per-platform qualification | **Wired for release targets, not equivalently tested** | `rust-publish.yml` lists Linux x64/ARM64, macOS x64/ARM64, and Windows x64/ARM64; `rust-package-build.yml` invokes the per-target SDK builder and package staging. The dedicated test workflow has only the Linux x64 native SDK job. ARM output naming and architecture are not checked by `native/verify.sh`; require target-architecture/runtime smoke evidence before claiming all release targets qualified. No release-profile performance or production p95 is established. |

## Required GC-in-app redesign (from the session log)

The owner requirement was that GC **always ships with the app**—not a user-selectable
feature—and that changes remain in `Masiss/zvec-grep`. Current main matches the
core architecture: maintenance FFI is unconditional in Rust, the native patch and
pin are checked into this repository, and build/package workflows select that
patched SDK. `native/build.sh` patches only its local cached checkout of pinned
upstream source; it does not commit to or push changes to upstream.

**Remaining:** release targets are wired but dedicated native-SDK verification is
Linux x64 only. No target-complete runtime smoke or production query-tail evidence
is recorded here. The older handoff suggests a `cfg` fallback or dropping
macOS/Windows because they call new symbols; current `rust-package-build.yml`
invokes the patched-SDK builder per release target. Do not add an unpatched
fallback without changing the owner's mandatory-GC requirement; qualify the
configured targets instead. This is a rollout/qualification gap, not an optional
GC feature. The newest checkpoint is
[BOTTLENECK-HANDOFF.md](BOTTLENECK-HANDOFF.md).

## Additional pipeline bottlenecks from the archived profile

The full [archived pipeline profile report](../index-engine-pipeline-profile-audit-20261204.md)
was recovered from the archived worktree bundle (original SHA-256
`5e7644deb1438959bcd4225bb5d2c6b0c1c363af9426b104ef407be839dc2d6d`). Its
profile binary used `main` `e783d594`, instrumentation, and the unmerged ASCII
WordPiece fast path; it is not a measurement of current main. Source comparison
shows the indexing scheduler in `pipeline.rs` has not changed since that
baseline; subsequent mainline work primarily changed storage/maintenance
configuration. New aggregate-only current-main Ricons profiles are recorded in
[the 2026-12-06 report](../index-engine-current-main-ricons-profile-20261206.md).
The concurrency-1 arm took 2,876.7 s; the catalog-default concurrency-2 arm took
1,371.8 s (2.10× faster, same output cardinality, +13.6% peak RSS). This is a
single-run directional comparison, not a clean qualification: the first arm
overlapped external CPU-heavy work and host CPU/I/O pressure rose during the
second. The default was already 2; no default change follows from this. The
aggregate profile does not separate model compute from queue wait or replace the
archived event-level profile. The raw archived run files were not present for
independent recalculation.

- **Optimize memory:** the old full-merge profile observed 2.626 GiB peak and a
  +578 MiB derived file-backed PSS increase (+92 MiB anonymous) around optimize.
  This supports native index/page activity rather than a demonstrated Rust heap
  leak; one profile does not prove absence of a leak. Current plan-based GC has
  a separate 5.4 GB Ricons run peaking at 1.78 GB, but no comparable cold-run
  profile, so the change in peak memory on cold indexing remains unquantified.
- **Large single-file embedding queue:** the archived event profile reports
  339.690 s residual wait for the single-file shape at `embedding_concurrency=1`;
  this is derived from model wall minus measured tokenization/vectorization, with
  the scheduler path supporting the queue-wait interpretation. Current
  `pipeline.rs` still pushes an over-limit file as a separate future and bounds
  running futures by scheduler task concurrency; the model catalog default is 2.
  The two current-main aggregate arms show concurrency 2 reduces end-to-end wall
  52.3% versus concurrency 1 on this one corpus; the default is already 2. These
  runs do not attribute queue vs compute and host pressure differed, so they do
  not qualify a higher concurrency or any code change.
- **Prepare/commit pipeline bound:** the archived run measured prepare + commit
  at about 869 s (65% of wall), including extraction, native writes, readback,
  and publish. The new aggregate current-main profile measured 444.5 s prepare
  and 618.0 s commit; its 147.8 s vector readback and 79.7 s manifest publish
  are nested within commit. `record_reconcile_timings()` currently reports a
  readback count of zero on a cold build because it uses `hit_files` as the
  count, so the timing is real but its count field is misleading. A candidate
  improvement is batching exact stored-vector fetches across files; it must retain
  per-file ownership and stored-payload fingerprints. No such optimization has
  been implemented or qualified. These timings are one exploratory current-main
  run, not a general throughput guarantee.
- **Unit typo corrected:** the archived report printed `2,819,702,784 B = 2,626
  GiB`; the correct conversion is **2.626 GiB**. The original archived hash
  above identifies the uncorrected report.

## Remaining candidates not merged to main

These are measured or tested fixes whose results belong to their branches and
must not be attributed to current main:

| Candidate | Branch / commit | What it addresses | Mainline disposition |
|---|---|---|---|
| E1 default `bounded:4` plus age backstop | `origin/test/e1-wal-debt-20261205` / `55330e02` (based on `origin/recovery/e1-bounded-20261204`) | Defers optimize by pass count, persists debt, and tests WAL-crash debt recovery. | **Not merged.** Its core objective is covered by main's newer plan-based GC/idle-settlement design; do not describe main as running `bounded:4`. |
| Trust-record verification gate | Original candidate `origin/fix/verify-trust-20261205` / `3e1eb6b9`; landed as `d11c558f` + `22b69ccd` | Avoids reopening native stores on a trusted no-op while preserving corruption rebuild checks; receipt-only health metadata is excluded from the clean-scan storage seal so recording trust does not invalidate its own no-op hint. | **Merged to local main.** Performance figures remain from the earlier candidate receipt; hardened implementation is test-verified but not rebenchmarked. |
| ASCII WordPiece tokenizer fast path | `origin/feat/ascii-wordpiece-20261205` / `24234c9c` | Fast path for ASCII WordPiece tokenization; separate from incremental full-optimize. | **Not merged.** The archived pipeline-profile binary included this path plus an uncommitted `encode_batch` change, but there is no paired pristine-main ablation; do not attribute those profile timings to current main or claim an isolated speedup from them. |
| Foundation G1–G4 | `origin/work/foundation-opt-20261110` (9 commits based on `e783d594`); `05cf15a7`, `26df0035`, `c7e21c1d`, `e97f4e12` | G1 removes input copies; G2 uses typed scalar projections; G3 narrows ownership/vector fetches; G4 indexes manifest hashes and moves vectors. Release microbenchmarks reported 0.80→0.55 µs/call, 0.26→0.21 µs, ~103→70 µs/fetch, and 47.4→9.7 µs for a 200-entry lookup. Its separate mock end-to-end run ([candidate report](https://github.com/Masiss/zvec-grep/blob/work/foundation-opt-20261110/rust/docs/foundation-opt-phase-ab-20261110.md)) detected **no resource improvement or regression** at 12,600 embeddings / ~54 MB native storage; G4 reuse was not exercised because model identity was unstable. | **Not merged.** The archived Ricons profile's 254 s extraction and 97 s readback make G1/G3 worth a current-main A/B, but the candidate report does not establish an end-to-end win. Do not merge the stale branch wholesale: it also contains diagnostics and benchmark-harness changes. G2/G4 have weaker relevance to cold indexing. |
| Cgroup-aware native pool sizing | `2e7d0f90` | Sizes native pools/cache to the process cgroup rather than host resources. | **Not on current main.** It was once committed, then removed by the Dec 3 reset; check current ancestry, not the old D2 row. |

Local refs at review time included these `origin/*` tracking branches. Their
continued existence on GitHub was not independently queried for this update.

## Measurement cautions

- The **34 s / 2.08 GB / 564% CPU** GC run was a forced 1% garbage-threshold
  experiment, not an upper bound and not the final policy. The capped-copy final
  policy measured 9.75 s / 1.10 GB; the later Ricons plan cycle measured 9.92 s /
  1.78 GB. Keep corpus, build, and policy attached to every number.
- The 2.72 GB one-file optimize run, 373 MB flush-only probe, capped-copy GC
  acceptance run, 5.4 GB Ricons plan cycle, and ws2 segment-cap sweep are
  different experiments.
- Trust-record performance figures in `verify-trust-checks.txt` are from the
  pre-hardening candidate. The final code is correctness-tested but has not
  been performance-remeasured.
- The old query-concurrency probe describes the former optimize path, not a
  current-main latency SLO.
- Recorded test receipts establish only the stated test runs; they do not prove
  production p95, full retrieval parity, or all-platform support.

## Source anchors

- Current code baseline: local `main` `3fd2ae8c`; `origin/main` `c6dd8137`; local main is ahead by nine commits and was not pushed.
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

No dedicated benchmark isolated the final trust-fast-path hardening. A subsequent exploratory current-main Ricons cold rebuild was run after this status snapshot; it is not a trust-fast-path A/B. Verification used `cargo test -p zg-engine --lib -- --test-threads=1` (820 passed, 28 ignored), all 12 integration targets serially (61 passed), and `noop_fast_path` under default parallelism (11/11). After serializing WAL crash-writer tests, the focused WAL group passes under default parallelism (3/3). The latest default-parallel full-lib run had 817 passed, 3 failed, 28 ignored: three store tests failed to acquire native collection locks under parallel load; each passes when run alone. The test harness now avoids M3 mutex-poison cascades, but full-parallel reliability is still unresolved. An earlier pre-fix run also exposed the trust receipt invalidating clean-scan state; that regression was fixed and its moved-workspace test passes. The 2026-12-05 trust performance figures remain historical candidate measurements, not a remeasurement of the hardened commit.

The new exploratory profile is documented in [`../index-engine-current-main-ricons-profile-20261206.md`](../index-engine-current-main-ricons-profile-20261206.md). It used the frozen G2 Ricons source (29,393 files; existing index excluded) and local `main` `3fd2ae8c`. Both concurrency 1 and the model-default 2 cold arms completed with 16,848 files and 641,709 entities, zero failures; wall was 2,876.7 s vs 1,371.8 s, peak RSS 3.04 GiB vs 3.46 GiB. The comparison is one-shot and not cleanly qualified due to host contention. No code/default change is recommended: the model default is already 2. The original Ricons index manifest remained unchanged. Raw receipts/checksums and resource snapshots are under `/home/masis/.cache/zvec-grep/engine-profile-ricons-20261206/`; the old deferral statement is superseded. The earlier resource snapshot remains at `/home/masis/.cache/zvec-grep/verify-trust-20261206/receipts/profile-deferral-resources-20261206.txt` (SHA-256 `9b5c16755942ee1308e94daa7c504fa7fcd9cb1d7ec176f9ae9741129091d25f`).
> Historical status documents above predate later mainline merges. See this file
> before using their “not merged”, “next action”, or “open blocker” labels as
> statements about current `main`.
