# Architecture Knowledge & Debt Reconciliation

Status: historical reconciliation ledger (2026-12-19, updated at implementation alignment closure 2026-12-20). The root-three-document authority list in section 1 is the as-of-2026-12-19 checkpoint; the current five-overview map is [`docs/README.md`](../README.md). This ledger still records the reset-era alignment evidence and is not a current release/performance qualification. It records concrete deviations from [`ARCHITECTURE.md`](../../ARCHITECTURE.md), implementation slices, and what must not be "fixed" merely for a static-analysis score. Implementation alignment is complete at code checkpoint `44cb67fb67abfade47f83b760c4f488a532f67ee` and merged fast-forward into `main` at `3e2fb92f9a287392cb84dda1b021c73bb315f05a`; qualification receipt `scripts/check.sh` (`alignment-check-sh-clean.log`) verified SHA-256 `49e8b1e69fd6e9b97b28d393182848cca96691757eb69483e4454cd1133c445d`. Retained findings are documented below.

Inputs: [`docs/refactor/architecture-discovery-20261219.md`](../refactor/architecture-discovery-20261219.md), reset/qualification evidence, current source/tests, and `deslop-please` default run at checkpoint `1d9b0b93` (receipt: `/home/masis/.cache/zvec-grep/architecture-reset-20261219/receipts/deslop-default.log`, SHA-256 `2705c994ebc4dcd01e7faa26173b84c35e2d8e64d81d4b70874fd14e96dcd862`; baseline 51 findings: 16 module-cycle, 11 field-leak, 9 wide-directory, 5 tangle, 5 shallow-module, 5 long-file). Diagnostic counts are inputs, not acceptance gates.

## 1. Knowledge provenance and authority

Three groups are kept distinct by location and authority (see [`docs/README.md`](../README.md)):

1. **Canonical specifications — current normative contract.** Root `PRODUCT.md`, `ARCHITECTURE.md`, `ENGINEERING.md`, `docs/specifications/`, and product-wide `docs/decisions/`. They inherit and cite project knowledge; they do not replace its rationale/evidence.
2. **Project knowledge — our accumulated engineering knowledge.** Design/research/benchmark/decision records from developing ZVEC-GREP: `docs/rag/`, `docs/refactor/` (including this discovery/ledger), `docs/release/`, `docs/archive/v1/`, `docs/archive/workspace-history/`, dated reports under `docs/`, `research/`, project benchmark suites/evidence under `benchmarks/` (e.g. `harness-v2`, `rag-impact`, `retrieval-evidence`, `recover-rag-evidence`, `discovery-selection`), and relevant native/native-audit reports. These are **not automatically obsolete/historical**. Validity depends on content, current source/tests, and established decisions; some proposals/status/paths are dated or superseded, while design constraints, rejected approaches, benchmark evidence, and recovery rationale remain valuable and are cited by canonical specs.
3. **Upstream documentation — inherited original-repository/dependency material.** Original TypeScript product docs/code archive (`docs/archive/typescript-legacy/`), upstream benchmark suites/docs introduced before the project fork (`benchmarks/README*.md`, `shared`, `browse-comp-plus`, `swe-qa-bench`, `zg-retrieval`), upstream dependency docs (e.g. vendored `crates/zvec-rust/README*`), and inherited/upstream portions of mixed root docs/README. These stay available for provenance/API/tool facts but do not define current ZVEC-GREP architecture or product authority. Mixed documents must label their applicable/current project portions versus inherited upstream context where edited.

Canonical product-wide ADRs are under [`docs/decisions/`](../decisions/README.md). RAG ADRs under `docs/rag/adr/` are **project knowledge/design evidence** for RAG research, not obsolete and not product-wide authority; current specs cite them for constraints/rationale where applicable.

The prior knowledge checkpoint (`15d630f9`) and this correction replace blanket "historical/obsolete" labeling with content/evidence-based validity and preserve upstream/project provenance.

## 2. Ownership boundaries and retained rules

Boundary corrections are implemented in reviewable slices while preserving public contracts/persisted formats/ranking/embedding defaults/native/recovery behavior. Future changes follow the same rules; add no abstraction/crate/common module merely to satisfy tooling.

### A. Dependency rules (crate vs architectural vs internal)
- **Crate compile dependency:** `zg-transport-mcp` must not depend on `zg-cli`. Shared query/path/search-format/option helpers belong to the engine/domain owner that defines their semantics; CLI-only parsing/rendering stays in `zg-cli`. Keep protocol/MCP/public boundary DTOs only where a real cross-process/schema contract exists; do not add a "common" crate or duplicate DTO conversion layer. Leaf/native/observability/model-helper crates stay engine-independent.
- **Architectural dependency:** remove reverse calls from lower domain/storage/models/extraction/pipelines into API orchestration or transport/policy layers, and remove orchestration/policy/ownership cycles (authorization/config/models/query/indexing, CLI plan/refresh/args, normalize/render/diagnostics, installer, MCP). Assign each policy/lock/decision to one owner and pass owning contracts downward.
- **Internal module coupling/cycles:** do not treat every module cycle as forbidden. Shared data-type/import cycles and mutually recursive pure helpers may remain when they express one real domain model; move shared data to its lower owner rather than create mirrors. Fix cycles only when they invert policy/orchestration/ownership or hide state/lifecycles/exports. API modules are boundary contracts, not dependency hubs; API contracts are distinct from orchestration.

### B. Resource ownership (do not over-merge)
- Establish/retain one engine-mediated writer admission/ownership path for indexing and query-triggered refresh. Preserve the existing `WriterContexts` registry + `WriterSession` (storage/models/workspace/home lock) and `WriterLease` borrowing used by indexed search, with retirement waiting for borrowers before close/publication. That shared session coordination is intentional; remove it only if a concrete redundancy is proven while preserving lock/model lifetimes and publication barriers.
- Preserve separate resources/owners unless proven redundant: workspace identity/layout vs writer admission; OS write-intent/workspace/read-cache locks vs store-state locks; native storage handles vs reader-cache handles; `ReadSessionCache`/`ReadSessionLease` per-query/generation leases (idle timeout/reap); model runtime manager/leases/caches (engine-instance scope, keyed by credential fingerprint/endpoint/device/limit, counted leases, active embedding admission); artifact download locks vs workspace locks; config/auth lock/store; daemon runtime registry and scheduler jobs; durable `optimize.pending`/generation debt; observability leaf redaction.
- Do not merge all locks/sessions/caches or delete a cache/lease/watchdog because it looks like duplicate state. Prove duplicate scope/ownership/visibility and equivalent failure/cleanup semantics first. "One writer owner" is serialization policy, not one global object.

### C. Persistence/publication/recovery alignment
- Canonical specs now distinguish:
  - **Full/fresh build/rebuild:** staged in `temp/` with durable `BuildRecord`/staged manifest, rebuild P2 releases workspace/read-cache reservation while keeping writer intent/verified old-generation readers, publication reacquires barrier, swaps active→backup/staged→active, atomic `manifest.json` commit; failure/crash recovery preserves prior published index when validation proves it, ambiguous backup/manifest fails closed.
  - **Incremental refresh:** exclusive writer intent and mutation admission, active index mutated in place in bounded writes, normal read sessions drained, then close/flush before manifest update. Eligible `Off`/`Background` indexed context queries may borrow the writer and have no query-wide snapshot guarantee; failure/cancel can leave partial native WAL/rows recovered/converged on next open/refresh; no full-generation rollback/atomic publication claim.
  - **Maintenance:** exclusive workspace admission, no scan/model work, fragment optimize outside store state lock vs scalar/dir/entity/file under lock scope, durable `optimize.pending` + generation guard, daemon quiet/active-job gates; M3-B outside-lock scalar maintenance remains blocked.
  - **Readers:** normal admission uses the published manifest/generation lease; eligible writer borrowing is separately identified as `updating`. Cache handles close before residency lock release, and writer retirement drains borrowed queries. Neither path is a universal MVCC snapshot guarantee.
  - **Recovery:** OS advisory locks on persistent paths are released on process death (no stale lock-file deletion); build publication recovery, native WAL recovery, optional sidecar reconciliation are separate mechanisms.
- Any refactor that consolidates indexing/indexed_search writer-state or removes planning/recovery checks must preserve these path-specific guarantees. Do not extend rebuild guarantees to incremental paths or design a generic atomic snapshot layer absent owner approval.

### D. Extraction, retrieval, native, models, interfaces
- RAG **TARGET** gap ([retrieval spec](subsystems/retrieval-context-rag.md)). Proactive relationship-aware acquisition, globally bounded context delivery and agent-facing follow-up with revalidation remain open. Existing retrieval and evidence primitives establish only the CURRENT behavior below.
- Extraction/code-outline: keep one production code-outline frontend, source-addressable deterministic bounded extraction/fallback, per-file failure containment; no experimental parser decomposition in product; preserve streaming density detection/source parsing ownership and avoid duplicate parsers/full-file materialization.
- Retrieval/context/evidence: keep one entity-level production ranker and one deterministic context ordering policy. Discovery rows are lazy and no `ZVEC_RAG_*` environment override changes production semantics. Context has per-group limits and global ordering, not a global content budget; verified evidence has separate bounded acquisition and output budgets. Historical RAG selectors remain research evidence, not current production constraints. See the subsystem spec and `docs/rag/` project knowledge.
- Indexing/storage/models: preserve micro-batch streaming fresh builds, verified M2 vector/content-addressed reuse, FP16 scratch reuse, lazy model runtime sharing/leases/batched admission, sidecar optional/settled pre/post capture, whole-tree plan reuse. Do not reintroduce whole-corpus memory buffers, per-row commits/allocations, unconditional re-embedding, duplicate caches, or remove read handle/writer session caching without evidence. Borrow active-writer query access through the owning `WorkspaceIndexService`/`WriterLease` surface; keep `WriterRegistration`/`WriterSession` internals private and avoid getter-chain exposure.
- Native: preserve pinned zvec 0.8.1 patch stack categories (WAL/recovery/fresh-staging/bulk/FTS/HNSW/Flat correctness/test-skip), fragment/scalar lock split, fault/tombstone/publication ordering, bounded native memory/reuse; Flat default for new vector collections with HNSW readable/optional and graph optional/experimental (ADR 0010); no blocked outside-lock scalar maintenance.
- Interfaces/daemon: engine locks remain cross-process writer truth; daemon scheduler lanes/dedupe/watcher coalescing and job terminal-state consistency are distinct from index locks (`docs/execution-model-20261210.md`, `docs/daemon-job-state-20261210.md`), preserve bounded job/runtime state and installer idempotence. Fix cycles/tangles by owner relocation; do not duplicate CLI logic in MCP or add wrappers for every `Workspace`/`ScanRules` field.

### E. Workspace/config/authorization
- Keep fixed `.zvec-grep` layout, manifest source-root/version/generation validation, non-migrating explicit rebuild escape hatch, config precedence, separate authorization store/lock, credential redaction/fingerprinting. Encapsulate `Workspace::layout`/index/`ScanRules` field access only where callers are reaching through ownership boundaries; keep genuinely data-only request/config/evidence structs intact, no getter/field-wrapper churn.

## 3. `deslop-please` finding disposition rules

Do not suppress findings or reshape files only for the score. Final checkpoint counts are shown as baseline → final; diagnostics are inputs, not acceptance gates.

| Category (baseline → final) | Required treatment | Intentionally retain when |
|---|---|---|
| Module cycle (16 → 0) | Break reverse architectural/policy/orchestration/ownership cycles per sections A–D; move shared logic/data to owner. Prioritize engine/query/indexing/models API and MCP→CLI. | Data-only shared type imports/mutual pure helpers organized in one domain module; document the edge. Do not add mirror DTOs/common modules or export internals solely for the graph. |
| Field leak (11 → 11) | Encapsulate state mutation/layout/index access behind workspace/session/store operations where callers should not inspect internals. | Genuine options/request/evidence/config data structs and read-only state fields that are the type's contract; don't replace fields with getter wrappers. |
| Wide directory (9 → 9) | Consider consolidation only when modules duplicate/misplace ownership or are pass-through wrappers. | Cohesive modules can remain broad; do not split/move files for thresholds. |
| Tangle (5 → 5) | Clarify single orchestration owner/data contract; remove bidirectional policy calls. | Shared types/test wiring may need a lower owner/data edge; resolve structurally, not via extra adapter layers. |
| Shallow module (5 → 7) | Merge/delete forwarding-only modules or move logic to behavior owner. | Real FFI/protocol/schema/CLI/transport boundary may be thin but carries an external contract. |
| Long file (5 → 5; mostly tests) | Extract scenario/helpers only when touched work benefits maintainability. | Large scenario-organized tests are acceptable; no mechanical splitting. |

## 4. Sequencing and verification guardrails

1. Implementation proceeds only under separate authorization, landing dependency/ownership fixes in reviewable slices preserving contracts, then validating path-specific persistence/recovery and resource behavior.
2. Run targeted tests during slices; comprehensive `bash scripts/check.sh` and required native/model qualification at completion; rerun `deslop-please` after structural moves and classify resolved/retained findings with rationale.
3. Update canonical subsystem/contract/ADR specs when ownership/behavior changes; preserve project knowledge/evidence and upstream provenance (no blanket deletion or parallel copies).
4. Do not alter ranking, embedding defaults, index/persisted formats, native patches/behavior, or recovery guarantees as a refactor side effect. Any intentional contract change needs a separate decision and unsupported/unverified gaps must be reported.

## 5. Implementation alignment checkpoint (2026-12-19)

Completed reviewable slices from reset checkpoint `1d9b0b93`:

- `7e6104aa` indexing orchestration/execution contracts and scan integration;
- `760ea69c` retrieval, extraction and authorization dependency direction;
- `94df58e3` domain-owned text range coordinate utilities;
- `bb0858d6` workspace file-lock primitives, admission and read sessions;
- `6e795500` daemon runtime activity state and watcher shutdown ownership;
- `3f57d30f` CLI error contracts, diagnostics rendering and installer helpers;
- `fca3c563` MCP input contracts, output helpers and provider conversion;
- `677f7fa6` benchmark response route validation;
- `44cb67fb67abfade47f83b760c4f488a532f67ee` MCP CLI-decoupling through engine-owned shared path/rg-option/FTS-only/canonical presentation helpers, plus `RgGlob` ownership cycle removal.

Final disposition: `deslop-please` reports 37 findings (baseline 51): 0 module-cycle (baseline 16), 5 tangle, 11 field-leak, 7 shallow-module, 9 wide-directory, 5 long-file. The additional shallow-module readings are cohesive boundary/leaf surfaces (`zg_cli::render` CLI diagnostic/warning facade and `zg_engine::domain` contract module) rather than misplaced ownership; retained findings do not justify mechanical splitting, getter wrappers or extra common/DTO layers. Path-specific persistence/recovery and native invariants are preserved; native/model qualification was not rerun because no native patch, model, storage/ranking or persisted-format change was made. Comprehensive `scripts/check.sh` result is recorded in the task receipt for this checkpoint.


## Milestone closure (2026-12-20)

- `architecture-reset-20261219` was fast-forward merged into `main` at `3e2fb92f9a287392cb84dda1b021c73bb315f05a` from pre-reset `main` `05ca52797a905092e8f186b86e5477a66624ba94`; commit history and all research/worktree assets were preserved.
- Final qualification receipt: `/home/masis/.cache/zvec-grep/architecture-reset-20261219/receipts/alignment-check-sh-clean.log`, SHA-256 `49e8b1e69fd6e9b97b28d393182848cca96691757eb69483e4454cd1133c445d`.
- Post-merge E2E baseline: [../post-reset-e2e-baseline-20261219.md](../post-reset-e2e-baseline-20261219.md). The single HIS_EMR fresh-index pass recorded 62.31 s wall, 1,860,804 kB max RSS, 287,717 entities, and **10 failed/10 pending files** (`validate: duplicate entity id`, code-outline integration already present at pre-reset `05ca5279`). This is a documented correctness limitation requiring owner decision before claiming a clean all-files baseline; it does not reopen the structural alignment ledger.
