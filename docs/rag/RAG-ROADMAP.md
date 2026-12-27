# ZVEC-GREP — RAG Product Roadmap

**Revision:** 1.0 · 2026-12-27  
**Status:** Product-level planning baseline; not a technical execution plan.  
**Authority:** [RAG-PRODUCT.md](RAG-PRODUCT.md).

Only RAG is in scope for this campaign. Core is the completed foundation; code-outline/parser intelligence evolves independently and supplies capabilities as available. Code is the first implementation domain, not the product boundary. Milestones are integrated outcomes, not calendar dates, fixed research phases or mandatory sequential experiments.

## 1. Parallel workstreams

| Workstream | Owns the product problem | Independent early work | Shared dependency |
|---|---|---|---|
| A — Acquisition intelligence | Discover and acquire useful, complementary information; exploit structure and supported relationships | Analyze acquisition losses, build fixtures, explore reuse of current retrieval/parser outputs | Common source/unit/evidence semantics and bounded acquisition contract |
| B — Context intelligence | Select, organize and deliver high-value context without losing decisive evidence | Evaluate selection/assembly against frozen candidate sets; design context behaviors and negative cases | A's candidate/evidence handoff and common accounting |
| C — Agentic evidence interaction | Make context accessible, expandable, verifiable and efficient across turns | Reuse existing evidence capability; investigate actual delivery, addressability and follow-up usability | Common result and evidence semantics; integration with A/B |
| Q — Qualification (cross-cutting) | Test integrity, diagnose losses, measure product outcomes | Prepare offline fixtures, baselines, second-domain probes and competitive evaluation protocol | Frozen task definitions, actual integrated behavior for final claims |

A, B and C are planning seams, not required crates, branches or services. Astra may combine workstreams if source ownership overlaps or the simplest design is integrated. Do not invent abstractions merely to enable parallel work. The architecture should identify precise implementation ownership and merge order. Q runs throughout and is not a separate product subsystem.

## 2. Milestones and outcomes

| Milestone | Outcome | Exit condition | Concurrent preparation |
|---|---|---|---|
| M0 — Product alignment | Common direction, boundaries and measurable success | Product contract adopted; Astra supplies architecture decision and cross-workstream integration design | Read-only inventory, fixture design, historical evidence reconciliation |
| M1 — Integrated code RAG | Useful initial context acquired and organized by ZG, grounded and expandable by caller | Coherent vertical slice with deterministic integrity and meaningful acquisition/assembly behaviors; no duplicate Core/parser | A/B/C develop on agreed seams; Q builds baseline; non-code contract probes |
| M2 — Code product qualification | Real investigation value, not just mechanism correctness | Paired representative comparisons against current ZG and native tools show material value; known gaps explicitly scoped | Targeted improvements across A/B/C; document adapter feasibility and fixtures |
| M3 — Generic qualification | Common RAG behavior works for code and at least one non-code domain | Second-domain evaluation demonstrates reuse without a separate RAG engine; domain-specific limitations explicit | Code refinements and document qualification can overlap |
| M4 — Mixed-source intelligence and competitive maturity | Useful grounded context across supported source types | Representative mixed-source tasks show meaningful advantage against composed alternatives; resource and compatibility requirements met | Selective domain expansion and ROI-driven improvements |

M1 already includes an agentic interaction slice; it must not defer all integration until M2. M3 probes begin early, but full document support does not gate initial code development. Initial non-code validation may use Markdown or existing supported structured text; PDF/layout/OCR scope is a separate evidence-based decision. Logs, tables and other formats are future expansion options, not claims of current support. No requirement to complete M4 before shipping a clearly scoped and qualified earlier capability.

## 3. Dependency and parallelism rules

- After M0, A/B/C may proceed in parallel only after agreement on minimum source/evidence semantics, budget ownership, handoff behavior and test fixtures. Context work may use frozen evidence/candidate fixtures; interaction work may use existing evidence API or test doubles. Integration must eventually use real outputs, not fixture-only success.
- Q starts immediately: offline correctness, diagnostic evaluation and benchmark integrity do not require agent model access. Agent-level value requires valid downstream measurements; credentials or permission limitations are blockers for those claims, not for offline progress.
- Coordinate common files/contracts; no concurrent incompatible changes to ranking, result models, extraction, storage or public transport schemas. One integration owner reconciles conflicts; no duplication to avoid coordination.
- Verify current local Git/worktree state before choosing branch topology. Reuse suitable existing RAG worktrees and historical assets when safe; do not reset, delete or overwrite unrelated work. Do not assume the assessment baseline or remote main is current local HEAD.
- Parallel source/design/fixture work is encouraged. Isolate or schedule resource-heavy builds and performance measurements to preserve reproducibility.
- Core and parser changes are not planned workstreams. If a necessary capability is missing, define the contract gap and coordinate the smallest justified dependency change; use explicit unsupported behavior meanwhile.

## 4. Research and qualification strategy

Use research to answer decision-relevant questions inside the roadmap, not as a substitute for deliverables. Preserve Astra's useful assessment: distinguish acquired/selected/delivered evidence, use fair native/current-ZG/new-RAG comparisons, capture actual visible output and cumulative cost, and avoid post-treatment filtering. Retain historical tests and rejected alternatives as evidence. Do not resume every R0–R6 experiment or turn every capability into a standalone research campaign.

Astra should propose the smallest integrated M1 architecture and acceptance protocol, including which assumptions need testing before production work, what can be done offline, and the shortest path to an informative M2 comparison. Compare evidence-centric interaction, engine-driven context and hybrids fairly; preserve intelligence rather than choosing a primitive-only design by default. If the simplest candidate meets the product bar, stop adding mechanisms. If not, diagnose remaining product-relevant gaps and choose the next improvement by ROI.

## 5. Release and ownership

The owner reviews product scope, material architecture trade-offs and changes to foundational/public contracts. Routine implementation choices belong to the implementing agent within those boundaries. Architecture and engineering plans must define concrete verification, integration, compatibility and rollback requirements. No calendar or branch assignment is implied here.

## 6. Immediate next deliverable

Astra produces a new RAG architecture proposal grounded in the product specification, not a continuation of the earlier evidence-access roadmap by default. It should contain: AS-IS inventory, alternatives, chosen architecture and rationale, capability traceability, logical and physical ownership, data flow, public/engine seams and failure semantics, resource/privacy analysis, M1 scope, parallel work packages, dependency/merge ordering, verification plan and unresolved owner decisions. Do not implement or mutate repository state during this architecture reasoning pass unless separately instructed.
