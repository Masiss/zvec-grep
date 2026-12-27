# Documentation and Knowledge Map

This repository keeps documentation distinct by origin, location, and authority. The five root overviews are canonical by concern; detailed specifications, ADRs and project evidence support them without becoming competing copies.

## 1. Knowledge groups

| Group | What it is | Locations | Authority |
|---|---|---|---|
| **Canonical specifications** | Current product intent, user-visible design, architecture, engineering obligations, performance-evidence interpretation, detailed subsystem contracts, and product-wide decisions for ZVEC-GREP | Root [`PRODUCT.md`](../PRODUCT.md), [`DESIGN.md`](../DESIGN.md), [`ARCHITECTURE.md`](../ARCHITECTURE.md), [`ENGINEERING.md`](../ENGINEERING.md), [`PERFORMANCE.md`](../PERFORMANCE.md); detailed [`specifications/`](specifications/README.md); product-wide [`decisions/`](decisions/README.md) | Normative for their stated concern. The root README/CONTRIBUTING are practical guides; PLAN is a status/sequence note. They link to canonical contracts but do not override them. Canonical docs cite project knowledge rather than replacing it. |
| **Project knowledge** | Technical knowledge accumulated while developing ZVEC-GREP: design rationale, algorithms, architecture decisions, RAG research, benchmark/evaluation evidence, optimization constraints, rejected approaches, native/patch rationale, handoffs, qualification records | [`rag/`](rag/), [`refactor/`](refactor/), [`release/`](release/), dated reports directly under `docs/`, [`archive/v1/`](archive/v1/), [`archive/workspace-history/`](archive/workspace-history/), [`research/`](../research/), project benchmark suites/evidence under `benchmarks/` (`harness-v2`, `rag-impact`, `retrieval-evidence`, `recover-rag-evidence`, `discovery-selection`, …), [`native/README.md`](../native/README.md) and patch/provenance records | Evidence and engineering knowledge, not automatically obsolete by age. Validity is judged by content, current source/tests, and established decisions. Some proposals/status/paths are dated/superseded; rationale, constraints, rejected paths, measurements, and provenance remain valuable and are cited by canonical specs. Does not override canonical specs on current contracts. |
| **Upstream documentation** | Material inherited from original ZVEC-GREP repositories or upstream dependencies | [`archive/typescript-legacy/`](archive/typescript-legacy/) (upstream TypeScript product archive); upstream benchmark docs/suites introduced before the project fork (`benchmarks/README.md`, `README_CN.md`, `shared`, `browse-comp-plus`, `swe-qa-bench`, `zg-retrieval`); vendored dependency docs (e.g. [`crates/zvec-rust/README.md`](../crates/zvec-rust/README.md)); upstream links/context in mixed docs | Upstream provenance/context only, not current product authority or project knowledge. Factual dependency/API information can matter where our code still integrates it and has not changed it; verify against vendored code/current source. |

**Mixed documents** preserve provenance and distinguish applicable parts:

- Root [`README.md`](../README.md) is the operational/user guide evolved from the upstream Rust README plus our project behavior/build/packaging additions. Current operational statements are verified against canonical specs/current source; inherited upstream links/branding/benchmark/community context does not define product architecture.
- [`benchmarks/`](../benchmarks/) contains both upstream-inherited suites/docs and project-added benchmark/evidence suites; the child directory indicates ownership/provenance as listed above.
- [`compat/`](../compat/) contains the machine-readable compatibility contract/fixtures inherited from the TypeScript-oracle era and used by current tests; it is compatibility evidence, not architectural authority.
- `native/` contains our pinned/patch build knowledge; `crates/zvec-rust/` is vendored upstream dependency code/docs whose docs are upstream material and whose behavior is modified only by our patch stack when selected.

Do not mechanically classify old ZVEC-GREP documents as obsolete. Prefer preserving technical rationale/evidence and marking specific superseded claims/statuses. Do not create parallel copies of evidence or delete upstream/project provenance.

## 2. Authority and conflict resolution

1. **Canonical specifications** define product intent, user behavior, architecture, engineering obligations, performance-evidence limits, detailed contracts and durable decisions. The overview roles are distinct: PRODUCT → DESIGN → ARCHITECTURE → ENGINEERING/PERFORMANCE; detailed specifications define subsystem invariants.
2. **Current Rust source/tests** define AS-IS implemented behavior. Differences from target are debt/corrections tracked in [`specifications/alignment-plan.md`](specifications/alignment-plan.md), not silently assumed to be target behavior.
3. **Project knowledge** supplies rationale, measurements, rejected alternatives, and implementation constraints. Cite it rather than copying entire research histories; if current source/specs contradict a dated proposal, the dated proposal's status is limited, but its validated technical lessons remain available.
4. **Upstream documentation** never overrides current product specs. It may explain upstream code/dependency APIs or original benchmark methodology where still relevant.

## 3. Canonical specification index

- [`PRODUCT.md`](../PRODUCT.md) — product identity, commitments, capabilities, boundaries and non-goals.
- [`DESIGN.md`](../DESIGN.md) — CLI/MCP/daemon/engine user behavior, retrieval/freshness/configuration semantics, UX and current/target boundaries.
- [`ARCHITECTURE.md`](../ARCHITECTURE.md) — ownership, data/control flows, resource relations, persistence/recovery, native boundaries and task-oriented change map.
- [`ENGINEERING.md`](../ENGINEERING.md) — engineering principles, compatibility, resource efficiency, verification and documentation hygiene.
- [`PERFORMANCE.md`](../PERFORMANCE.md) — current cost model, evidence, accepted/rejected work and qualification limits; raw receipts remain authoritative for run data.
- [`specifications/README.md`](specifications/README.md) — subsystem index and reading order:
  - workspace/config/authorization; indexing/storage; extraction/code-outline; retrieval/context/RAG; models/artifacts; interfaces/daemon/installer; observability/host integration;
  - [`contracts.md`](specifications/contracts.md); [`native.md`](specifications/native.md); [`verification.md`](specifications/verification.md); [`alignment-plan.md`](specifications/alignment-plan.md).
- [`decisions/README.md`](decisions/README.md) — product-wide ADRs 0001–0010 (including knowledge provenance and the Flat default).
- [`CONTRIBUTING.md`](../CONTRIBUTING.md), [`PLAN.md`](../PLAN.md), [`AGENTS.md`](../AGENTS.md), [`crates/AGENTS.md`](../crates/AGENTS.md) — practical workflow/status and scoped agent guidance.
- [`audits/stage-2-core-audit.md`](audits/stage-2-core-audit.md) — independent audit entry point and evidence map; it is not an audit result.

## 4. Project knowledge starting points

| Area | Records |
|---|---|
| RAG direction and implementation handoff | [Product goals](rag/RAG-PRODUCT.md) and [milestones](rag/RAG-ROADMAP.md) inform the canonical [product target](../PRODUCT.md#34-rag) and [retrieval spec](specifications/subsystems/retrieval-context-rag.md). The [architecture](rag/RAG-ARCHITECTURE-PROPOSAL.md) records the accepted hybrid direction. The [pipeline specification](rag/RAG-TECHNICAL-SPEC.md) defines the implementation handoff. Source and tests establish CURRENT behavior. |
| RAG design/constraints/rejected options | [`rag/README.md`](rag/README.md), [`rag/adr/`](rag/adr/README.md), [`rag/results`](rag/RESULTS-SUMMARY-20261129.md), selector/pipeline audits |
| Architecture/reset discovery & decisions | [`refactor/`](refactor/), [`architecture-reset-20261219.md`](architecture-reset-20261219.md), [`post-reset-e2e-baseline-20261219.md`](post-reset-e2e-baseline-20261219.md) |
| Release/package qualification evidence | [`release/`](release/) (dated package/readiness/benchmark records; current status is in `PLAN.md`) |
| Retrieval/index/native/embedding evaluations | [`PERFORMANCE.md`](../PERFORMANCE.md) for current interpretation; dated reports under `docs/` (E3–E8, native write/FTS/HNSW/allocation audits, RAG evidence benchmarks) and [`research/`](../research/) for deeper/historical evidence |
| Pre-reset project history | [`archive/v1/`](archive/v1/), [`archive/workspace-history/`](archive/workspace-history/) |
| Project benchmark suites/evidence | `benchmarks/harness-v2`, `rag-impact`, `recover-rag-evidence`, `retrieval-evidence`, `discovery-selection` |
| Native patch/build rationale | [`native/README.md`](../native/README.md), [`native/patches/`](../native/patches/), [`specifications/native.md`](specifications/native.md) |

For source-verified constraints that structural refactors must not accidentally discard, start with `ARCHITECTURE.md` section 9 and each subsystem's "Design constraints and preserved simplifications" section. Evidence citations point back to project knowledge above.

## 5. Upstream documentation locations

- Original TypeScript implementation/docs archive: [`archive/typescript-legacy/`](archive/typescript-legacy/) (upstream product docs/capture scripts; pre-reset Rust/workspace notes within are our archival edits, not upstream).
- Upstream-inherited benchmark docs/suites: root `benchmarks/README.md`/`README_CN.md`, `benchmarks/shared`, `benchmarks/browse-comp-plus`, `benchmarks/swe-qa-bench`, `benchmarks/zg-retrieval`.
- Vendored dependency documentation: `crates/zvec-rust/README*.md` and upstream comments/licenses in dependency crates.
- Upstream SDK/API references and website links quoted in mixed docs; upstream patches originate from `native/zvec-pin.txt` and are applied/tracked by project `native/patches/`.

These remain in place where package/tool/test paths require them; their provenance/authority is separated by the notices above and at the relevant document entry points.

## Performance and qualification evidence

- [`audits/independent-architecture-assessment-20261227.md`](audits/independent-architecture-assessment-20261227.md) — Astra assessment summary and source-checked F01–F12 dispositions for the architecture reconciliation.
- [`../PERFORMANCE.md`](../PERFORMANCE.md) — current canonical interpretation; component-level native write convergence, global E2E pending, no global cost floor, not production-qualified.
- [`audits/stage-3-core-qualification-20261227.md`](audits/stage-3-core-qualification-20261227.md) — historical Stage 3 remediation and qualification matrix; its **NOT READY TO MERGE** verdict applies to that earlier candidate/checkpoint. The later owner-approved development-baseline merge and current release gaps are recorded in the architecture assessment ledger and release backlog.
- [`code-outline-fix-e2e-baseline-20261220.md`](code-outline-fix-e2e-baseline-20261220.md) — historical clean HIS_EMR E2E after the JS/TS correctness fix; the run used an HNSW profile and is not qualification of the later Flat-default/current native-write stack.
- [`performance-research-handoff-20261220.md`](performance-research-handoff-20261220.md) — historical Flat-vs-HNSW and model/runtime handoff; preserve its workload limits and raw evidence.
