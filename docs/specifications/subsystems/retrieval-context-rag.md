# Subsystem: Retrieval, Ranking, Context, and RAG

Sources of truth: [`PRODUCT.md`](../../../PRODUCT.md), [`ARCHITECTURE.md`](../../../ARCHITECTURE.md), [`ENGINEERING.md`](../../../ENGINEERING.md). Current implementation: `zg-engine` indexed-search pipeline/service, ranking/fusion/features, symbol search, context assembly, lexical path, and RAG orchestration modules.

## Purpose

Execute the two retrieval paths, combine indexed retrieval signals deterministically, select bounded evidence, and compose context/RAG outputs without coupling transport/rendering or storage internals into retrieval policy.

## Responsibilities

- **Direct lexical path:** execute source text/regex search independently of the index/models; apply scan/file-type filters, truncation, and deterministic result shaping.
- **Indexed query planning/execution:** validate query options, check index freshness/capability, open read session(s), run selected lexical/full-text and semantic/vector routes, and apply filters/limits.
- **Ranking/fusion:** merge route evidence with documented rank/score adjustments (reciprocal-rank style fusion, lexical/structural/path features where contractually applied), stable tie-breaking, deduplication, and previews/evidence coordinates.
- **Structural search:** answer symbol/outline declarations from persisted structural metadata under the same session/contracts; handle exact name/scope/type filters and unsupported metadata gaps.
- **Context assembly:** select and pack retrieved fragments under byte/token/count budgets, preserve whole addressable fragments where possible, report coverage/truncation/gaps.
- **RAG orchestration:** combine context assembly, optional generation/model execution, authorization/config checks, and source-evidence propagation; never create a separate retrieval/index path.
- **Freshness integration:** request/await refresh through the shared indexing writer-session owner when policy requires; return stale/missing state explicitly when not refreshed.

## Non-responsibilities

- Does not own file extraction/storage layout/publication (indexing/extraction/storage own them), artifact/runtime management (models handle execution), or CLI/MCP/daemon schemas/rendering.
- Does not mutate index state directly outside the shared writer-session path.
- Does not perform implicit model substitutions, silent full rebuilds, or ranking changes based on transport.
- Does not upload workspace content beyond explicitly authorized model/remote calls.

## Dependencies and ownership

- Depends on: index read sessions/snapshot API, domain evidence/source-range types, quick query features, models (query embedding/generation via engine runtime manager), workspace/config/auth resolution.
- Owned by indexed-search pipeline modules. Ranking/fusion should be pure over inputs/features to avoid cycles with API/service modules; orchestration calls storage/models in one direction.
- No dependency on CLI/daemon/MCP. Transport surfaces call the same typed engine methods.

## Data flow and algorithms

### Direct lexical

Request/options → root/scan filter → direct search primitive → typed match records (path, location, line/preview, truncation) → caller renderer. No read/write index lock and no model initialization.

### Indexed query

1. Validate/normalize query and limits; resolve workspace/effective config; determine selected routes from request intent/capabilities.
2. Check freshness and compatibility. If refresh is required by policy, invoke coordinated indexing and await result; cancellation propagates. Incompatible/stale state is an explicit typed error/status.
3. Open read snapshot(s). Execute selected routes with bounded candidate depth:
   - lexical/FTS route ranks matching entities/fragments;
   - semantic route embeds the query with the configured verified model and queries vectors; capability/model errors are explicit;
   - structural route filters persisted symbol metadata.
4. Fuse/rank candidates using deterministic documented scoring: route fusion (rank-based) plus contract-approved lexical/structural/path adjustments; maintain stable tie-breaks and evidence identity.
5. Apply deduplication/grouping/filters and produce bounded result items with coordinates, scores/ranks, freshness/index identity, and gaps/truncation metadata.

### Context and RAG

Context assembly consumes ranked candidates, applies coverage/relevance selection, avoids duplicate/overlapping coverage, packs under explicit budgets, and returns selected/omitted/truncated evidence with source references. RAG invokes this path, validates authorization/config for optional generation, and returns content with citations/evidence and failure/partial status; model unavailability does not fabricate an answer.

## Invariants

- **Path separation:** direct lexical search never requires/loads the index or model runtime; indexed retrieval never silently degrades a requested semantic route into lexical results without explicit contract signaling.
- **Determinism:** equivalent request + workspace snapshot + config yields stable result order/scores/evidence; no hash-order or timing-dependent ranking.
- **Evidence fidelity:** result paths/ranges/symbols refer to real source; stale/deleted gaps are reported explicitly. Preview/truncation never changes evidence coordinates.
- **Session safety:** retrieval uses immutable published snapshots; it cannot observe staging/partial writes. Refresh requests go through the single writer owner.
- **Bounded work:** candidate counts/result limits/context budgets/query vector dimensions are bounded; expensive model/network work is lazy, explicit, cancellable, and authorized.
- **Single ranking policy:** all transports use the same engine ranking/context behavior; transport-specific formatting only renders/normalizes output.

## Failure semantics

- Invalid query/filter/limit → typed invalid-argument error before work.
- Missing/stale/incompatible index → typed indexed-unavailable/rebuild/stale result according to policy; direct lexical remains available.
- Missing/unauthorized/unavailable model or runtime for a semantic/RAG request → typed capability/authorization error (or explicit partial result where contract permits); no silent model fallback.
- Partial index gaps (some files failed/skipped) → results include gap/freshness metadata where contractual; never claim exhaustive coverage.
- Budget exhaustion/truncation → explicit truncation/coverage fields; deterministic partial output, not unbounded expansion.
- Cancellation → stop route/model/context work at safe checkpoints; release snapshots/runtime leases.

## Design constraints and preserved simplifications

- One central shared rule-ranking policy (normalized RRF + bounded documented symbol/definition/path/file-diversity terms) is used by direct/server/MCP and replay/ablation tests; do not introduce per-surface rankers or a parallel selection/rerender layer. Ranking loads bounded recalled entity metadata/content; trace/explanation strings are built only when requested, and ranking never scans source to widen recall.
- Preserve single shared tokenization/normalization, deterministic sorted-prefix admission ledgers/exact counts, and no guessed anchors for ambiguous names/paths. These constraints come from project RAG design evidence (`docs/rag/adr/0003-no-new-selection-layer.md`, `0004`, `0005`, `0006`, `0007`) and benchmark/audit reports (`docs/rag/SELECTOR-BOTTLENECK-AUDIT-20261201.md`, `docs/rag/RESULTS-SUMMARY-20261129.md`).
- Preserve whole-fragment/coverage/byte-budget context selection, overlap deduplication, and deterministic truncation/gap reporting; avoid duplicate candidate copies or unconditional trace payloads. Earlier RAG selector/delivery variants remain project knowledge and opt-in tests, not automatic product defaults.
- Keep direct lexical and indexed paths separate; do not fold lexical search through model/index startup or add a shared route framework/duplicate DTO conversion layer.

## Verification requirements

- Ranking/fusion regression fixtures with frozen inputs/index state; deterministic tie-break/dedup/filter tests; semantic-vs-lexical route selection and explicit unavailable-capability tests.
- Integration tests across CLI/MCP/daemon/engine to verify shared semantics and evidence coordinates; freshness refresh path through single writer; stale/deleted source gaps.
- Symbol search tests per supported language and scope/name/type filters; fallback/unsupported metadata behavior.
- Context budget tests for whole-fragment preference, overlap/dedup, deterministic selection, truncation reporting, unicode/byte boundaries.
- RAG tests for authorization/config checks, missing model/partial failure, evidence preservation, cancellation; model-backed tests via stable fixtures or qualified smoke path.
- Performance/resource verification for changed candidate depths, fusion, query embedding reuse, or session opening (latency/memory/call counts as relevant).
