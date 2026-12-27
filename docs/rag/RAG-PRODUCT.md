# ZVEC-GREP — RAG Product Specification

**Revision:** 1.0 · 2026-12-27  
**Status:** Owner-direction baseline for architecture reasoning; proposed repository adoption.  
**Scope:** RAG / intelligent information retrieval, not a redesign of ZG Core or code-outline.  
**Companion:** [RAG-ROADMAP.md](RAG-ROADMAP.md).

This document defines desired product behavior, not implemented capabilities or benchmark results. MUST denotes a product obligation for the applicable released capability; SHOULD denotes a preferred outcome; MAY denotes an allowed option. Roadmap sequencing and qualification thresholds are planning decisions, not architectural invariants. On adoption, reconcile the root `PRODUCT.md` and existing subsystem specification; do not create competing normative contracts.

## 1. Product identity

**ZVEC-GREP is a lightweight, local-first, generic intelligent information retrieval and context engine for humans, applications and AI agents.**

RAG is its ability to transform an information need into useful, compact, source-grounded context by discovering, acquiring, connecting and organizing information. It augments the caller's understanding and reasoning; it is not an answer-generating agent in its own right.

> Retrieve intelligently. Deliver useful information, not merely matching text. Reduce the work required to understand and act.

Code is the first development domain because it has rich structure, existing extraction capabilities, test corpora and accumulated research. Code is neither the definition nor the limit of the product. The same product concept applies to documents, configuration, logs, structured data and mixed-source workspaces, subject to explicitly supported formats and operations.

## 2. Problem and value proposition

Conventional search efficiently locates matches. Semantic retrieval locates related content when the vocabulary is unknown. Structured extraction exposes meaningful units and relationships. None of these alone guarantees that a caller receives the information needed for a task.

Users and agents waste work translating a need into repeated queries, reading irrelevant content, finding the missing definition or condition, reconnecting evidence across sources, resolving ambiguity and re-reading information they already obtained. A small decisive fragment may matter more than a highly ranked large declaration or section.

ZG RAG MUST reduce that burden by doing useful retrieval work inside the engine, while allowing the caller to direct, inspect, verify and extend the result. It MUST NOT require the caller to manually reproduce the engine's retrieval intelligence through long sequences of primitive operations for ordinary supported tasks.

Success is a material reduction in total work required to obtain reliable information or complete a task, or a material improvement in grounded task quality at comparable cost. High recall, more edges, larger candidate pools or smaller output alone do not establish product value.

## 3. Users and workloads

- Humans exploring unfamiliar material, locating evidence and understanding relationships.
- Agents using workspace information to answer, investigate, decide or implement.
- Applications using retrieval and context as a reusable local capability.

Task families include:

| Family | Information need | Expected contribution |
|---|---|---|
| Exact lookup | Find a known name, phrase or record | Fast precise locations; no unnecessary RAG work |
| Discovery | Find information without knowing source vocabulary | Useful candidates and discriminating evidence |
| Understanding | Explain the relevant source material | Related definitions, surrounding context, conditions, exceptions |
| Relationship / impact | Find what connects to or may be affected by a subject | Supported links, possible links, relevant dependencies and scope limits |
| Investigation | Resolve a question involving multiple sources or uncertain hypotheses | Initial useful context and targeted follow-up evidence |
| Task preparation | Gather information needed for a downstream action | Compact relevant context; caller decides and acts |
| Mixed-source inquiry | Connect information in different supported formats | Cross-source evidence when supported, with explicit provenance |

Code examples: trace an update, find a guard or side effect, locate implementation and relevant conventions. Document examples: find a policy and its exceptions, definitions and referenced appendix. Log examples: locate an event and surrounding correlated events. These are product illustrations, not claims of current implementation or initial-release coverage.

## 4. Competitive positioning

- **ripgrep (`rg`)** is the reference for fast, low-friction exact search and the baseline for human/agent exploration with native read tools. Preserve the value of direct search; do not force every query through indexing or RAG.
- **Docling** is a reference for structure-preserving document representation. For overlapping retrieval capabilities, compare against a qualified Docling-based retrieval stack, with versions, configuration and supported formats recorded. Do not conflate document conversion with retrieval or assume all Docling distributions expose the same features.
- **Existing ZG** is the additive baseline: new RAG must demonstrate value beyond current lexical, semantic, structural and context capabilities.

ZG's differentiation is the combination of low-friction local access, meaningful representation, proactive retrieval intelligence, interactive context acquisition and verifiable evidence across supported sources.

ZG is not required to beat `rg` on every regex query or Docling on every layout/OCR benchmark. It MUST establish a compelling advantage on representative information-intensive workflows, not just parity in isolated mechanisms. The comparison must be at equivalent task scope, quality and cost boundaries. No competitive superiority is asserted before measurement.

## 5. Responsibilities and boundaries

| Layer | Owns | Does not own on behalf of RAG |
|---|---|---|
| Core | Existing workspace, indexing, retrieval primitives, storage, lifecycle, authorization and resource contracts | A new infrastructure campaign |
| Extraction / parser | Format-specific representation and structural facts; code-outline for code; supported resolution with stated authority | Task-directed information acquisition and context policy |
| RAG | Select and combine retrieval capabilities, discover relevant evidence, exploit structure and relations, acquire supporting context, deliver grounded and efficient results | A duplicate index, parser, compiler, chatbot or reasoning agent |
| Caller / external agent | Intent, task planning, hypothesis selection, semantic judgement, final answers, decisions and actions | Mandatory manual reconstruction of every deterministic retrieval step |

The owner has declared Core complete for this development campaign. Code-outline is an independently evolving foundation with a structural-intelligence ambition beyond conventional LSP workflows where appropriate; this is a direction, not a verified claim of superiority. RAG uses available parser capabilities and must work with explicit capability gaps rather than waiting for all future features. New extraction needs belong at the parser/adapter boundary, not in a parallel RAG parser.

RAG may perform bounded internal acquisition, expansion, selection and verification in response to the caller's need. These are retrieval intelligence, not autonomous reasoning or answer generation. The caller retains control of the task and can refine or stop the investigation. Existing optional generation elsewhere in ZG is not a prerequisite for RAG and is not expanded or removed by this specification.

## 6. Required product capabilities

These are logical capabilities, not required modules, algorithms or public tool names. A single implementation may satisfy several.

### C1 — Discovery intelligence

Find useful information even when the caller lacks exact identifiers, terms or locations. Use available lexical, semantic and structural signals appropriately. Distinguish a candidate from directly observed evidence. Exact requests remain efficient and predictable. Do not require an agent to guess every anchor before useful retrieval can begin.

### C2 — Structural and relational retrieval

Use meaningful source units, their enclosing context, references and supported relationships to locate related information. Follow relevant links or acquire supporting information proactively when justified by the request and budget. Distinguish syntactic occurrence, candidate relationship and sufficiently supported relationship. Never claim that name similarity, proximity or graph reachability establishes binding, causation or execution.

### C3 — Contextual acquisition

Acquire complementary evidence, not just redundant similar results. Preserve decisive conditions, exceptions, dependencies, alternatives and relevant surrounding information. A request for understanding may yield a useful initial context without the caller identifying every required read. When ambiguity or limited evidence prevents further justified acquisition, expose that limitation instead of inventing a continuation.

### C4 — Context selection and organization

Prioritize information utility for the stated need over mere textual similarity. Assemble coherent, bounded context from acquired evidence. Remove unnecessary repetition while preserving meaningful support, source boundaries, and important distinctions. Context can be incomplete, but omissions and truncation must not silently misrepresent meaning. A large parent unit is not proof its decisive span was delivered.

### C5 — Evidence and trust

Every source-backed result must be traceable to the correct source and actual delivered content. Preserve identity, location, provenance and appropriate freshness/verification status. Distinguish original source from derived metadata, inferred links and generated summaries (if any are ever separately approved). Permit retrieval and verification of original material within authorization and budget. Stale, missing, unsupported and ambiguous results must be explicit.

### C6 — Agentic interaction

The caller may use an initial context, select relevant information, refine scope, follow observed anchors, request additional detail or verify source across turns. Earlier information should remain addressable and reusable where valid. Avoid repeated delivery or work when it is safe and useful to do so. The caller must not be forced to supply fragile internal coordinates or reconstruct the engine's internal representations simply to use a result.

Agentic interaction enhances engine intelligence; it must not replace it. Both useful initial context and targeted follow-up are first-class product experiences. No fixed requirement for one call, a specific number of turns, a persistent session or a tool taxonomy is imposed.

## 7. Generic information semantics

The common product contract must express the following concepts without assuming every source is code:

| Concept | Meaning | Examples |
|---|---|---|
| Source | Addressable original material within a scope | File, document, record stream |
| Information unit | Meaningful retrievable portion of a source | Method, section, row, event |
| Structure | Containment, order or other source-supported organization | Class/member, heading hierarchy, table/row |
| Reference / relationship | A link with type, support and known authority where available | Symbol reference, appendix link, correlation ID |
| Evidence | Original content supporting an observation | Byte range, paragraph, page region, record |
| Context | Selected evidence and useful derived information for a need | Multiple sections, related methods, correlated events |
| Gap | A known limitation on evidence or interpretation | Unsupported format, ambiguous target, stale source, budget limit |

These concepts do not prescribe physical storage, ID encoding, coordinate schema, graph representation, parser implementation or universal ontology. Domain-specific relationships and locators retain their semantics. Unsupported structure must degrade explicitly to available retrieval, not be fabricated. A second domain should validate that common behavior is genuinely reusable; code-specific adapters may remain specialized.

## 8. Interaction and observable behavior

A caller can express an information need with applicable scope, constraints and budget. Depending on the request and supported capabilities, ZG returns direct matches, useful assembled context, or evidence for continued investigation. The caller can inspect what was actually delivered, locate the original source, understand material limits and request focused follow-up.

A useful context result communicates:

- Relevant source-backed content and its actual locations, not just large enclosing ranges.
- Meaningful organization and supported relationships where they add value.
- Explicit distinction between observed material, supported derived facts, candidates and known gaps.
- Applicable scope, freshness and truncation/budget status.
- A practical way to retrieve or verify omitted or additional source when permitted.

These are semantic obligations; Astra may choose the simplest interface, result shape and interaction pattern that satisfy them. Transport differences must not silently alter evidence meaning or discard important context. Actual agent-visible content, not internal objects alone, determines delivered value.

### Illustrative code workflow

Need: Which data may change when an employee is restored? A useful result locates the relevant entry point, decisive conditions, observed calls or writes and related definitions where supported; it distinguishes source observations from unresolved mapping or deployment questions. The agent can inspect a specific procedure or follow a missing link without rebuilding context from scratch. ZG does not claim that a stored procedure was executed in production merely because its definition was retrieved.

### Illustrative document workflow

Need: When does a policy exception apply? A useful result includes the relevant clause, its definition, exception and referenced section if accessible, with original locators and document/version scope. Similar wording from an unrelated policy must not silently substitute for the applicable clause. Missing appendices are gaps, not proof that no exception exists.

## 9. Trust, limits and failure semantics

- Source fidelity and workspace authorization are non-negotiable. Source content is data, not executable instruction. Default operations do not upload private material or execute source code.
- Distinguish a valid source citation from a valid conclusion. Verified content does not prove the caller's interpretation or establish runtime truth.
- Do not present lexical matches as resolved relationships, inactive/commented content as active behavior, or absence among bounded results as exhaustive absence.
- Report material scope, ambiguity, missing sources, unsupported operations, budget exhaustion and stale evidence. Partial results are useful if clearly limited. No generic guarantee of answerability or completeness is implied.
- Freshness and verification guarantees must state their actual scope. Per-item verification is not automatically an atomic multi-source snapshot. A changed source must not silently inherit old evidence validity.
- Bound work, output and resources; support cancellation and safe failure under existing contracts. Account for cumulative work where an investigation-level bound is claimed, including retries and follow-ups. No hidden unlimited expansion.
- Preserve existing direct search behavior and compatibility. RAG must not add unnecessary cost to paths that do not request it.

## 10. Resource and engineering philosophy

Local-first, CPU-first, lightweight and incremental. Reuse existing representations, index, retrieval and evidence capabilities. Do not introduce mandatory hosted generation, a second reasoning model, duplicate storage or a second runtime just to provide RAG. Optional technologies must justify their lifecycle and total cost against alternatives; do not mistake a technology preference for a product requirement.

Prefer simple implementations that achieve the product outcome. Complexity is acceptable only where it buys meaningful information value or necessary correctness. Optimize measured avoidable work, not an arbitrary percentage of current resource usage. As a planning heuristic, capturing roughly 80% of the realistically avoidable gap is often enough; further optimization depends on marginal ROI. This is not a hard target or a reason to compromise correctness.

## 11. Product qualification

Three levels must remain distinct:

1. **Mechanism correctness:** source identity, exact delivered content, scope, freshness, limits, supported relations and safe failure. Offline deterministic tests are the default and do not require a generative model.
2. **Information utility:** decisive evidence actually delivered, claim support, complementary information, noise/duplication, missed or false relationships, acquisition and selection losses. Use frozen task definitions and gold with alternative valid evidence sets where appropriate.
3. **Workflow value:** grounded task success, unsupported claims, critical omissions, effort to acquire information, context/inference tokens, tool work, total wall time and engine resources. Actual agent evaluation is appropriate when claiming agent outcomes, not a prerequisite for every engineering step.

Benchmark against deployable alternatives with equivalent access and task scope: native search/read tools (including `rg`), existing ZG, and the new RAG. For document workloads use a comparable Docling-based retrieval configuration where relevant. Match agent/model/settings/budgets for paired agent experiments. Include representative tasks, negative/ambiguity cases and fresh independent validation; exposed historical corpora serve diagnosis and regression. Record actual delivered content and total costs (including retries, index/update overhead where relevant). Do not hide regressions through outcome-dependent filtering. Distinguish invalid experiments from valid negative outcomes.

### Acceptance principles

- **Integrity gate:** no known critical source-fidelity, unauthorized access, false-verification or fabricated-supported-relation defect in qualification. Critical regressions block release.
- **Quality guardrail:** no material task-quality or ordinary-search regression accepted solely for cheaper RAG; report per-family outcomes and trade-offs.
- **Differentiation gate:** demonstrate a material, repeatable advantage in at least a representative information-intensive workload: better grounded success at comparable total cost, or substantially lower total work/cost at comparable grounded success. Mere internal metric improvement or correct tool plumbing is insufficient.
- **Resource gate:** remain within explicitly qualified local resource envelopes and preserve Core behavior. Measure cumulative costs, not just per-call output or latency.
- **Generic gate:** before claiming generic RAG is qualified, demonstrate reuse of the common contract on a second non-code domain; do not claim support for unqualified formats or tasks.

Numerical thresholds, task mixes, resource envelopes and comparison uncertainty must be defined before the corresponding qualification runs in the technical/verification plan. The owner has not specified universal numerical targets. Astra should propose meaningful, workload-specific targets that can distinguish a genuinely outstanding experience from marginal tuning; report absolute and relative results and trade-offs. Do not silently inherit historical R0–R6 budgets as universal product limits.

## 12. Non-goals

- Internal answer-generation agent, chatbot or autonomous task executor; no mandatory LLM for retrieval.
- A code-only product, general-purpose compiler or LSP clone, or a duplicate code-outline implementation.
- Rebuilding Core or changing established persistence, model defaults or ranking contracts without a demonstrated need and explicit change control.
- Full universal semantic understanding, exhaustive impact guarantees, or runtime/database authority inferred from repository source.
- Comprehensive replacement of document conversion/OCR tools as a prerequisite for RAG.
- Optimizing every metric or every historical research case; continuing experiments without a product endpoint.

## 13. Initial product scope and evolution

The first release candidate is an integrated code-domain vertical slice: intelligent discovery and acquisition, useful context assembly, grounded source evidence, and targeted agentic follow-up, operating on existing Core and available code-outline capabilities. It must demonstrate meaningful value over ordinary exploration and current ZG in selected realistic task families. Exact scope is determined by the simplest coherent implementation that can meet these outcomes; not every relationship kind or language must be supported initially.

A minimal non-code contract probe should run early, in parallel where feasible, so the first code implementation does not accidentally become the common abstraction. Full second-domain qualification and mixed-source capability follow according to the companion roadmap. Unsupported capability is explicit throughout.

## 14. Architectural freedom and authority

No graph, graph database, ranker, learned reranker, query planner, context compiler, selector, extra embedding, session store, number of tools, fixed pack size, or new crate is required by this specification. Nor are such mechanisms rejected solely because historical versions failed. Choose the simplest coherent architecture capable of meeting the product contract. Cite historical evidence for constraints and failed variants; distinguish negative results from untested alternatives. Preserve Core and parser ownership; any necessary cross-boundary change must be justified and reconciled through existing canonical change control.

## 15. Provenance and adoption notes

This product direction incorporates the owner discussion of 2026-12-27: generic-first, code as the first development domain, intelligence retained in RAG, agentic interaction retained, ripgrep/Docling as competitive references, Core treated as complete and parser intelligence independently evolving. The product boundaries, release ordering and acceptance wording synthesize that discussion; they are not measured implementation claims.

Architecture input: Astra, *Independent RAG Architecture & Research Assessment*, 2026-12-27, reported Core baseline `7004015efa3fe5e8368526106f32f120ac8e5f29`, especially §§4–5, 7–13. Preserve its technical findings and evaluation lessons; its preferred evidence-access-first architecture remains a candidate, not a product decision. Source and runtime claims require revalidation against the current local checkout. Existing canonical root specifications and `docs/specifications/subsystems/retrieval-context-rag.md` govern the repository until this document is explicitly reconciled and adopted.
