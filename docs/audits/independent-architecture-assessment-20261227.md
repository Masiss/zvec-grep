# Independent Architecture Assessment and Reconciliation

Date: 2026-12-27
Assessment source: owner-provided Astra architecture assessment in the mission prompt
Reviewed baseline: `9041db6f56c2866f66b4dedd398c4937ccf16339`

This durable record condenses the supplied assessment and records source-checked dispositions. The original assessment prose remains in the owner prompt; this is the canonical findings ledger, not a second product specification.

## Assessment summary

The assessment's principal recommendation is accepted: retain the engine-centered modular monolith, native zvec/Proxima, Flat default, direct lexical path, code-outline integration, typed engine boundary and current staged-rebuild/incremental-recovery split. The core work is to remove proven hot-path/research work, state actual read/evidence guarantees, and avoid a storage migration without comparative evidence.

The source review confirms no core answer-generation operation, no globally byte/token-bounded context response, and no query-wide immutable snapshot guarantee on the writer-borrowing path. Verified evidence is a separate primitive with explicit output and source-acquisition limits. No benchmark, native SDK build, model load, index mutation or release qualification was performed for this reconciliation.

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

## Verification and measurement

- `cargo fmt --all --check`: passed after the final source/doc pass. `git diff --check`: passed.
- `cargo test --offline -p zg-engine --lib`: blocked before compilation by missing local `libzvec_c_api`; SDK download/source clone failed because network DNS is unavailable. No native SDK was built or substituted.
- `DOCS_RS=1 cargo check --offline -p zg-engine --all-targets`: blocked in the pinned `llama-cpp-sys-2` build script when it tried to write its runtime cache beneath the read-only home directory. This did not establish a source compilation result.
- No benchmark was run. Performance/resource deltas are therefore **not measured**. New regression tests exist but are not reported as passing.
- The checked-in pinned SDK under `native/prebuilt` supplies ONNX Runtime only, not the exact current patched zvec stack. Older cached zvec artifacts were not used for qualification.

## Working tree and Git state

- Task branch: `codex/core-architecture-reconciliation-20261227`, based on the stated baseline.
- The repository's registered worktrees are the main path, now on the task branch, and the existing performance research worktree. No registered RAG worktree was present. The performance worktree was not edited.
- Owner changes to `AGENTS.md` and untracked `AGENTS.md.bak` were preserved. The current short guidance received a concise authority/risk section; the backup remains untracked and unchanged.
- Initial temporary-worktree removal detached its Git metadata but left a non-empty unregistered directory at `/tmp/zvec-grep-core-architecture-reconciliation`. It was not cleaned because it contained `target`/Serena state whose ownership was uncertain.
- Commit hashes and final branch/worktree status are recorded in the mission completion report after commits.

## RAG readiness

The core now presents a clearer retrieval/evidence boundary and no longer carries production selector experiments. It is ready for foundational agent-facing evidence work, but not for a claim of globally budgeted context or immutable query snapshots on the updating view. The external agent retains reasoning, query reformulation, investigation loops and generation. No graph, generation runtime or backend migration is required to begin that work.
