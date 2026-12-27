# Subsystem: Retrieval, Ranking, Context, and RAG

Sources of truth: PRODUCT.md, ARCHITECTURE.md, and ENGINEERING.md. Existing public behavior is implemented by the `zg-engine` indexed-search pipeline/service, ranking/fusion/features, symbol search, context assembly and verified-evidence API. The development branch now has a crate-private adaptive retrieval pipeline backed by these capabilities; it is not exposed through public Rust, MCP, daemon or CLI contracts. The core still provides no answer generation.

## Purpose

Execute the independent direct-lexical and indexed retrieval paths, combine indexed routes deterministically, return addressable context candidates and verify explicitly requested source evidence. Callers own task orchestration, semantic judgment, answers and actions.

## RAG target and current boundary

**TARGET** under [PRODUCT §3.4](../../../PRODUCT.md#34-rag), informed by [RAG-PRODUCT C1–C6](../../rag/RAG-PRODUCT.md) and sequenced by the [roadmap](../../rag/RAG-ROADMAP.md).

- The engine orchestrates discovery, bounded acquisition of complementary evidence through supported structure and relationships, and coherent context delivery. It preserves scope, original locators, provider authority and uncertainty. An occurrence alone cannot establish a binding or runtime effect.
- Both initial context and caller-directed expansion, refinement and verification must be useful. Account for actual delivered spans, gaps, freshness, truncation and work within the declared budget scope. Recheck identity on reuse. Keep domain-specific facts with extraction and preserve independent direct search.
- Integrated behavior, global delivery limits and agent-facing evidence interaction require reviewed interface and compatibility decisions. The owner accepted the [hybrid direction](../../rag/RAG-ARCHITECTURE-PROPOSAL.md). The [pipeline specification](../../rag/RAG-TECHNICAL-SPEC.md) defines the implementation handoff for this TARGET. Its trial policies and thresholds do not change CURRENT contracts.

**CURRENT CORE.** The following sections describe the existing public paths and their constraints. Public context search and evidence assembly remain separate operations; the private RAG implementation is tracked by the roadmap and does not change these current contracts.

## Responsibilities

- **Direct lexical path:** execute source text/regex search independently of the index/models; apply scan/file-type filters, truncation, and deterministic result shaping.
- **Indexed query planning/execution:** validate query options, check index freshness/capability, open read session(s), run selected lexical/full-text and semantic/vector routes, and apply filters/limits.
- **Ranking/fusion:** merge route evidence with documented rank/score adjustments (reciprocal-rank style fusion, lexical/structural/path features where contractually applied), stable tie-breaking, deduplication, and previews/evidence coordinates.
- **Structural search:** answer symbol/outline declarations from persisted structural metadata under the same session/contracts; handle exact name/scope/type filters and unsupported metadata gaps.
- **Context results:** deduplicate per-group hits and order them globally with primary-group coverage priority. `ContextOptions.limit` applies to each query group; this policy does not enforce a global item, byte or token budget.
- **Verified evidence:** re-read requested source files, verify whole-file hashes and exact ranges, and return bounded content with explicit gaps. Acquisition is capped at 256 requests, 64 source files and a 64 MiB source-byte budget per operation.
- **Freshness integration:** request/await refresh through the shared indexing writer-session owner when policy requires; return stale/missing state explicitly when not refreshed.

## Non-responsibilities

- Does not own file extraction/storage layout/publication (indexing/extraction/storage own them), artifact/runtime management (models handle execution), or CLI/MCP/daemon schemas/rendering.
- Does not mutate index state directly outside the shared writer-session path.
- Does not perform implicit model substitutions, silent full rebuilds, or ranking changes based on transport.
- Does not upload workspace content beyond explicitly authorized model/remote calls.

## Dependencies and ownership

- Depends on: indexed storage sessions, domain evidence/source-range types, query features, query-embedding runtimes, and workspace/config/auth resolution.
- Owned by indexed-search pipeline modules. Ranking/fusion should be pure over inputs/features to avoid cycles with API/service modules; orchestration calls storage/models in one direction.
- No dependency on CLI/daemon/MCP. Transport surfaces call the same typed engine methods.

## Data flow and algorithms

### Direct lexical

Request/options → root/scan filter → direct search primitive → typed match records (path, location, line/preview, truncation) → caller renderer. No read/write index lock and no model initialization.

### Indexed query

1. Validate/normalize query and limits; resolve workspace/effective config; determine selected routes from request intent/capabilities.
2. Check freshness and compatibility. If refresh is required by policy, invoke coordinated indexing and await result; cancellation propagates. Incompatible/stale state is an explicit typed error/status.
3. Use an admitted published reader, or the active writer-borrowing path allowed by refresh policy. Execute routes with bounded candidate depth:
   - lexical/FTS route ranks matching entities/fragments;
   - semantic route embeds the query with the configured verified model and queries vectors; capability/model errors are explicit;
   - structural route filters persisted symbol metadata.
4. Fuse/rank candidates using deterministic documented scoring: route fusion (rank-based) plus contract-approved lexical/structural/path adjustments; maintain stable tie-breaks and evidence identity.
5. Apply deduplication/grouping/filters and produce bounded result items with coordinates, scores/ranks, freshness/index identity, and gaps/truncation metadata.

### Context and verified evidence

Context results preserve per-group search rows and a deduplicated global list. The global selector marks at most six coverage-priority rows before appending remaining deduplicated candidates in deterministic global rank order; this is ordering, not a global delivery budget. Group rows and global rows both contain `ContextItem` content for API compatibility.

The separate evidence API validates source hash and range before returning snippets. `EvidenceBudget` bounds returned items and snippet bytes. Fixed acquisition caps bound request count, unique source files and bytes read; cap hits return typed gaps. The core does not generate answers or orchestrate agent loops.

## Invariants

- **Path separation:** direct lexical search never requires/loads the index or model runtime; indexed retrieval never silently degrades a requested semantic route into lexical results without explicit contract signaling.
- **Determinism:** equivalent request + workspace snapshot + config yields stable result order/scores/evidence; no hash-order or timing-dependent ranking.
- **Evidence fidelity:** result paths/ranges/symbols refer to real source; stale/deleted gaps are reported explicitly. Preview/truncation never changes evidence coordinates.
- **Read-view accuracy:** full/rebuild readers use an admitted published generation. Incremental `Off`/`Background` reads may borrow the active writer's storage; this reports `updating` and does not promise a query-wide immutable snapshot. `Wait` runs/awaits refresh and then reads through normal reader admission. Handle lifetime and workspace admission remain protected.
- **Bounded work:** recall depth and per-group limits are bounded. Verified evidence has output and acquisition caps. Context result content is not globally byte/token bounded in the current API.
- **Single ranking policy:** all transports use the same engine ranking/context behavior; transport-specific formatting only renders/normalizes output.

## Failure semantics

- Invalid query/filter/limit → typed invalid-argument error before work.
- Missing/stale/incompatible index → typed indexed-unavailable/rebuild/stale result according to policy; direct lexical remains available.
- Missing/unauthorized/unavailable model or runtime for a semantic route → typed capability/authorization error; no silent model fallback. Generation is outside the core API.
- Partial index gaps (some files failed/skipped) → results include gap/freshness metadata where contractual; never claim exhaustive coverage.
- Verified-evidence budget exhaustion → explicit gaps; deterministic partial output. Context ranking itself does not currently enforce a global content budget.
- Cancellation → stop route/model/context work at safe checkpoints; release the active reader or writer lease and model leases.

## Design constraints and preserved simplifications

- One central shared rule-ranking policy (normalized RRF + bounded documented symbol/definition/path/file-diversity terms) is used by direct/server/MCP and replay/ablation tests; do not introduce per-surface rankers or a parallel selection/rerender layer. Ranking loads bounded recalled entity metadata/content; trace/explanation strings are built only when requested, and ranking never scans source to widen recall.
- Keep one entity-level rank policy and one production context-ordering policy. Research selectors, fragment-flow ranking and environment-controlled RAG variants were removed from the engine; their historical evidence remains under `docs/rag/`.
- Preserve source-addressable ranges, source hashes when available, deterministic rank tie-breaking, and explicit evidence gaps. A future global context budget or group-reference response requires a versioned API/transport decision; do not imply those guarantees in current output.
- Keep direct lexical and indexed paths separate; do not fold lexical search through model/index startup or add a shared route framework/duplicate DTO conversion layer.

## Verification requirements

- Ranking/fusion regression fixtures with frozen inputs/index state; deterministic tie-break/dedup/filter tests; semantic-vs-lexical route selection and explicit unavailable-capability tests.
- Integration tests across CLI/MCP/daemon/engine to verify shared semantics and evidence coordinates; freshness refresh path through single writer; stale/deleted source gaps.
- Symbol search tests per supported language and scope/name/type filters; fallback/unsupported metadata behavior.
- Context tests for per-group limits, deterministic global ordering, coverage priority and source-coordinate fidelity.
- Evidence tests for request/source byte caps, output item/byte budgets, hash verification, range integrity and explicit gaps.
- Performance/resource verification for changed candidate depths, fusion, query embedding reuse, or session opening (latency/memory/call counts as relevant).
