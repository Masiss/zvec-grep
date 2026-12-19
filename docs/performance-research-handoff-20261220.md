# Performance research handoff — 2026-12-20

Authoritative starting point for a new performance session. It summarizes state and evidence;
it does not authorize reopening architecture refactors, restarting production, or deleting
research assets.

## 1. Current repository and runtime state

- Branch `main`, clean working tree; local ahead of `origin/main` by 37 commits. No push,
  merge beyond the approved fast-forward, release, install or production runtime change.
- Architecture Reset merged at `3e2fb92f9a287392cb84dda1b021c73bb315f05a`; closing docs at
  `1f497e20`; current code checkpoint **`7fc3b8ce55f8053d1d01eab4cdc1c72df99b8c6d`**
  (`fix(extraction): narrow duplicate JS and TS declaration ranges`).
- Canonical authority: `PRODUCT.md`, `ARCHITECTURE.md`, `ENGINEERING.md`,
  `docs/specifications/`, `docs/decisions/` and `docs/README.md`. Project research/evidence is
  preserved; upstream docs have no architectural authority.
- Code-outline fix: JS/TS duplicate ranges for destructuring/multi-declarator declarations now
  narrowed in the existing adapter path; validator unchanged. Regression tests pass; repository
  `scripts/check.sh` passed with clean observability env; all 10 previously failing files index.
  The clean full HIS_EMR index now has 13,911 files, 287,823 entities, 0 failed/pending.
  Cardinality versus the retired parser's 398,412 is intentional code-outline granularity,
  not lost files; exact old-vs-new entity category diff was not reconstructed.
- Benchmark workspace is a separate full clone at `ceadcafd` under
  `/home/masis/.cache/zvec-grep/code-outline-duplicate-fix-20261220/`; it is **not** the live
  production workspace or daemon. Probe was deleted and workspace Git is clean.
- Production runtime/SDK/index were not changed. Qualified SDK
  `1e80a44b…a6e3` (pin `8f6d600d…`, 86 patches, bundle `d5791466…`) and release binaries are
  in the task cache; T0-only measurement SDK copy is `4d8de1af…e5d8`.

## 2. Clean E2E baseline and measurement semantics

Full details and receipts: [`code-outline-fix-e2e-baseline-20261220.md`](code-outline-fix-e2e-baseline-20261220.md).
Single clean fresh-index run from `7fc3b8ce`:

- **61.45 s process wall**, **681.77 s CPU** (670.64 user + 11.13 sys), max RSS 1,830,880 kB;
  shared noisy 20-CPU host; no affinity; 13,911 files / 287,823 entities / 0 failed.
- I/O: read_bytes 1,188,130,816 B; write_bytes 2,560,143,360 B; rchar 666,400,916;
  wchar 1,826,503,839; index footprint 1,861,553,997 B; temp scratch empty.
- Engine wall critical path: scan/diff ~1.36 s, streaming + ingestion 36.11 s, finalize
  ~22.6 s (`index_optimize` 22.517 s, fragment seal 21.531 s, scalar seal 0.473 s), remaining
  startup/publish/close. `index_commit` 64.660 s across 838 commits is additive concurrent wall,
  not sequential stage time.
- **CPU decomposition (avoid double counting):** HNSW T0 exclusive stages 554.93 s (81.4%);
  model compute pool ~41.2–41.8 s; native `ffi_staging_upsert` 32.643 s; `fts_finish` 10.163 s;
  RocksDB trace-attributed 17.605 s; remaining ~25.22 s. HNSW builder threads total ~567.3 s
  (12.4 s outside T0 scopes). Process-minus-thread-trace gap ~41.8 s matches the persistent
  model pool. RocksDB/remaining are not nested additions to T0 or FFI.
- HNSW T0 dominant stage is `bulk_l0_prune` 402.801 s, 2.777B pairs; all T0 stages total
  3.482B pairs, 523.4M fetches, 721,195 batches. Stage list is in the baseline report.
- Metric semantics already reconciled: engine timings (`index_*`) are additive durations across
  invocations/threads, never exclusive critical-path costs. Native `M4_NATIVE_WRITE_PROFILE`
  stages are wall + thread-CPU additive timers with nested parent/child overlap.
  `staging_write_total` (32.455 s) is root-inclusive, not a new independent bottleneck;
  `ffi_staging_upsert` contains it. `fts_prepare` 13.905 s contains tokenize 5.986 + group
  7.202; `collection_lock_held` 13.753 s contains dispatch 13.167 s. `fts_finish` 10.163 s
  includes merge 8.396 s and finish batch write 4.866 s (overlap). Rust phase2
  `bulk_store_encode_write` 36.403 s includes native `entity_write`+`fragment_write` 32.173 s;
  do not add Rust and native totals.
- Query (same single run, tracer enabled): `refresh=Off` 81 queries/30.20 s, steady p50
  302.2 ms / p99 416.8 ms; default refresh 22 queries/31.45 s, p50 1,363.2 ms / p99 1,532.5 ms.
  All returned 10 hits. Default refresh adds ~1.06 s/query freshness work. Query trace showed
  ~3.0–3.1k short-lived threads per context query (parents mostly two `tokio-rt-worker`
  threads); origin unresolved and tracer overhead not quantified — flag before using latency
  as a narrow optimization target.
- Incremental verification: add 1 file / 1 entity in 1.812 s engine (3.28 s process), coverage
  13,912/13,912 ready, probe #1; delete 1 file / 0 entities in 1.522 s engine (4.02 s process),
  restored 13,911/13,911 ready, probe `No matches.`, Git clean.

## 3. Project research knowledge — what is known and what not to repeat

Consult the existing reports rather than re-running discovery:
- Native ingestion and HNSW history: `docs/native-hnsw-final-handoff-20261217.md`,
  `docs/native-algorithm-opportunities-20261213.md`,
  `docs/native-and-rust-waste-audit-20261213.md`,
  `docs/native-write-path-io-audit-20261213.md`,
  `docs/native-bulk-lane-redesign-20261210.md`, `docs/native-fts-workload-investigation-20261217.md`,
  `docs/native-fts-representation-reuse-20261217.md`, and `.research/cache-evidence-20261219/`.
- Engine resource/IO history: `docs/index-resource-profile-20261209.md`,
  `docs/index-engine-*profile*`, `docs/e7-indexing-scalability-20261114.md`,
  `docs/e8-embedding-acceleration-20261114.md`, `docs/continuation-20261125-rc3-promotion.md`.
- Extraction/parser and code-outline: `docs/architecture-discovery-20261219.md`,
  `docs/specifications/subsystems/extraction.md`, `docs/decisions/0005-production-code-outline-boundary.md`;
  experimental parser decomposition remains research-only and is not production.
- Retrieval/RAG and ranking experiments: `docs/rag/EXPERIMENT-LEDGER.md`,
  `docs/rag/RESULTS-SUMMARY-20261129.md`, `docs/rag/13-RAG-ANSWERABILITY-20261128.md`,
  `docs/rag/15-RAG-ARCHITECTURE-AUDIT-AND-IMPLEMENTATION-PLAN.md` and sibling reports.
  Preserve rejected/inconclusive hypotheses; do not rerun them without new evidence.

Known integrated decisions: Rust-native modular monolith; direct lexical and indexed retrieval
are distinct paths; HNSW is default, Flat experimental, graph optional; native FFI only at real
boundaries; canonical storage/fingerprint, recovery/publication, and resource lifecycle
contracts in `ARCHITECTURE.md`/ADRs must be preserved. Known limits: native staging/scalar/FTS
and HNSW costs are high; off-CPU lock-wait stacks and hardware counters were not captured;
many historical micro-optimizations are already integrated, so measure scope before revisiting.

## 4. Rolling window — highest-ROI next steps

1. **Resolve query short-thread anomaly first** (small focused investigation): determine why
   context queries spawn ~3k threads and quantify tracer-free latency. If real, reducing
   per-query thread churn/resource use is likely higher ROI than broad re-benchmarking.
2. **HNSW L0 prune/candidates attribution** using existing T0 + thread evidence: 81% process CPU
   is already localized; validate whether algorithmic/parallel efficiency work is worthwhile
   against qualification and resource invariants. Do not reopen Flat or parser decomposition.
3. **Native FTS/staging wait analysis** only with existing instrumentation: distinguish
   CPU in `staging_prepare` (17.0 s) / dispatch (13.2 s) from off-CPU collection-lock wait
   (lock-held 13.75 s); obtain off-CPU evidence before claiming a wait bottleneck.
4. **Model compute pool** (~41 s) is second-largest attributable bucket; investigate only
   workload/representation evidence, not a generic model-speed campaign.
5. Preserve baseline evidence; any new benchmark must state whether it is a new hypothesis,
   single-run limitation, host load, SDK identity, and avoid rerunning expensive full indexes merely
   for nicer metrics. Keep scratch under task cache or `.research/`, not `/tmp`.

## 5. Evidence and unresolved items

- Evidence root: `/home/masis/.cache/zvec-grep/code-outline-duplicate-fix-20261220/`
  (`run/index` valid clean index; `run/query_no_refresh`, `run/query_default_refresh`,
  `run/incremental_add`, `run/incremental_delete`, `receipts/repository-check.log`,
  `receipts/targeted-regression.log`, `t0-sdk/`).
- Failed setup attempts (wrong source guard, incomplete clone, wrong CLI flags) are preserved
  in receipts; they are not baseline measurements.
- Not verified: production runtime behavior after fix (no install/restart), tracer-free query
  latency, PSS/swap/perf-counter detail, off-CPU stacks, and exact old-parser-per-category
  cardinality mapping.
- No push/merge/install was performed. Owner decides publication and any next research campaign.
