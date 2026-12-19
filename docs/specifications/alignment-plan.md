# Architecture Knowledge & Debt Reconciliation

Status: active normative reconciliation ledger (2026-12-19). It records concrete deviations from [`ARCHITECTURE.md`](../../ARCHITECTURE.md), the implementation order, and what must not be "fixed" merely for a static-analysis score. It is not a new discovery report or research plan.

Inputs: [`docs/refactor/architecture-discovery-20261219.md`](../refactor/architecture-discovery-20261219.md), reset/qualification evidence, current source/tests, and `deslop-please` default run at checkpoint `1d9b0b93` (receipt: `/home/masis/.cache/zvec-grep/architecture-reset-20261219/receipts/deslop-default.log`, SHA-256 `2705c994ebc4dcd01e7faa26173b84c35e2d8e64d81d4b70874fd14e96dcd862`; 51 findings: 16 module-cycle, 11 field-leak, 9 wide-directory, 5 tangle, 5 shallow-module, 5 long-file).

## 1. Knowledge authority reconciliation

The new root specifications are authoritative. Historical/upstream/evidence documents remain preserved for provenance, mapped below:

| Source | Status after consolidation | Conflict/treatment |
|---|---|---|
| Upstream `zvec-grep` docs/README claims | Upstream product context only | Does not define ZVEC-GREP product/architecture. Current specs + Rust source/tests govern. |
| Root `README.md` | User/operator guide, subordinate to specs | Commands/operations remain; product/architecture intent is in root specs. Where operational text conflicts with specs or current code, specs/current source govern and the README is corrected when touched. |
| `crates/zg-engine/README.md` | Crate-adjacent operational notes, subordinate | Contains stale/upstream-era specifics (e.g., old index version/language/chunk claims). Must be reconciled with root specs on next documentation pass; not authority. |
| `docs/rag/11-PRODUCT-ARCHITECTURE-SPEC.md`, `docs/rag/14-ARCHITECTURE-ALIGNMENT-AND-DECISIONS.md`, `docs/rag/README.md`, `docs/rag/adr/` | Historical RAG research/decision evidence | Superseded for product-wide authority by root specs and `docs/decisions/`. Historical RAG ADRs retained for provenance; scope note added. |
| `docs/release/` (e.g. 0.3.0-rc.2 package) | Historical release candidate evidence | Stale "RC ready"/package status does not describe current qualification/roadmap. Preserved, not normative. |
| `docs/archive/` (`typescript-legacy/`, `v1/`, workspace history), `docs/refactor/` older plans | Archived implementation/history | Evidence only; no current build/runtime instructions or authority. |
| `docs/architecture-reset-20261219.md`, dated reports | Qualified historical reset/perf receipts | Evidence of what was done/measured; not standing authority over current specs. |
| `research/`, `benchmarks/`, experiment docs, stashes/branches | Research/experiment evidence | Not product capabilities or pending mandatory work. No auto-merge into production. |
| Root `AGENTS.md`, `crates/AGENTS.md`, `docs/rag/AGENTS.md`, `research/m4-native/AGENTS.md` | Operational agent guidance scoped to their areas | Root/crate guidance may refine process; product/architecture/questions go to root specs. Research/RAG agent files govern only historical research workspaces, not current product implementation. |

Canonical product-wide decisions are under [`docs/decisions/`](../decisions/README.md). The older RAG ADRs under `docs/rag/adr/` remain research decision records, linked by scope, not merged into product-wide authority.

## 2. TO-BE corrections and ownership boundaries

Implement in reviewable slices while preserving contracts/persisted formats/ranking/embedding/native behavior. No new abstraction/crate/module theater.

### A. Cross-crate dependency and boundary
- **MCP → CLI cycle (real coupling).** `zg-transport-mcp` currently imports `zg-cli` for shared query/path/format helpers (`ParsedRgArgs`/`parse_rg_args`, `output_path`, `files_options`, `use_fts_only`, search/format normalization vocabulary). Relocate shared engine/tool semantics to their proper engine/public contract (and transport-local presentation as needed) so MCP depends on engine/protocol only; leave CLI-only parsing/rendering in `zg-cli`. Do not add a pass-through "common" crate.
- Keep protocol dependence on public engine API types only; keep leaf native/observability crates free of engine dependencies.
- Remove dead/duplicated wrappers or re-export-only modules only where they add no independent contract; verify external/public consumers before deleting exports.

### B. Engine API, authorization, config, models, pipelines (module direction)
- Break cycles among engine API orchestration, query/retrieval, config/authorization, models, and pipelines by moving shared domain/request data to the layer that owns it and the orchestration decision to one service. API modules must not be imported by lower-level pipelines/storage; lower layers expose typed internal operations/results.
- Keep authorization preflight helper surface as documented in `contracts.md`; do not spread grant/consent policy into retrieval/storage or transports.
- Consolidate model catalog/artifact/runtime ownership within model modules: callers supply model reference/options; runtime/artifact internals stay owned; ensure api/config do not reach into artifact/native details.
- Retrieval planning/ranking/session use should depend downward on domain/session contracts; avoid cycles through feature-generation helpers and API result conversion. Move policy to retrieval owner or shared domain as appropriate.

### C. Indexing, session, and writer ownership
- Establish one engine-owned workspace writer lease/session shared by explicit indexing, freshness-triggered refresh, and daemon/CLI/MCP jobs. Remove duplicated write ownership/planning/commit coordination between indexing orchestration and indexed-search refresh paths.
- Keep stage ordering/atomic publication/recovery semantics unchanged; simplify only ownership/control flow and eliminate redundant state/locks/caches. Verify crash/cancel/concurrent reader/writer behavior.
- Extraction dispatcher/adapter dependencies should point to domain/format/extraction contracts; model/storage orchestration shouldn't live in extractor modules or vice versa.

### D. CLI, installer, MCP, daemon
- Resolve module tangles/cycles in CLI plan/refresh/args, normalize/render/diagnostics, and installer/setup by assigning parsing, orchestration, rendering, IO, and policy to single owners; share concrete data types in a lower module rather than back-edges.
- Remove MCP→CLI as above; keep MCP schema/progress/consent/Session logic transport-local and engine calls direct.
- Keep daemon runtime registry/scheduler/watcher/MCP hosting dependencies one-way; avoid transport importing CLI/rendering and avoid daemon internals leaking into engine.
- Workspace state/layout/index field exposure (`Workspace::layout`, `Workspace::index`, `ScanRules` fields): replace cross-module field reaching with operations/typed data owned by workspace/scan state where it reduces coupling. Retain genuinely data-only public request/response structs and simple configuration records; do not wrap every field in a getter.

### E. Extraction and code-outline
- Keep format detection/extraction dispatch independent of storage/CLI/models. Code-outline adapter owns external crate types and returns engine domain metadata. Remove duplicated dispatch/fallback branches where one policy owner exists; preserve deterministic coverage and plain-text fallback.

### F. Retrieval/ranking/context
- Keep route planning → execution → fusion/ranking → evidence/context one-way. Pure feature/scoring logic should not import API/types from orchestrators; session/data contracts should be owned by the relevant lower module. Preserve exact ranking/tie-break/preview/context semantics; ranking changes are out of scope.

## 3. `deslop-please` finding disposition rules

Do not suppress findings or split files just to zero the score. Status here is the baseline diagnostic, not an acceptance gate.

| Category (baseline count) | Required treatment | Intentionally retain when |
|---|---|---|
| Module cycle (16) | Break policy/ownership cycles by relocating logic/shared types per sections A–F. Prioritize cycles crossing engine/query/indexing/models/api and MCP→CLI. | Cross-module shared domain data type placed in the lower owning module may still be grouped/reported by the tool; document the data-only edge and verify no policy callback cycle. |
| Field leak (11: Workspace layout/index, ScanRules) | Encapsulate mutation/layout/index access behind workspace/session operations and typed scan configuration where callers only need behavior. | Genuine data/request/record fields that are already owned by the type and safe to read (e.g., options/evidence structs) may stay public; getters that merely wrap each field are not a fix. |
| Wide directory (9: CLI src, pipelines/indexing, install, engine src) | Consider consolidation only when modules have duplicate/misplaced ownership or trivial pass-through files. | Directory breadth with distinct cohesive modules and clear ownership can remain; do not split/move files for thresholds. |
| Tangle (5) | Reduce mutual orchestration/dependency tangles by clarifying one orchestration owner. | Intentional shared test/support wiring or unavoidable two-way data relationship should be resolved by shared lower data type, not new indirection. |
| Shallow module (5) | Delete/merge pure forwarding modules or move their content to the owner of behavior. | A real boundary (FFI/protocol/schema/CLI adapter) may be thin but is justified by an external contract; document that contract. |
| Long file (5; mostly test files e.g. storage/store/tests.rs, pipeline/tests.rs) | Extract cohesive test scenarios/helpers only if it improves ownership/maintainability during touched work. | Large test suites organized by scenario are acceptable; do not split production/test files solely for line count. |

## 4. Sequencing and verification guardrails

1. Land dependency-direction fixes and writer/session consolidation behind existing contracts; run targeted tests after each slice.
2. Run comprehensive `bash scripts/check.sh`; run native/model qualification where affected paths require it; re-run `deslop-please` after structural module moves.
3. Update affected subsystem specs/contracts/ADRs and this ledger. Record each resolved/retained finding with concise rationale.
4. Preserve historical evidence, worktree hygiene, and existing qualified SDK. No changes to ranking, embedding defaults, index format, persisted manifests, native patches, or public behavior as a side effect.
