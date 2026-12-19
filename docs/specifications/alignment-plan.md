# Architecture Knowledge & Debt Reconciliation

Status: active reconciliation ledger (2026-12-19, updated after owner review). It records concrete deviations from [`ARCHITECTURE.md`](../../ARCHITECTURE.md), the implementation order, and what must not be "fixed" merely for a static-analysis score. No implementation alignment has started.

Inputs: [`docs/refactor/architecture-discovery-20261219.md`](../refactor/architecture-discovery-20261219.md), reset/qualification evidence, current source/tests, and `deslop-please` default run at checkpoint `1d9b0b93` (receipt: `/home/masis/.cache/zvec-grep/architecture-reset-20261219/receipts/deslop-default.log`, SHA-256 `2705c994ebc4dcd01e7faa26173b84c35e2d8e64d81d4b70874fd14e96dcd862`; baseline 51 findings: 16 module-cycle, 11 field-leak, 9 wide-directory, 5 tangle, 5 shallow-module, 5 long-file). Diagnostic counts are inputs, not acceptance gates.

## 1. Knowledge provenance and authority

Three groups are kept distinct by location and authority (see [`docs/README.md`](../README.md)):

1. **Canonical specifications — current normative contract.** Root `PRODUCT.md`, `ARCHITECTURE.md`, `ENGINEERING.md`, `docs/specifications/`, and product-wide `docs/decisions/`. They inherit and cite project knowledge; they do not replace its rationale/evidence.
2. **Project knowledge — our accumulated engineering knowledge.** Design/research/benchmark/decision records from developing ZVEC-GREP: `docs/rag/`, `docs/refactor/` (including this discovery/ledger), `docs/release/`, `docs/archive/v1/`, `docs/archive/workspace-history/`, dated reports under `docs/`, `research/`, project benchmark suites/evidence under `benchmarks/` (e.g. `harness-v2`, `rag-impact`, `retrieval-evidence`, `recover-rag-evidence`, `discovery-selection`), and relevant native/native-audit reports. These are **not automatically obsolete/historical**. Validity depends on content, current source/tests, and established decisions; some proposals/status/paths are dated or superseded, while design constraints, rejected approaches, benchmark evidence, and recovery rationale remain valuable and are cited by canonical specs.
3. **Upstream documentation — inherited original-repository/dependency material.** Original TypeScript product docs/code archive (`docs/archive/typescript-legacy/`), upstream benchmark suites/docs introduced before the project fork (`benchmarks/README*.md`, `shared`, `browse-comp-plus`, `swe-qa-bench`, `zg-retrieval`), upstream dependency docs (e.g. vendored `crates/zvec-rust/README*`), and inherited/upstream portions of mixed root docs/README. These stay available for provenance/API/tool facts but do not define current ZVEC-GREP architecture or product authority. Mixed documents must label their applicable/current project portions versus inherited upstream context where edited.

Canonical product-wide ADRs are under [`docs/decisions/`](../decisions/README.md). RAG ADRs under `docs/rag/adr/` are **project knowledge/design evidence** for RAG research, not obsolete and not product-wide authority; current specs cite them for constraints/rationale where applicable.

The prior knowledge checkpoint (`15d630f9`) and this correction replace blanket "historical/obsolete" labeling with content/evidence-based validity and preserve upstream/project provenance.

## 2. TO-BE corrections and ownership boundaries

Implement later in reviewable slices while preserving public contracts/persisted formats/ranking/embedding defaults/native/recovery behavior. No new abstraction/crate/common module merely to satisfy tooling.

### A. Dependency rules (crate vs architectural vs internal)
- **Crate compile dependency:** remove `zg-transport-mcp → zg-cli`. Relocate shared query/path/search-format/option helpers to the engine/domain owner that defines their semantics; leave CLI-only parsing/rendering in `zg-cli`. Keep protocol/MCP/public boundary DTOs only where a real cross-process/schema contract exists; do not add a "common" crate or duplicate DTO conversion layer. Leaf/native/observability/model-helper crates stay engine-independent.
- **Architectural dependency:** remove reverse calls from lower domain/storage/models/extraction/pipelines into API orchestration or transport/policy layers, and remove orchestration/policy/ownership cycles (authorization/config/models/query/indexing, CLI plan/refresh/args, normalize/render/diagnostics, installer, MCP). Assign each policy/lock/decision to one owner and pass owning contracts downward.
- **Internal module coupling/cycles:** do not treat every module cycle as forbidden. Shared data-type/import cycles and mutually recursive pure helpers may remain when they express one real domain model; move shared data to its lower owner rather than create mirrors. Fix cycles only when they invert policy/orchestration/ownership or hide state/lifecycles/exports. API modules are boundary contracts, not dependency hubs; API contracts are distinct from orchestration.

### B. Resource ownership (do not over-merge)
- Establish/retain one engine-mediated writer admission/ownership path for indexing and query-triggered refresh. Preserve the existing `WriterContexts` registry + `WriterSession` (storage/models/workspace/home lock) and `WriterLease` borrowing used by indexed search, with retirement waiting for borrowers before close/publication. That shared session coordination is intentional; remove it only if a concrete redundancy is proven while preserving lock/model lifetimes and publication barriers.
- Preserve separate resources/owners unless proven redundant: workspace identity/layout vs writer admission; OS write-intent/workspace/read-cache locks vs store-state locks; native storage handles vs reader-cache handles; `ReadSessionCache`/`ReadSessionLease` per-query/generation leases (idle timeout/reap); model runtime manager/leases/caches (engine-instance scope, keyed by credential fingerprint/endpoint/device/limit, counted leases, active embedding admission); artifact download locks vs workspace locks; config/auth lock/store; daemon runtime registry and scheduler jobs; durable `optimize.pending`/generation debt; observability leaf redaction.
- Do not merge all locks/sessions/caches or delete a cache/lease/watchdog because it looks like duplicate state. Prove duplicate scope/ownership/visibility and equivalent failure/cleanup semantics first. "One writer owner" is serialization policy, not one global object.

### C. Persistence/publication/recovery alignment
- Canonical specs now distinguish:
  - **Full/fresh build/rebuild:** staged in `temp/` with durable `BuildRecord`/staged manifest, rebuild P2 releases workspace/read-cache reservation while keeping writer intent/verified old-generation readers, publication reacquires barrier, swaps active→backup/staged→active, atomic `manifest.json` commit; failure/crash recovery preserves prior published index when validation proves it, ambiguous backup/manifest fails closed.
  - **Incremental refresh:** exclusive workspace/read-cache admission, active index mutated in place in bounded writes, close/flush before manifest update; failure/cancel can leave partial native WAL/rows recovered/converged on next open/refresh; no full-generation rollback/atomic publication claim.
  - **Maintenance:** exclusive workspace admission, no scan/model work, fragment optimize outside store state lock vs scalar/dir/entity/file under lock scope, durable `optimize.pending` + generation guard, daemon quiet/active-job gates; M3-B outside-lock scalar maintenance remains blocked.
  - **Readers:** admission + published manifest/generation lease/open; cache closes handles before residency lock; barriers drain readers/cache before incompatible writer/publication. Not blanket MVCC snapshots.
  - **Recovery:** OS advisory locks on persistent paths are released on process death (no stale lock-file deletion); build publication recovery, native WAL recovery, optional sidecar reconciliation are separate mechanisms.
- Any refactor that consolidates indexing/indexed_search writer-state or removes planning/recovery checks must preserve these path-specific guarantees. Do not extend rebuild guarantees to incremental paths or design a generic atomic snapshot layer absent owner approval.

### D. Extraction, retrieval, native, models, interfaces
- Extraction/code-outline: keep one production code-outline frontend, source-addressable deterministic bounded extraction/fallback, per-file failure containment; no experimental parser decomposition in product; preserve streaming density detection/source parsing ownership and avoid duplicate parsers/full-file materialization.
- Retrieval/ranking/context/RAG: keep central shared rule ranking/evidence path; avoid duplicate selector/reranker/renderer layers, per-surface rankers, redundant candidate copies/unconditional traces; preserve shared tokenizer/normalization, deterministic admission budgets, no guessed anchors, whole-fragment/coverage/truncation semantics. See `docs/rag/adr/` and `docs/rag/SELECTOR-BOTTLENECK-AUDIT-20261201.md`/`RESULTS-SUMMARY-20261129.md` as project knowledge.
- Indexing/storage/models: preserve micro-batch streaming fresh builds, verified M2 vector/content-addressed reuse, FP16 scratch reuse, lazy model runtime sharing/leases/batched admission, sidecar optional/settled pre/post capture, whole-tree plan reuse. Do not reintroduce whole-corpus memory buffers, per-row commits/allocations, unconditional re-embedding, duplicate caches, or remove read handle/writer session caching without evidence.
- Native: preserve pinned zvec 0.8.1 patch stack categories (WAL/recovery/fresh-staging/bulk/FTS/HNSW/Flat correctness/test-skip), fragment/scalar lock split, fault/tombstone/publication ordering, bounded native memory/reuse; no Flat/graph promotion or blocked outside-lock scalar maintenance.
- Interfaces/daemon: engine locks remain cross-process writer truth; daemon scheduler lanes/dedupe/watcher coalescing and job terminal-state consistency are distinct from index locks (`docs/execution-model-20261210.md`, `docs/daemon-job-state-20261210.md`), preserve bounded job/runtime state and installer idempotence. Fix cycles/tangles by owner relocation; do not duplicate CLI logic in MCP or add wrappers for every `Workspace`/`ScanRules` field.

### E. Workspace/config/authorization
- Keep fixed `.zvec-grep` layout, manifest source-root/version/generation validation, non-migrating explicit rebuild escape hatch, config precedence, separate authorization store/lock, credential redaction/fingerprinting. Encapsulate `Workspace::layout`/index/`ScanRules` field access only where callers are reaching through ownership boundaries; keep genuinely data-only request/config/evidence structs intact, no getter/field-wrapper churn.

## 3. `deslop-please` finding disposition rules

Do not suppress findings or reshape files only for the score. Status remains pending until implementation alignment is authorized.

| Category (baseline count) | Required treatment | Intentionally retain when |
|---|---|---|
| Module cycle (16) | Break reverse architectural/policy/orchestration/ownership cycles per sections A–D; move shared logic/data to owner. Prioritize engine/query/indexing/models API and MCP→CLI. | Data-only shared type imports/mutual pure helpers organized in one domain module; document the edge. Do not add mirror DTOs/common modules or export internals solely for the graph. |
| Field leak (11) | Encapsulate state mutation/layout/index access behind workspace/session/store operations where callers should not inspect internals. | Genuine options/request/evidence/config data structs and read-only state fields that are the type's contract; don't replace fields with getter wrappers. |
| Wide directory (9) | Consider consolidation only when modules duplicate/misplace ownership or are pass-through wrappers. | Cohesive modules can remain broad; do not split/move files for thresholds. |
| Tangle (5) | Clarify single orchestration owner/data contract; remove bidirectional policy calls. | Shared types/test wiring may need a lower owner/data edge; resolve structurally, not via extra adapter layers. |
| Shallow module (5) | Merge/delete forwarding-only modules or move logic to behavior owner. | Real FFI/protocol/schema/CLI/transport boundary may be thin but carries an external contract. |
| Long file (5; mostly tests) | Extract scenario/helpers only when touched work benefits maintainability. | Large scenario-organized tests are acceptable; no mechanical splitting. |

## 4. Sequencing and verification guardrails

1. No implementation starts from this ledger until separately authorized. When authorized, land dependency/ownership fixes in reviewable slices preserving contracts, then validate path-specific persistence/recovery and resource behavior.
2. Run targeted tests during slices; comprehensive `bash scripts/check.sh` and required native/model qualification at completion; rerun `deslop-please` after structural moves and classify resolved/retained findings with rationale.
3. Update canonical subsystem/contract/ADR specs when ownership/behavior changes; preserve project knowledge/evidence and upstream provenance (no blanket deletion or parallel copies).
4. Do not alter ranking, embedding defaults, index/persisted formats, native patches/behavior, or recovery guarantees as a refactor side effect. Any intentional contract change needs a separate decision and unsupported/unverified gaps must be reported.
