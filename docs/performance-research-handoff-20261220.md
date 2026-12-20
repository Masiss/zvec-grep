# Performance research checkpoint and handoff — 2026-12-20

This is the authoritative entry point for the next performance session. It consolidates the
session's accepted work, rejected/inconclusive work, measurement conditions, owner decisions,
remaining qualification, evidence locations, and rolling ROI. It does not authorize merging,
pushing, releasing, installing, restarting production, rebuilding production indexes, or
deleting research artifacts.

## 1. Repository, checkpoint, and native identity

- Main worktree: `/home/masis/src/zvec-grep` on `main`, fast-forwarded from `1bb6d5cc` to
  **`da420c540c9bf924864e1be59da07adfcdbad9ab`** (`docs: record SIGSEGV root cause and integration checkpoint`).
  All research commits are preserved; no squash. Main worktree was clean at verification.
- Research worktree: `/home/masis/src/zvec-grep-perf-open-20261220`, branch
  `research/perf-open-threads-20261220` at the same integrated commit `da420c54` (kept intact;
  not pushed).
- Session base: `1bb6d5cc` (`docs: record post-fix E2E baseline and performance handoff`).
- Latest code/default commits: **`3d91203e`** (`feat(index): default new vector collections to Flat`),
  targeted ownership fix **`2ff227d8`** (`refactor(engine): keep writer context and options helpers with owners`),
  and integration checkpoint **`da420c54`**. A final handoff-only documentation commit on `main`
  follows this integration checkpoint; use `git rev-parse main` for the exact final main HEAD
  and `git log --oneline --decorate` for the preserved history.
- Session commit history (oldest to newest):
  - `e8216780` — avoid RocksDB read-only open thread fanout (H3; patches 0091/0092)
  - `e831d476` — transpose bulk L0 prune with exact FP16 cosine batches (H5; patches 0093/0094)
  - `86e85355` — cache directory and ignore-chain scan policy decisions
  - `1705d19b` — prepare FP32 cosine vectors for bulk L0 prune (patch 0095)
  - `e706df23` — reuse prepared prune scratch buffers (patch 0096)
  - `a63d40dd` — avoid scan path resolution and ignore-file probes
  - `ad491809` — cache RocksDB hardware concurrency (patch 0097)
  - `ded0e878` — open directory collection lazily for read-only sessions
  - `9d10f914` — skip read-only empty segment and CF prelisting work (patches 0098/0099)
  - `d20ece37` — skip Bloom filter preload on read-only query opens (patch 0100)
  - `e79b84bb` — reuse preflight plan for writable incremental pass
  - `e6291cec` — defer scalar index opens on read-only query segments (patch 0101)
  - `3e1884f4` — lazily open segment forward stores and indexers (H15; patch 0102)
  - `c53fec25` — count live docs from delete bitmap (H17; patch 0103)
  - `6b369905` — preload lazy indexers before segment locks (H17 recovery fix; patch 0104)
  - `52ea1ae2` — skip prior ownership scans for new files
  - `3d91203e` — default new vector collections to Flat; ADR 0010 and canonical doc updates
  - `2ff227d8` — return active-writer context access to `WorkspaceIndexService`/`WriterLease`
    owners and move `IndexOptions` merge helpers to their owner (remove child-parent cycle)
- Native SDK used for final verification/measurements: `candidate-h17/libzvec_c_api.so`
  sha256 `72969cd6216dfadce10c9a045f6f7631675c674452ee9cf9a07368fb89a26882` under
  `/home/masis/.cache/zvec-grep/perf-research-20261220/candidate-h17/`; `native/verify.sh`
  PASS (`SDK symbols OK`). `candidate-h17f` is an identical copy with the same sha256.
- Baseline qualified SDK (start of session): `/home/masis/.cache/zvec-grep/architecture-reset-baseline-20261219/sdk/libzvec_c_api.so`
  sha256 prefix `1e80a44b…a6e3`; pinned zvec `8f6d600db769dcabf92f7af11a8242453b7ae5bf`.
- Worktree state at checkpoint: clean after commits; no merge/push/release/install/restart,
  no production index rebuild, no research-artifact cleanup.

## 2. Owner decision — Flat default

Owner decision (2026-12-20), recorded in
[`docs/decisions/0010-default-flat-vector-index.md`](decisions/0010-default-flat-vector-index.md):

- New vector fragment collections default to Flat (`IndexParams::flat(metric)`).
- HNSW remains a supported optional backend; implementation, native patches, and research
  are preserved.
- Existing HNSW collections retain their persisted schema and remain readable/queryable;
  no automatic migration or rebuild.
- No persisted-format or storage-contract change beyond the default chosen at collection
  creation. Flat scalability/crossover, memory lifecycle, and recovery qualification continue
  in the next session.
- Canonical updates: `PRODUCT.md`, ADR 0006 (default clause superseded in part by ADR 0010),
  `docs/decisions/README.md`, `docs/README.md`, `docs/specifications/native.md`,
  `docs/specifications/alignment-plan.md`, and
  `docs/specifications/subsystems/indexing-storage.md`.

Default-change verification performed:

- Regression test `storage::fragments::tests::new_fragment_collections_default_to_flat_vector_index`
  asserts the default schema vector field is `IndexType::Flat`.
- Full release `zg-engine` lib suite (serial, H17 SDK): **899 passed / 32 ignored / 0 failed**;
  `cargo fmt --all -- --check` PASS.
- Existing HNSW workspace query with the new `zg` binary succeeded (`refresh off`, limit 5,
  5 non-empty hits) without rebuild or migration; workspace probe absent.
- No large new benchmark campaign was run for the default change, per owner instruction.

## 3. Baseline, final results, and measurement conditions

Baseline and evidence are preserved under
`/home/masis/.cache/zvec-grep/perf-research-20261220/` and
`/home/masis/.cache/zvec-grep/code-outline-duplicate-fix-20261220/`.

### Baseline / measurement correction

- Initial handoff 61.45 s wall / 681.77 CPU-s included T0/tracer instrumentation.
- Tracer-free qualified production-SDK fresh HNSW index baseline: **50.37 s wall, 573.44 CPU-s**
  (568.59 user + 4.85 sys), RSS 1,932,020 kB, 13,911 files / 287,823 entities, 0 failed,
  index ~1.8 GB (`index-prod-baseline/`).
- T0 SDK without tracer: 50.64 s / 582.72 CPU-s — T0 overhead ~1.4%, so stage attribution is
  representative. T0 stage counters are cumulative/additive and not entity counts.
- Shared 20-logical-CPU host, no affinity, variable load and `powersave` governor; many runs
  are single-run and host frequency/load differed. Prefer paired/alternating runs and ratios;
  do not treat small differences as confirmed speedups. Raw host snapshots (`host-before.txt`,
  `host-after.txt`), `/usr/bin/time -v`, and query JSONL are retained with each arm.

### Latest key results

- **Query short-thread root cause (H3)**: baseline ~3,028 short-lived threads/query from
  RocksDB `LoadTableHandlers` (`max_file_opening_threads - 1`) plus process-wide background
  pool resize thrash. H3: 10 s uncached p50 293.1 → 203.8 ms, CPU/query 426 → 255 ms (−40%),
  ~0 threads/query in trace; writer pool config preserved. CLI output identical.
- **HNSW bulk L0 prune (H5)**: exact FP16 cosine batch kernels + transposed block-32 prune;
  final index run 43.42 s wall / 454.98 CPU-s vs baseline 573.44 CPU-s (−20.7% CPU, −13.8%
  wall; single/noisy host caveat), bitwise-exactness verified across dimensions/counts, CLI
  query output byte-identical. H4 resume-after-blocker and H6 medoid batch reuse were NO-GO;
  full-active transpose and B16 were rejected/noisy.
- **Default refresh scan-policy cache (Rust)**: p50 default refresh 1,136.9 → 437.8 ms
  (−61.5%), CPU/query ~1.22 → 0.51 s in that arm; later H17 clean run: `refresh=off` p50
  **176.5 ms** vs `refresh=on` **387.3 ms** (≈210 ms/query residual refresh walk/digest).
- **Query storage lifecycle (H9–H17)**: 28 RocksDB DBs/query initially; H10 reduced missing-term
  FTS preads 44.60 → 4.55 MB/query and total preads 49.19 → 7.13 MB/query; H10 skipped
  read-only Bloom filter preload; H11/H15 deferred scalar indexers, forward stores, doc IDs,
  and FTS indexers; H17 delete-bitmap live-doc count and recovery lock preloads. Remaining
  query lifecycle cost still includes FTS/idmap opens, forward table materialization, syscalls,
  and page faults.
- **Matched Flat vs HNSW full indexing (current source, H8/H17-era evidence)**: Flat 38.06 s
  wall / **155.76 CPU-s** (148.86 user + 6.90 sys), peak RSS 1,987,596 KiB, persisted
  1,706,438,656 B; HNSW current 77.10 s / 827.17 CPU-s, RSS 1,927,156 KiB, persisted
  1,846,353,920 B (host variance; Flat indexing CPU and persisted size much lower). Earlier
  +439 MiB Flat peak-RSS anomaly did not reproduce; current peak was +~59 MiB (+3%).
- **Matched Flat vs HNSW query (H17 SDK, 5 s paired, `refresh=off`, limit 10)**:
  Flat p50 **147.2 / 146.7 ms**, 20/20 queries, RSS **1.19/1.18 GB**, system CPU
  **1.41/1.36 s**, minor faults **342k/338k**; HNSW p50 167.7/168.5 ms, 19/19 queries,
  RSS 1.32/1.29 GB, system CPU 1.68/1.69 s, minor faults 422k/377k; hits 10/10 both.
  At 287,823 entities Flat is competitive/lower on these metrics; larger-cardinality crossover
  is not yet qualified.
- **Incremental/lazy open (H15/H17/Round 14)**: H15 reduced incremental add pass 1,397,723 →
  362,860 µs, RSS 811,288 → 480,248 KiB, minor faults 130,752 → 70,967; H17 fixed lazy
  recovery/lock paths; Round 14 skipped old entity/fragment ownership scans for new files:
  add 411 → 374 ms, minor faults 48,406 → 41,307, RSS 479 → 451 MB (single-run shared-host
  signal). Add/modify/delete cycle with H15 passed; residual optimize/maintenance cost remains.

## 4. Decisions ledger (ACCEPT / NO-GO / INCONCLUSIVE)

### ACCEPT (committed on research branch)

- H3 `e8216780` — read-only RocksDB single table-opening thread + preserve writer background
  config (`0091`, `0092`); removes ~3k short-lived threads/query.
- H5 `e831d476` — exact FP16 cosine batch + transposed bulk L0 prune (`0093`, `0094`);
  bitwise-exact, CPU −20.7% on the measured HNSW index run.
- `86e85355` — cache directory selection/ignore-chain decisions in scan policy.
- `1705d19b`, `e706df23` — prepared FP32 prune vectors and scratch reuse (`0095`, `0096`).
- `a63d40dd` — avoid scan path resolution and ignore-file probes.
- `ad491809` — cache RocksDB hardware concurrency (`0097`).
- `ded0e878`, `9d10f914`, `d20ece37` — lazy directory collection, skip read-only empty
  segment/CF prelisting, skip read-only Bloom filter preload (`0098`–`0100`).
- `e79b84bb` — reuse preflight plan for writable incremental pass.
- `e6291cec`, `3e1884f4` — defer scalar indexers and segment forward stores/doc IDs/FTS
  indexers (`0101`, `0102`; H15).
- `c53fec25`, `6b369905` — delete-bitmap live-doc count and lazy doc-ID/recovery lock preloads
  (`0103`, `0104`; H17).
- `52ea1ae2` — skip prior ownership scans for new files.
- `3d91203e` — Flat default for new vector collections (owner decision, ADR 0010).

### NO-GO / rejected / reverted

- H4 resume prune after blocker: only ~3.5 CPU-s (~0.6%) saved; patch archived as
  `archive-0093-h4-prune-resume-NOGO.patch`, not committed.
- H6 reuse exact batch helper for medoid/center distances: worse/neutral in noisy run;
  reverted; H5v2 SDK restored.
- H5 full-active transpose: 2,407 CPU-s, lost cache/TLB locality; rejected.
- H5 B16 small active lanes: lost batching under high load; B32 selected.
- Lazy FTS metadata prototype (earlier research): caused read amplification to ~10.8 GB/query;
  not adopted. H10 Bloom-filter skip adopted instead.
- Default read-session caching was not used to hide open cost; ordinary uncached query path
  preserved (owner decision).

### INCONCLUSIVE / remaining qualification

- Flat larger-cardinality query crossover, higher limits, concurrent workloads, and
  memory-bandwidth scaling are not yet swept; current evidence only covers 287,823 entities
  / limit 10.
- Flat anonymous residency/allocator retention after finalize, close, and repeated incremental
  indexing is not fully attributed; peak footprint looks acceptable but lifecycle qualification
  remains.
- Flat recovery/corruption/interrupted-write and broader incremental delete/modify edge cases
  need dedicated qualification; initial Flat incremental add/modify/delete cycle passed.
- HNSW path is preserved and readable, but HNSW-specific optimization is deprioritized unless
  Flat is rejected or further owner direction changes priorities.
- **Transient SIGSEGV investigation (RESOLVED root cause, not merely rerun-PASS):**
  systemd-coredump records at 18:24, 18:26, 18:33 and 18:43 all have the same stack:
  `zvec_collection_seal` -> `CollectionImpl::optimize` -> `SegmentHelper::Execute` ->
  `SegmentImpl::create_all_vector_indexes` -> `SegmentImpl::create_vector_index` at
  `libzvec_c_api.so+0x518b23`. Disassembly of the crash site is `mov (%rdx),%rax` with
  `rdx == 0`, the `doc_ids_.front()` access during vector block creation. The loaded
  `target/release/libzvec_c_api.so` in those cores was the stale **H16** library, which
  lacked patch 0104's `ensure_doc_ids_loaded()` guard; H17 adds that guard at the start of
  `create_vector_index` (and the vector-merge/insert/recovery/alter paths), and the current
  `target/release/libzvec_c_api.so` hash equals `candidate-h17` (`72969cd6…`). H17 also passed
  10/10 repeated `busy_action_flushes_and_retains_retryable_debt` runs and the full serial
  suite after this investigation. This is an identified stale-build/missing-guard cause, not
  an unexplained H17 flake; no unresolved correctness blocker remains for integration.
- Query default refresh still costs ~210 ms/query; residual forward table materialization and
  FTS metadata reads remain.

## 5. Confirmed root causes, lessons, and invariants

Root causes confirmed by evidence:

1. RocksDB read-only opens spawn `max_file_opening_threads - 1` threads per CF and
   `IncreaseParallelism` thrashes process-wide pools; set one opening thread and avoid
   pool resize on read-only opens, preserve writer settings.
2. HNSW bulk prune is FP16 conversion/FMA-pressure dominated; transpose and exact batched
   kernels help only when active lanes are sufficiently batched; preserve exact arithmetic
   order and blocker/selection ordering.
3. Query cost is dominated by per-query native storage lifecycle (RocksDB opens, FTS
   metadata preload, eager forward-store/table/doc-id materialization), not just search;
   defer opens/materialization and skip provably unnecessary work.
4. Default refresh proves freshness by stat-walk + digest; scan-policy caching helps, but
   stat/digest work remains; do not replace freshness with stale caches or weaken semantics.
5. Small updates paid workspace-wide ownership/planning scans and eager segment open costs;
   skip only provably unnecessary queries/opens, keep recovery and lock ordering intact.
6. Flat avoids HNSW graph construction CPU and is competitive at current query scale, but
   indexing/query resource ratios are host/load-sensitive; keep paired evidence and caveats.

Engineering lessons / invariants to preserve:

- No persisted-format change without owner decision; existing HNSW schemas open as persisted
  and are never auto-migrated/rebuilt. New collections use Flat per ADR 0010.
- Preserve exact search/ranking/result semantics and native arithmetic order; bitwise/CLI
  equivalence checks caught regressions.
- Preserve lazy-loader lock discipline: preload deferred indexers/doc IDs before taking
  segment locks/recovery/merge/alter paths (H17 fix).
- Preserve writer background pool configuration; do not fix read-only behavior by globally
  changing writer settings.
- Keep evidence, raw receipts, candidate SDKs, worktrees, ignored research files, and
  production/shared data untouched; no cleanup in this session.
- Metric counters are additive/concurrent durations, not exclusive wall time; entity counts
  are not invocation counts.

## 6. Rolling ROI window (latest, owner priorities for next session)

1. **Default refresh/freshness architecture** — ~210 ms/query residual on the matched query;
   stat walk + digest/hash; optimize without weakening exact freshness semantics.
2. **Selective forward storage access and query lifecycle** — remaining FTS/idmap opens,
   `MmapForwardStore::open_ipc` full-table materialization, syscalls/page faults/system CPU;
   target per-block/column access and provably unused opens.
3. **Incremental/modify/delete amplification** — workspace-wide plan/scan/file-payload decode
   and maintenance/optimize cost remain; preserve recovery and publication ordering.
4. **Flat scalability, memory lifecycle, and recovery qualification** — synthetic cardinality
   crossover, higher limits/concurrency, repeated incremental finalize/close retention,
   interrupted-write/recovery qualification; no default/format change without owner decision.
5. **FTS residual overhead** — only if ROI remains high after H10; remaining index-block
   metadata reads and any persisted-format/ownership change need an architecture proposal and
   owner decision.
- HNSW-specific optimization is **not** a default priority; revisit only if Flat is rejected
  or owner redirects.

## 7. Raw evidence and artifact map (do not delete/move)

- Main evidence root: `/home/masis/.cache/zvec-grep/perf-research-20261220/`
  - Index arms: `index-prod-baseline/`, `index-prod-final/`, `index-prod-h5b32/`,
    `index-prod-h7/`, `flat-current-20261220/` (`flat.index`, `hnsw.index`), etc.
  - Query arms: `profile-h7-*`, `profile-h9b-*`, `profile-h10-query/`,
    `profile-h15-*`, `query-h17-clean-{off,on}/`, `flat-scalability-20261220/`,
    `flat-query-20261220/`, `flat-hnsw-h10-query/`.
  - Incremental/lifecycle: `incremental-20261220/`, `incremental-profile-h11/`,
    `incremental-cycle-h15/`, `incremental-add-h17-base/`,
    `incremental-add-h18-skipids/`, `incremental-modify-opt-time/`.
  - FTS/query traces: `profile-h7-final-syscalls/`, `profile-h7-final-spans/`,
    `profile-h9d-query/`, `profile-lazydir-query/`, `profile-missing-query/`,
    `retrieval-quality-20261220/`.
  - Candidate SDKs: `candidate-h3`, `candidate-h5b32`, `candidate-h8`, `candidate-h9d`,
    `candidate-h10`, `candidate-h11`, `candidate-h15`, `candidate-h16`, `candidate-h17`,
    `candidate-h17f` (H17/f same library sha); build scripts/logs alongside.
  - Tools: `tools/` (including thread trace/stack sampler and native profiling helpers),
    `link_cmd.txt`, compile/link logs.
- Ignored detailed research state (not committed): `/home/masis/src/zvec-grep/.research/performance-research-20261220/STATE.md`
  (session round-by-round notes); raw evidence above is authoritative for measurements.
- Prior baseline/handoff evidence:
  `/home/masis/.cache/zvec-grep/code-outline-duplicate-fix-20261220/`
  (`run/index`, `run/query_*`, `run/incremental_*`, `receipts/`, `t0-sdk/`).
- Canonical documentation: `PRODUCT.md`, `ARCHITECTURE.md`, `ENGINEERING.md`,
  `docs/specifications/`, `docs/decisions/` (ADR 0010), `docs/README.md`.

## 8. Immediate next-session entrypoint

The research branch is integrated into `main` by fast-forward at
`da420c540c9bf924864e1be59da07adfcdbad9ab` (all commits preserved; no squash). Main is clean,
Flat is the default for new collections (`IndexParams::flat`), and the H17 native SDK
(`candidate-h17` sha256 `72969cd6216dfadce10c9a045f6f7631675c674452ee9cf9a07368fb89a26882`)
matches the current `target/release/libzvec_c_api.so` and passes `native/verify.sh`. Start the
next session from `main` at the final handoff commit recorded by `git rev-parse main`; read
this document and `docs/decisions/0010-default-flat-vector-index.md`; use the raw evidence map
above instead of repeating completed investigations. Continue
autonomous rolling highest-ROI research in the owner priority order in section 6, starting
with default refresh/freshness, then selective forward/query lifecycle, then incremental
amplification and Flat qualification. Preserve HNSW readability, existing evidence/worktrees,
no auto-migration/rebuild, and all session constraints; no push/release/install/restart/
production rebuild/cleanup without owner authorization.
