# ZVEC-GREP — RAG Product Roadmap

**Revision:** 1.0 · 2026-12-27  
**Status:** Product roadmap with the source-mapped M1 execution plan and current development state below.
**Authority:** [RAG-PRODUCT.md](RAG-PRODUCT.md).

Only RAG is in scope for this campaign. Core is the completed foundation; code-outline/parser intelligence evolves independently and supplies capabilities as available. Code is the first implementation domain, not the product boundary. Milestones are integrated outcomes, not calendar dates, fixed research phases or mandatory sequential experiments.

## 1. Parallel workstreams

| Workstream | Owns the product problem | Independent early work | Shared dependency |
|---|---|---|---|
| A — Acquisition intelligence | Discover and acquire useful, complementary information; exploit structure and supported relationships | Analyze acquisition losses, build fixtures, explore reuse of current retrieval/parser outputs | Common source/unit/evidence semantics and bounded acquisition contract |
| B — Context intelligence | Select, organize and deliver high-value context without losing decisive evidence | Evaluate selection/assembly against frozen candidate sets; design context behaviors and negative cases | A's candidate/evidence handoff and common accounting |
| C — Agentic evidence interaction | Make context accessible, expandable, verifiable and efficient across turns | Reuse existing evidence capability; investigate actual delivery, addressability and follow-up usability | Common result and evidence semantics; integration with A/B |
| Q — Qualification (cross-cutting) | Test integrity, diagnose losses, measure product outcomes | Prepare offline fixtures, baselines, second-domain probes and competitive evaluation protocol | Frozen task definitions, actual integrated behavior for final claims |

A, B and C are planning seams, not required crates, branches or services. The accepted ownership and handoff contract is in [Technical Specification §3](RAG-TECHNICAL-SPEC.md#3-ownership-and-handoffs). Do not invent abstractions merely to enable parallel work. Q runs throughout and is not a separate product subsystem.

## 2. Milestones and outcomes

| Milestone | Outcome | Exit condition | Concurrent preparation |
|---|---|---|---|
| M0 — Product alignment | Common direction, boundaries and measurable success | Product contract adopted; Astra supplies architecture decision and cross-workstream integration design | Read-only inventory, fixture design, historical evidence reconciliation |
| M1 — Integrated code RAG | Useful initial context acquired and organized by ZG, grounded and expandable by caller | Verified integration plus demonstrated first-response utility across C# needs, complementary acquisition, safe continuation and an early non-code probe | A/B/C develop on agreed seams; Q builds baseline; non-code contract probes |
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

The accepted hybrid architecture and initial algorithms are documented in [RAG-ARCHITECTURE-PROPOSAL.md](RAG-ARCHITECTURE-PROPOSAL.md) and [RAG-TECHNICAL-SPEC.md](RAG-TECHNICAL-SPEC.md). Use offline deterministic fixtures for mechanism correctness and information utility; do not restart prior R0–R6 campaigns. If the integrated capability meets the product bar, stop adding mechanisms. Otherwise diagnose the remaining evidence or cost loss and select the next change by ROI.

## 5. Release and ownership

The owner reviews product scope, material architecture trade-offs and changes to foundational/public contracts. Routine implementation choices belong to the implementing agent within those boundaries. Architecture and engineering plans must define concrete verification, integration, compatibility and rollback requirements. No calendar or branch assignment is implied here.

## 6. M0 handoff

The owner accepted the [product target](../../PRODUCT.md#34-rag), hybrid foundation and C# starting domain. The [architecture](RAG-ARCHITECTURE-PROPOSAL.md) and [pipeline specification](RAG-TECHNICAL-SPEC.md) are ready for Luna. A verified helper lookup is an integration checkpoint within M1. The development pilot and formal competitive qualification have separate evidence requirements. This handoff contains no implementation or release approval.


## 7. M1 execution plan and current state

### Baseline and implementation owner

- Baseline: `fa5075458f9e6c80258181a225453973f1b3f526` (`main`, `origin/main` at task start). The current remote main ref was checked read-only and matches this SHA.
- Development branch: `work/rag-intelligence`; dedicated worktree: `/home/masis/src/zvec-grep-rag`.
- Integration owner: one engine owner controls request state, shared types, policy handoffs, compatibility and final joins. No parallel branch is needed until a bounded package can be developed independently without overlapping these contracts.
- The baseline contains Core, current context/indexed search, symbol metadata and the public hash-checked evidence API. RAG itself is not implemented. Parser intelligence remains separately owned.

### Source-mapped work packages

| Package | Ownership and change | Dependency / integration point | Verification gate |
|---|---|---|---|
| **I — Foundation** | Add small crate-private request, scope, observation, work-ledger, checked-passage, gap and result contracts under `zg-engine`; validate once; own cancellation, cumulative spend and stop disposition. Keep public `ZvecGrep`, MCP and daemon exposure unchanged until compatibility review. | First. Freeze fixture vocabulary and request-local state before A/B/E/C integration. | Invalid combinations fail before work; deterministic IDs/order; one request allowance across all actions; direct search/Core result behavior stays unchanged. |
| **E — Evidence** | Refactor the existing evidence implementation around a private request-local reader/session. Reuse its safe path checks, whole-source hash, range validation and exact slicing. Add source observations, cumulative acquisition accounting, reuse and selective invalidation. Keep `assemble`/`revalidate` results and existing limits compatible. | Start after I defines observations and budget ownership; A/C use only this reader. | Existing evidence tests remain valid; independent fixtures cover traversal/symlink, stale/replaced source, same-source reuse, failed reads, over-limit reads, Unicode/CRLF, and cumulative—not per-batch—cost. |
| **A — Acquisition** | Interpret the original need with the Technical Specification's initial cue rules; reuse Core FTS/vector/context/symbol routes; create structural and evidence-derived actions; protect explicit/direct evidence; schedule fairly against unresolved roles and opportunity cost; stop when the next read is not justified or affordable. | Uses I and E; feeds real checked observations to B. Does not own a ranker, parser or filesystem reader. | Replay fixtures cover focal-only, complements, competing candidates, missing fields, route unavailability, failed reads, fairness and all stop reasons. |
| **B — Context** | Implement minimum witnesses, dependency closure for presentable forms, marginal contribution, exact deduplication, compact/expanded forms, deterministic ordering and explicit omissions over checked records. | Pure over I's observations; acquisition consults the same coverage semantics without B calling A. | Independent fixtures prove required support survives, unverified candidates never render as evidence, and an omitted prerequisite downgrades/removes its dependent form. |
| **C — Interaction** | Internal discover/inspect/follow/verify contracts, untrusted addressable references, continuation reuse after revalidation, and one canonical engine renderer. | Integrate after I/E/A/B work on the same types. Prepare MCP parity adapters without adding a public tool/schema. | Follow-up can reuse unchanged valid evidence, changed source invalidates it, narrowing/authorization is rechecked, and canonical rendering preserves source boundaries and gaps. |
| **Q — Qualification** | Maintain independent source-reading fixtures, deterministic tests, stage diagnostics, resource receipts and generic-contract probes. Keep expected answers and benchmark labels outside production. | Starts with I fixtures; observes each integration join. | Gate M1 Foundation on one real C# vertical slice plus Markdown contract probe; gate M1 Intelligence on useful complementary acquisition and context, independently attributable. |

### Integration order and milestones

1. **Contract freeze (I):** settle domain-neutral source identity, byte coordinates, revision/read-view, observation lineage, result/gap semantics and cumulative ledger fields. Keep contracts private while interface review is pending.
2. **Evidence substrate (E):** make reader reuse and total work accounting correct before adaptive acquisition can issue more than one read batch. Preserve the existing API as a wrapper over the same implementation.
3. **Pure policies (A/B):** implement and replay against shared observations. A owns action value, fair scheduling and stopping. B owns feasible context combinations and marginal contribution. Join these policies only through I.
4. **Engine integration (I + C):** connect actual indexed discovery, source acquisition, verification, selection and follow-up in `zg-engine`. Build CLI/MCP adapter tests with private/in-process calls only; do not advertise public capability.
5. **M1 Foundation:** a C# need produces focal evidence, acquires useful complementary support, verifies the original source, constructs context, and continues through an addressable follow-up. A Markdown fixture exercises identical source/identity/omission contracts. A verified helper lookup alone does not pass.
6. **M1 Intelligence:** evaluate varied information needs and negative cases; compare acquisition contribution and context-selection contribution independently using frozen candidate pools and an equal-output discovery control. Record utility, omissions, unsupported links and cumulative work. No numerical competitive superiority claim.
7. **M2+:** begin formal competitive qualification only after the target workload, host/resource envelope, controls, numerical acceptance margins and methodology are preregistered. Expand domains only after the M1 generic contract passes.

### Resource policy, completion and stop conditions

- Reuse index observations, request-local source reads and derived features. Count failed attempts, whole-file verification bytes, repeated calls and output separately; unknown telemetry stays unknown. A new batch never resets the request budget.
- Use existing model defaults and local routes. Lack of generative-model access or formal statistical qualification does not block deterministic implementation work.
- Do not optimize baseline cost indiscriminately. Measure the avoidable portion, recover roughly 80% of that portion where feasible, and stop earlier when remaining work is a required cost floor or expected marginal value is low. Record the cost identity and evidence before making a performance claim.
- M1 Foundation is complete only after the end-to-end C# and Markdown gates pass. M1 Intelligence is complete only after proactive complementary value is shown across different needs and A/B contributions are separable. Tests, a single helper lookup or a larger candidate set do not establish product completion.
- Escalate only for a foundational contradiction, material product trade-off, breaking/public contract, backend/runtime/model change or compatibility decision. Keep routine policies adjustable when source evidence and deterministic results support them.

### Current development state

- `work/rag-intelligence` is based on `fa507545`. The proposal and execution-plan sync is checkpoint `cfa11b00`.
- Shared request/action/reference/result contracts are private in `api/retrieval.rs`. The adaptive loop reuses indexed Core routes and the shared request-local evidence reader. Context selection protects focal witnesses, merges verified containment, tracks required support and reports omissions. Internal Discover/Inspect/Follow/Verify are wired through `EngineService`; no public API or transport advertises them.
- **M1 Foundation: PASS for the private engine vertical.** The C#/Markdown fixture covers indexed discovery, a useful exact-name complement across two C# files, checked contextual qualifications, required context, Follow, Verify without source redelivery and stale-reference rejection. A Follow can preserve an exact caller-held witness as an addressable held item after source revalidation, without returning its text again. An equal-output direct-only control omits the second C# unit while adaptive acquisition adds it. This does not expose a public capability or establish M1 Intelligence.
- **M1 Intelligence: PASS for deterministic development acceptance.** Equal-limit controls cover current Core discovery, verified discovery-only hybrid, FTS-only and adaptive hybrid. The effect case adds a checked second-unit audit target against all three; the qualification case adds a second-unit target and condition; the no-helper case stops after one query; Markdown comparison preserves both sides and reports a missing side. A frozen candidate pool compares marginal selection with equal item/byte rank-order selection: three roles survive under the same envelope versus two. Typed directed links record candidate kind, checked-cue or same-revision authority, scope, target locator and included/omitted disposition; selection requires a selected origin. Continuation reports an exact caller-held match as held and omits duplicate text even with a one-byte retained-text ceiling. This passes the local deterministic gate, not broad product or statistical qualification.
- Verification receipt on 2026-12-28: `cargo test -p zg-engine --lib pipelines::retrieval -- --test-threads=1` — 17 passed, 0 failed, 1.76s; `cargo test -p zg-engine --lib api::retrieval::tests::caller_held_references_are_validated_and_bounded -- --exact --test-threads=1` — 1 passed; `cargo test -p zg-engine --lib -- --test-threads=1` — 943 passed, 0 failed, 33 ignored, 160.43s; `cargo fmt --all --check` and `git diff --check` — pass. Strict Clippy exits 101 with 166 crate diagnostics; the final run reports no diagnostics in the RAG API, pipeline or renderer modules. Logs and temporary build/test artifacts are under the worktree `.tmp/` directory.
- **M2 — Code product qualification: engineering preparation continues; formal qualification is OPEN.** `RetrievalUsage` records elapsed microseconds for each successful internal invocation, including verification, so a later workflow harness can sum call time through Follow/Inspect/Verify. Failed invocations, transport overhead, retries and child work remain adapter/harness accounting. The MCP transport currently calls public `ZvecGrep::context`; the RAG API module and `ZvecGrep::retrieve` remain crate-private, so adapter parity needs an owner-approved cross-crate contract and reference-trust decision. The representative workload, host/resource envelope and numerical acceptance criteria must be frozen before comparative qualification. This is instrumentation and readiness work, not product qualification; no competitive superiority claim is made.
- `cargo clippy -p zg-engine --all-targets --no-deps -- -D warnings` remains red with 166 crate diagnostics, mostly existing lint debt (including old large-future sites and unfulfilled lint expectations). The current final log has no diagnostics in the RAG API, pipeline or renderer modules; the existing public `context` future warnings remain outside this change.
- Private starting controls follow the trial envelope: 64 KiB cumulative intermediate text, 12 KiB retained source and 32 KiB rendered result. Whole-source read accounting is capped at 16 MiB. These are private implementation limits, not released defaults or qualification results.
- Unix evidence opens now anchor each path component with no-follow directory handles, with a parent replacement race test. Windows still uses the existing regular-file helper; safe replacement-race parity on Windows remains a gate before any public interface review.
- The proposal committed at the baseline and the `origin/main` ref were stale relative to the final Technical Specification. The reviewed working-tree proposal supplied with this task is now the source for the branch sync. No push or remote content update has occurred.
- Historical research remains under `docs/rag/` and its receipts. This plan reuses that evidence and does not reopen the prior campaigns.
