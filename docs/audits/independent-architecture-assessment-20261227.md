# Independent Architecture Assessment and Reconciliation

Date: 2026-12-27
Assessment source: owner-provided Astra architecture assessment in the mission prompt
Reviewed baseline: `9041db6f56c2866f66b4dedd398c4937ccf16339`

This durable record condenses the supplied assessment and records source-checked dispositions. The original assessment prose remains in the owner prompt; this is the canonical findings ledger, not a second product specification.

## Final development-baseline closeout (2026-12-27)

- Owner-approved source candidate `7004015efa3fe5e8368526106f32f120ac8e5f29` was fast-forwarded into local `main`; this closeout adds documentation only after that source commit.
- The core enters maintenance mode. RAG research may proceed on the existing retrieval/evidence primitives; do not reopen a core architecture campaign for deferred hypotheses without a concrete product decision.
- Carry F02 rank-payload projection, F03 recall/candidate-economics policy, F04 global context budget/API shape, and F06 updating-view consistency to the RAG foundation work, listed below. The dated `docs/rag/` design notes remain research evidence rather than a current implementation plan. Carry broad performance attribution, Windows native-lock behavior, platform/index breadth, and long-duration resource behavior to the [release qualification backlog](../release/CORE-QUALIFICATION-BACKLOG.md).
- This closeout is a development-baseline merge only. The candidate is **not production-qualified**.

## Assessment summary

The assessment's principal recommendation is accepted: retain the engine-centered modular monolith, native zvec/Proxima, Flat default, direct lexical path, code-outline integration, typed engine boundary and current staged-rebuild/incremental-recovery split. The core work is to remove proven hot-path/research work, state actual read/evidence guarantees, and avoid a storage migration without comparative evidence.

The source review confirms no core answer-generation operation, no globally byte/token-bounded context response, and no query-wide immutable snapshot guarantee on the writer-borrowing path. Verified evidence is a separate primitive with explicit output and source-acquisition limits. The reconciliation did not benchmark or change a canonical index. Final verification used test-owned scratch workspaces and did not load a real model or qualify a release.

## Findings ledger

| Finding | Assessment | Disposition |
|---|---|---|
| **F01 — eager discovery rows** | Confirmed. Call sites built diagnostic JSON vectors before `dump_stage` checked the environment. | **Implemented.** Trace configuration is captured once per indexed search/context operation; stage rows are closures invoked only after an enabled sink opens. Disabled/enabled regression tests were added. No latency/allocation delta was measured. |
| **F02 — rank payload amplification** | Confirmed in representation. `fetch_rank_rows` requests serialized `payload`; rank decoding validates it and keeps compact rank views, but the serialized bytes are still fetched. | **Deferred.** Existing payload-byte and hydrated-content counters are retained. They do not establish physical I/O. A persisted projection would add schema, invalidation and write-cost obligations without measured ROI. |
| **F03 — repeated adaptive recall** | Confirmed. Saturated routes are reissued at increasing top-k depth. | **Partially implemented; policy deferred.** Recall now returns its route plan's RRF normalization, removing the second route/filter-plan construction. Repeated top-k calls remain because an underfilled route is not known to stay exhausted while writer-borrowed reads can observe concurrent commits. No latency or call-count delta was measured. |
| **F04 — context budget and ownership** | Confirmed. `limit` applies per group; global ordering prioritizes up to six primary coverage rows and appends the rest. `ContextResult` contains a global list and per-group `ContextItem` lists. | **Contract reconciled.** Current output has no global item/content-byte/token cap, and duplicate content remains for API compatibility. A globally budgeted response or reference-only group schema is a future versioned API decision. Research selectors were removed under F11. |
| **F05 — evidence acquisition cost** | Confirmed. Output bytes/items previously did not bound request fan-out, source count or full-file reads. | **Implemented.** Assembly and revalidation cap requests at 256, unique sources at 64 and total source bytes at 64 MiB; reads stop at the cap with one-byte overrun detection. Repeated source paths share one cached acquisition. Reaching item count stops later source acquisition. Cap hits produce explicit gaps. |
| **F06 — reader contract mismatch** | Confirmed. `Off`/`Background` context can borrow an active incremental writer; `Wait` does not. The lease protects lifetime, not a query-wide immutable state. | **Implemented.** Result provenance labels `published`, `updating` or `refreshed`. Canonical specs distinguish normal reader admission from writer borrowing and do not claim MVCC semantics. |
| **F07 — provenance reconstruction** | Confirmed. MCP telemetry reread the manifest after retrieval to derive generation identity. | **Implemented.** `ContextWorkspaceIndex.observation` captures storage generation and read view at the engine boundary. MCP telemetry consumes that value instead of reading the manifest again. |
| **F08 — model-free indexing claim** | Confirmed mismatch. Direct lexical search and FTS queries need no model at query time, while persistent indexed creation currently requires an embedding model. | **Documentation reconciled.** The product contract now says this explicitly; no lexical-only storage mode was added. |
| **F09 — freshness/verification layers** | The mechanisms prove different facts. The sidecar probe reuses its changed scan snapshot for status classification; clean-scan seals and storage trust records have separate scopes. | **Deferred.** No consolidation or removal was justified by source inspection alone. No-op refresh cost was not measured. Existing freshness/trust checks remain. |
| **F10 — native ownership** | Confirmed high ownership cost: pinned zvec 0.8.1 plus ordered patches, dynamic optional symbols, `Collection` thread-safety assumptions and close/drop behavior. | **Documentation reconciled.** Native docs now classify correctness/durability, compatibility, performance and unqualified research patches and name the ABI/lifetime assumptions. No patch, SDK, ABI or backend changed. |
| **F11 — research leakage** | Confirmed. `ZVEC_RAG_*` environment variables selected fragment ranking/fusion, rank cutoffs and alternate context selectors in production. | **Implemented by deletion.** Production now has one entity-level fusion/ranking path and one context-ordering policy. The fragment flow, alternate selectors, pack-file side effect and RAG environment controls were removed. Discovery trace remains explicit and lazy. Historical receipts remain untouched. |
| **F12 — generation contract** | Confirmed. The public `ZvecGrep` API provides retrieval/context/evidence, not answer generation. | **Documentation reconciled.** Core generation and agent orchestration are external responsibilities; no generation SPI/runtime was added. |

## Changes and preserved invariants

- Kept modular-monolith ownership, native zvec, Flat default/HNSW compatibility, direct lexical independence, code-outline extraction, typed API, CLI/MCP/daemon adapters and existing persistence paths.
- Removed eager disabled diagnostics and the process-wide RAG ranking/selection variants. Existing entity-level ranking and default context ordering remain the single production policy.
- Bounded verified evidence work without changing `EvidenceBudget`'s existing output fields. `EvidenceGapCode` adds `request_budget_exceeded` and `source_budget_exceeded`; wire consumers can receive these new codes. Rust consumers with exhaustive enum matches must add the two cases.
- Added optional `ContextWorkspaceIndex.observation` with generation/read-view identity. Serialized context responses gain an optional field; Rust clients constructing this result struct directly must add the field. Existing source hash/range/entity/fragment evidence remains the content identity.
- Left public context group contents intact. A new group-reference schema and global context byte budget require a versioning decision.
- Left rank storage, adaptive recall depth/fusion, native patch behavior, freshness sidecars and trust records unchanged.

## RAG carry-forward

These are bounded research questions for the RAG foundation, not authorization to reopen a general core optimization campaign:

- **F02:** establish actual bytes fetched and decode work per useful result; prototype a compact ranking projection only if measurements justify persisted-format and write-cost changes.
- **F03:** compare repeated recall and route economics under updating-view semantics; preserve exact-anchor retrieval, filters, deterministic ranking, and candidate evidence.
- **F04:** define a versioned global context budget and evidence ownership only when agent-facing requirements need them. Current search/context responses do not promise a global item, byte, or token cap.
- **F06:** decide what guarantees agent-facing RAG needs while an incremental writer is active. Current provenance identifies an `updating` read view but does not claim a query-wide immutable snapshot.

The core is in maintenance mode while this work proceeds. Keep these questions in the existing assessment ledger and the RAG foundation sequence in `PLAN.md`; the older `docs/rag/implementation-plan.md` is dated project knowledge, not a current task backlog.

## Verification and measurement

- `bash scripts/check.sh`: **PASS** on the final committed candidate. It ran formatting, all package checks, workspace clippy, the serial Rust workspace suite, Cargo metadata and npm tests.
- Rust workspace: **1,678 passed, 0 failed, 39 ignored**. The ignored cases retain their documented real-model, manual-probe, or pinned-native concurrency reasons. npm suite: **156 passed, 0 failed, 2 skipped**.
- Focused checks: `zg-engine --lib` **916 passed, 0 failed, 33 ignored**; `concurrent_queries` **8/8**; `freshness_probe` **2/2**; research switch guard **2/2**. Disabled/enabled trace behavior, update read-view provenance, evidence budgets, API/CLI/MCP serialization and research-runner refusal are covered by these suites.
- Clippy exited successfully with the repository's existing non-blocking pedantic warning backlog. No unused-import warning remains in the changed retrieval modules.
- Patched zvec SDK was reused at `/home/masis/.cache/zvec-grep/perf-research-20261220/target/release/libzvec_c_api.so`, SHA-256 `e83c1438d75ba64bae4bb53755411d95a34caab1c0eba51515403db160a70152`; `native/verify.sh` passed and `LD_DEBUG` confirmed that exact file was loaded by a native storage test. ORT 1.21.0, SHA-256 `3c8181b339025dd18899916357e74290029722e1d5a5778b4071a733f813420d`, was loaded from the same pinned cache path.
- The hash-verified llama CPU `common` bundle (`zvec-0.1.154-cpu-r2`, manifest SHA-256 `c21ad7af887420e61a414d9989608287ffcaed2467e8f7242f7dd7a7033ddbc3`) was reused where feature-compatible. The featureless `zg-llama-native` build had no matching prebuilt; its CPU variant was built in the task-local `.tmp` target from the already cached pinned source revision `5f55650a78f92aff4d48d671423e888fac0469ff` with offline mode. No zvec SDK rebuild, dependency download, installed-runtime change or real-model load occurred.
- No performance benchmark was run. Performance/resource deltas remain **not measured**; this verification does not qualify a release.

## Working tree and Git state

- Local `main` was fast-forwarded from `9041db6f56c2866f66b4dedd398c4937ccf16339` to source candidate `7004015efa3fe5e8368526106f32f120ac8e5f29`; this closeout is a documentation-only descendant. The candidate branch remains preserved. No push occurred.
- The existing performance research worktree remains at `a90460fec94b55b00ebee70b6673d924dcadc6a4`; no registered RAG worktree exists. The performance worktree was not edited.
- Owner changes to `AGENTS.md` and untracked `AGENTS.md.bak` remain unstaged and unchanged.
- The pre-existing non-empty, unregistered `/tmp/zvec-grep-core-architecture-reconciliation` directory remains untouched. The task verification target and logs are kept under the ignored repository `.tmp/verify-core-architecture-6d308840-20261227/` directory.

## RAG readiness

The core now presents a clearer retrieval/evidence boundary and no longer carries production selector experiments. It is ready for foundational agent-facing evidence work, but not for a claim of globally budgeted context or immutable query snapshots on the updating view. The external agent retains reasoning, query reformulation, investigation loops and generation. No graph, generation runtime or backend migration is required to begin that work. The core remains in maintenance mode while the RAG carry-forward questions above and release gates in the linked backlog are addressed.
