# Bottleneck-Driven Core Optimization — persistent state

**Status:** ACTIVE — B1 rank-view candidate passes the predeclared synthetic gate (one pair); production/end-to-end qualification remains open. No production benefit is claimed.

## Campaign identity and budget

- Repository: `/home/masis/src/zvec-grep-perf-open-20261220` (the second existing worktree; no third worktree created).
- Campaign branch: `research/bottleneck-core-optimization-20261223`.
- Starting source baseline: `5f45a5364b935eaeefbe29175888e0b44f530fb6` (19 commits ahead of main; includes prior research-source candidates; this is an experimental research baseline, not promotion).
- Main remains clean at `da31f43652ae9fa556d5cb739342d1e9939a1c85`.
- Campaign start: 2026-12-23 16:06:54 +07 (session start); target elapsed 3 h, target stop 19:06:54 +07; absolute hard stop 20:06:54 +07. Reserve the final 30 min for integrated verification, scoped cleanup and handoff. No budget reset after compaction.
- Continuation budget checkpoint at 2026-12-23T19:28:27+07:00: elapsed 3 h 21 min 33 s; 38 min 27 s remain to absolute hard stop 20:06:54. The final 30 min remains reserved for integrated verification/cleanup/handoff, leaving 8 min 27 s of active investigation budget. Original budget, not a reset.
- Limits frozen: max 3 active dominant investigations; max 8 substantive work packages; max 2 implementation experiments per speculative hypothesis. Current counts: 2 substantive packages (B1 rank-view and B2 incremental-maintenance source profile), 1 implementation experiment, B1 synthetic gate PASS, 0 production-accepted/rejected candidates. Source reading and diagnostic profiling do not count as implementation experiments.
- No comprehensive audit, RAG work, production changes, main merge, push, release, canonical index rebuild, or persisted/public contract change.

## Preservation and baseline provenance

- The prior `research/perf-roi-20261222` branch now points to `7e5b5488`, a checkpoint of its two uncommitted Round24 source changes explicitly labeled uncompiled/unrun. The old source checkpoint `5f45a536` remains the new campaign base. No Round24 code was compiled or run. To obey the repository's two-worktree ceiling, the same second worktree path is now checked out on the new campaign branch; the old branch ref, source changes, plans and receipts remain intact and recoverable. Main and its worktree were not changed.
- Current `native/zvec-pin.txt`: `8f6d600db769dcabf92f7af11a8242453b7ae5bf`.
- Current repository `dist/native/linux-x86_64/libzvec_c_api.so` SHA-256 is `04c82f873b292bb608841dfc544328f1eb07178d198c39eac68e0ae7d4254a99`; `native/verify.sh` rejects it (missing `zvec_collection_options_set_fresh_staging`). Do not use this stale artifact.
- Checkpoint SDK `candidate-h17` at `/home/masis/.cache/zvec-grep/perf-research-20261220/candidate-h17/libzvec_c_api.so`: SHA-256 `72969cd6216dfadce10c9a045f6f7631675c674452ee9cf9a07368fb89a26882`, `native/verify.sh` PASS, maximum GLIBC symbol 2.30. `candidate-h17f` has the same library hash. The active research worktree has no `.cargo/config.toml` or `rust/.cargo/config.toml`; do not assume a loader override. Every test/build must explicitly set the native library and target paths and verify the actual loader path.
- Prior read-only candidate SDKs are distinct and experimental: Round11 Flat SDK `359e0fa191795b9efd679e8143bba3db1948c5547c009f0ac1837ed226a44840`; Round21 HNSW SDK `ca6bbb043a9212400369e782344895772c3beb19641da517af42ed3c50ff0463`, built with Round11 read-only mmap changes plus the HNSW dirty-close guard (patch SHA `7ff2eb46cfbe6ab27bf9eb445fb4794cd720dbce94b7be612ecad65b4b87048f`). Round21 test binary SHA `fcca5440f1358e80bb02dae32569f6b378455a6e7b675e3b2262d2a03ff35d4f` resolved exactly to that SDK and passed one synthetic HNSW query/close with no file-set or stable metadata changes. Round11 Flat test also passed against its exact SDK. This is scoped synthetic evidence only; Flat does not qualify HNSW, and these patches are not in `native/patches/`.
- Existing reusable build artifacts: worktree-local `.tmp/build/cargo-target` (1.4 GiB), `.tmp/build/round11-sdk` and `.tmp/build/round21-sdk`. Reuse only after checking dependency/identity. Do not start a new native build or create an external artifact without a separate resource preflight.

## Phase 0 execution-cost map

See [`execution-cost-map.md`](execution-cost-map.md) for stage/data-volume details. Initial evidence points to two possible material bottlenecks, both needing current-path attribution:

1. Query result access/materialization: historical `search_total=613 ms`, `load_results=274 ms` (~45%); high sensitivity to page-cache/read state and no candidate-count attribution. Exact canonical index manifest remains `ff4b572c…ef2387` at `/home/masis/itc/Ricons/.zvec-grep/manifest.json`. Query refresh must remain OFF; no canonical access until the exact experimental SDK/test mode is recorded and index content/metadata are checked before/after.
2. Existing-file incremental maintenance: historical 1.3 s in `index_optimize` vs ~374 ms for add and ~54 ms commit. Round9 synthetic evidence shows a 4-file/512-entity case with a one-token change in a 401-entity file: 498.8 ms `index_optimize`, 409.0 ms fragment optimize, 767.1 ms update wall; the old mixed segment went 512 physical / 111 live and compacted. This is a prior single-run mechanism probe, not a matched current baseline. File-local Rust flush was NO-GO (did not change native segment topology, slower update; no initial+update win).

Freshness is not currently an active investigation: refresh-off default query is ~176.5 ms historically; explicit refresh-on was ~387.3 ms (difference ~211 ms); prior scanner/snapshot work reduced synthetic scanner/probe cost and daemon background mode reuses watcher reconciliation. It becomes active only if current pipeline attribution shows it is a dominant representative path. Cache residency remains a separate unselected question: Round22 saw 430,536 KiB PSS and 104 FD active-to-closed for eight tiny synthetic sessions, not a leak; no policy/cap change is authorized by that observation. Do not continue Round24 by inertia.

## Frozen initial measurement and scope

The freeze is in [`plans/initial-measurement-freeze.md`](plans/initial-measurement-freeze.md). Initial active investigations are capped at two:

- **B1 Query:** diagnostic completed; see [`findings/b1-query-diagnostic-20261223.md`](findings/b1-query-diagnostic-20261223.md). Exact result parity and whole-index content/stable-metadata immutability passed. One trace-on first call showed 2,695 ms recall + 1,782 ms load-results, with 307 loaded candidates and 10 returned, but diagnostic-time memory/swap pressure makes those timings non-baseline. The synthetic rank-view gate now passes; any representative candidate check must use a current-branch exact read-only path, refresh OFF, and fresh whole-index hashes before/after (the old Round3 runner rejects this branch/binary).
- **B2 Incremental modify:** secondary; proceed only if B1 source analysis finds no safe/actionable query mechanism or if native build/headroom is blocked. Use a disposable synthetic fixture under `.tmp/` and matched add/modify; no canonical index mutation. Re-establish stage counts/maintenance scope on the current source before choosing any code change.

B1's implementation choice is frozen in the B1 finding: bounded fully validated rank views followed by top-K hydration. It passed the one-pair synthetic mechanism gate, but production benefit/repeatability are not qualified. The Round4 selective IPC projection/full-table lazy-load design remains NO-GO and must not be repeated. No identity or persisted contract changed. B2 is now source-reprofiled under the canonical E2E headroom blocker; only the native file-boundary seal hypothesis is proposed, with no code or measurement yet.

## Verification and artifact policy

- All new temporary/build/index/profile outputs stay inside this worktree's `.tmp/`; durable state, raw necessary receipts, verdicts and hashes stay under `.research/bottleneck-core-optimization/`.
- No canonical dataset or index clone, copy, mirror or snapshot. Synthetic mutable fixtures only.
- Keep at most one baseline and one candidate synthetic index. Remove only owned disposable experiment data after recording identity, hashes, commands and verdict. Preserve prior research fixtures, SDKs and raw evidence until dependency review.
- Before each performance measurement, record host/process state (load, available memory/swap, PSI, CPU affinity and active heavy processes); record process CPU/RSS/PSS/swap/I/O where available and after-state. A diagnostic run is not a performance claim.
- Final scope will include the affected engine/storage/read-only/incremental tests, output parity, exact native identity, formatting, `git diff --check`, targeted architecture checks, and a representative matched end-to-end run if safe. No core qualification or production-readiness claim.

## Current next action

B1 was atomically checkpointed at `3fd595140d7277491affa441534845d61196b9ca`; qualification is synthetic-only. A representative current-candidate Ricons E2E was blocked before query launch at `MemAvailable=2.3 GiB`, below the 4-GiB low-headroom floor; the only release `runtime_starvation` binary matches the frozen old hash and predates B1. No canonical query/index-content scan or copy was performed. Full blocker receipt: `receipts/canonical-e2e-attempt-20261223/`.

Per the fallback, B2 incremental maintenance was source-reprofiled. Current bulk writes coalesce across files at 1,024 rows/32 MiB; explicit native `seal` exists. Historical 512-physical/111-live mixed segment had garbage 0.783 and was eligible for evacuation; prior Rust-window flush did not isolate native segments and was NO-GO. The bounded native per-file-seal hypothesis is recorded in `plans/b2-native-file-seal-v1.md`; it is not implemented or measured because headroom was below the 4-GiB gate and the final-30-minute verification window has begun. No B2 fixture/index was created.

Current disposition is PARTIAL. Remaining budget at 19:42:28 was 24 min 26 s to the original hard stop 20:06:54; no reset. Continue only integrated verification, evidence/receipt checks, scoped cleanup and handoff during the remaining window. Do not claim production benefit, and do not start an unsafe build or measurement.
- Continuation checkpoint at 2026-12-23T19:42:28+07:00: elapsed 3 h 35 min 34 s; remaining 0 h 24 min 26 s to the original hard stop. The final-30-minute verification/handoff window has begun; no budget reset.
