# RAG architecture for implementation handoff

**M0 · 2026-12-27 · Final design for Luna.** The owner accepted the hybrid computation model, generic contracts, C# starting domain, Markdown probe and private evidence sharing in principle. The [technical specification](RAG-TECHNICAL-SPEC.md) owns the initial algorithms. Design acceptance does not grant runtime, public API or release approval.

## 1. Decision in brief

**Have ZG acquire the evidence that would make the current result more useful for this question.** Keep semantic judgment with the caller. Asking when a restore is allowed should favor conditions and exceptions. Asking what it changes should favor related operations and their qualifications. The two inquiries may begin at the same declaration and end with different evidence.

Use a single opt-in operation starting from a need or prior evidence. Reuse Core discovery. Compare a small set of possible reads against the unresolved parts of the need, the evidence already obtained and the remaining cost. A newly verified passage can change which read is worthwhile within the same request. Return one organized result with usable references. No mandatory conversation state, new index, replacement ranker or generative model.

This solves two different problems. An engine that only issues better addresses leaves discovery of the second source to every caller. A fixed initial compilation cannot know which overloaded implementation, policy version or deployment the caller means. The hybrid must demonstrate value on **both** the initial response and the complete investigation. If added work fails to buy that value, narrow or revise the capability before shipping.

### Authority and baseline

- **TARGET** comes from [RAG-PRODUCT](RAG-PRODUCT.md) and the [roadmap](RAG-ROADMAP.md). [Product](../../PRODUCT.md) and [design](../../DESIGN.md) record product and observable commitments. [Architecture](../../ARCHITECTURE.md), [engineering](../../ENGINEERING.md) and [performance](../../PERFORMANCE.md) retain ownership, change control and qualification respectively. See the [subsystem contract](../specifications/subsystems/retrieval-context-rag.md) and [ADR 0009](../decisions/0009-canonical-knowledge-authority.md). This proposal does not override them.
- **BASELINE** is `fa5075458f9e6c80258181a225453973f1b3f526`. At task entry, local `main` and `origin/main` pointed to this commit; a read-only `git ls-remote origin refs/heads/main` confirmed the same remote SHA. The committed Technical Specification contains the final initial algorithms. The committed Architecture Proposal was stale. The owner-provided working-tree revision of the proposal and companion product/roadmap/subsystem documents is copied to `work/rag-intelligence`; the original working-tree edits remain untouched. No remote ref was changed. Core is complete for this campaign. The [release backlog](../release/CORE-QUALIFICATION-BACKLOG.md) remains open.
- **Historical** observations come from Astra's *Independent RAG Architecture & Research Assessment* (27 December, §§2–14), its cited records and `eb207e48:docs/rag/phase0-agent-facing-evidence-20261227.md`. The research commit is outside the main history but remains locally available. Its offline preflight did not establish downstream lift. The [Core findings ledger](../audits/independent-architecture-assessment-20261227.md) records the separate source reconciliation.
- **Qualification** remains open for implementation effectiveness, numerical resource envelopes and competitive claims. Accepted architecture invariants and the initial policies in the Technical Specification govern implementation; the roadmap records current progress. No production or performance claim follows from this document sync.

## 2. What can be reused today

| CURRENT owner and evidence | Capability | Constraint on the design |
|---|---|---|
| [Engine boundary](../../crates/zg-engine/src/lib.rs), [private services](../../crates/zg-engine/src/service.rs), [ADR 0002](../decisions/0002-separate-lexical-and-indexed-paths.md) | Independent file search and indexed context. Typed in-process calls serve direct and resident consumers. | Keep direct lexical lookup index-, daemon- and model-independent. FTS can query an existing index offline. Creating that index currently needs embeddings. |
| [Extraction](../specifications/subsystems/extraction.md), [ADR 0005](../decisions/0005-production-code-outline-boundary.md) | Production code-outline v0.1.0 supplies declaration metadata in nine languages. Markdown supplies headings and scope. Plain text can survive structural fallback. | Bodies are opaque to outline. A declaration name, scope and signature cannot resolve receiver dispatch, active branches, SQL mapping or deployment. No parallel RAG parser. |
| [Pipeline](../../crates/zg-engine/src/pipelines/indexed_search/pipeline.rs), [recall](../../crates/zg-engine/src/pipelines/indexed_search/pipeline/recall.rs) | FTS/vector groups, filters, optional symbol preference, normalized rank fusion (K = 60) and shared entity ranking. Adaptive top-k starts at 200 and doubles to 2,000 while saturated and below max(5 × limit, 50) candidates. | Candidate count drives depth. It says nothing about missing support. Each additional query can repeat substantial work. A symbol-preferred route is still ranked retrieval. |
| [Symbols](../../crates/zg-engine/src/api/symbols.rs), [storage enumeration](../../crates/zg-engine/src/storage/store/resolution.rs) | Exact case-sensitive declaration enumeration, scope/path/type filters, coverage and cursor. | No content or source hash in `SymbolItem`. All matching IDs can be fetched before filtering and paging, with a file inventory for coverage. A small page is a poor work bound. |
| [Selection](../../crates/zg-engine/src/pipelines/indexed_search/context/selection.rs), [result](../../crates/zg-engine/src/api/context/result.rs), [item construction](../../crates/zg-engine/src/pipelines/indexed_search/context/items.rs) | Per-group limits, deduplicated global order, up to six primary coverage rows first. Distinct entity, excerpt and content ranges, optional file hash and fragment identity. | Per-group and global rows coexist. No global item, byte or token cutoff. The first evidence fragment can supply the text. An owner hit does not establish delivery of its body. |
| [Targets and freshness](../../crates/zg-engine/src/pipelines/indexed_search/context/target.rs), [evidence](../../crates/zg-engine/src/api/evidence.rs) | Context text mapping handles UTF-8 BOM shifts. Separate Rust functions `assemble` and `revalidate` check source. Assembly deduplicates identical requests and caches file reads per pack. | Metadata can suffice for a search freshness label. Evidence needs a whole-file hash, original UTF-8 boundaries and exact content. Pack item/snippet limits are separate from the 256-request, 64-file, 64 MiB acquisition policy. The caller supplies root and project. These functions alone do not authorize public reads. |
| [MCP toolset](../../crates/zg-transport-mcp/src/toolset.rs), [search formatting](../../crates/zg-transport-mcp/src/search_format.rs), [group rendering](../../crates/zg-engine/src/presentation/context.rs), [compact rendering](../../crates/zg-engine/src/presentation/compact.rs) | The agent profile exposes search. With groups, presentation walks group rows. Compact headers use the entity range. Short previews allow ten lines and 160 characters per line. Full shows retrieved content. | Reordering the global list may leave visible output unchanged. Compact text omits a reusable hash-bound address. Full need not contain the full declaration. No agent evidence operation equivalent to the Rust functions. |

The [read service](../../crates/zg-engine/src/pipelines/indexed_search/service.rs) owns admission with Core. The daemon coordinates watcher delivery and jobs. RAG inherits those decisions. It cannot convert telemetry into visible evidence or make a new snapshot guarantee by attaching a generation number.

## 3. Lessons that change the decision

These are historical results under differing configurations. The figures retain their original denominators. They were not rerun or pooled.

| Evidence | Implication for this proposal |
|---|---|
| R0 on 822 files reported held-out evidence Recall@10 of 0.3958 and a deterministic correctness proxy of 0.1250. R1 covered hash, coordinates, Unicode and stale reads. R2/R3 supplied narrow C#/SQL counterexamples. | Keep [business questions](hrm2-pilot.md), exact checks and negative cases. Grade required support and forbidden conclusions separately from recall. |
| H7 E1R found 23/25 spans at 500 but 8/25 at ten. [H7 forensics](../rag-discovery-h7-e1-forensics.md) attributed most memory to fact construction and cloning. Reference Intelligence reached 22/25 in union and selected 10/25. Grounding still accepted unsupported evidence (`39e75d48:rust/docs/rag-gqr-gate-b-gq4-20261115.md`). | A directed lookup may be valuable. Whole-project materialization and promotion of syntactic proximity to binding are unjustified. Validate relation precision and delivery independently. |
| [E6 correction](../e6-benchmark-integrity-20261114.md) removed accidental hybrid routes. Corrected Gemma Q8 Recall@10 was 0.4444 FTS, 0.5679 vector, 0.6142 hybrid. | Use complementary routes where available. Verify executed routes. A model change can also change chunk layout. These figures do not choose today's default. |
| R4 representation at `e7d0a89c` found parent overlap 19/25, reachable fragments 13/25, selected evidence 8/25. D07 lost a specific procedure name to a broader query. Pilot agents had invalid addresses, uncertain payloads and incomplete usage records. Scripted replay did verify the mechanism. | Preserve distinctive anchors and identity through rendering. Observe the actual host payload. Agent pilots cannot establish a winner. |
| Fragment experiments had trace, rank and coordinate defects including the [D09 BOM grading error](d09-sql-bom-grading-erratum-20261126.md). Corrected routing did not win across Rust and C#. TES held-out v3 improved C#/SQL semantic-complete cases from 10/16 to 12/16, with only three multi-source questions in the full 32. | Keep fragment lineage and test targeted acquisition. Transfer remains unknown. Lexical sufficiency also yielded nine false-sufficient packs and eight false-insufficient ones in the earlier assessment. Do not report answerability. |
| On the exposed 240 cases the [ledger](EXPERIMENT-LEDGER.md) records 770 → 528 assertion hits with a two-window file cap and [770 → 782](receipts/rev7-file-scoped-phase2-20261201/RECEIPT.md) with file-scoped FTS. The [MiniLM trial](receipts/declaration-unit-20261201/CROSS-ENCODER-RESULT-20261201.md) tied RRF at 6/22 complete cases for about 0.8 s per 60 candidates offline. | Reject those costly or harmful variants for M1. Scope a lookup by observed evidence. Test the [D5 targeted read hypothesis](receipts/declaration-unit-20261201/DECISION-20261201.md) inside an integrated workflow. |
| The earlier waterfall reported 171/240 complete actual packs, 198 with all loaded owners, 173 with a 24 KiB whole-loaded-owner oracle and 203 with a whole-index oracle at that budget. The writer oracle's +65 counted assertion hits, not full spans. | Several loss sites coexist. Oracle access measures headroom only. Inert E16, unrun E15, a spent low-headroom holdout, contradictory dogfood totals and invalid route or verifier comparisons cannot be combined as algorithm defeats. |

## 4. Alternatives and choice

**Architectural inference.** Evaluate each option on initial usefulness, correctness under ambiguity, total work and maintenance over updates.

| Approach | Where it earns its cost | Limitation and disposition |
|---|---|---|
| Existing primitives plus native reads | Cheapest known-anchor path, caller can change hypotheses freely. | Caller reconstructs supporting context and provenance. Keep as control and direct route. |
| Agent-directed verified reads and navigation first | Precise, cheap when the caller knows the next address. Handles changing questions. | Still forces ordinary users to notice missing evidence and orchestrate each lookup. Keep the interaction, reject it as the whole product. |
| Engine-only context compilation | Can batch predictable support and avoid round trips. Compact first response helps applications without agents. | A larger fixed pack can displace a decisive span, obscure alternatives and spend work on the wrong hypothesis. Retain compilation with explicit omissions and continuation. |
| Deep engine-driven expansion or autonomous planner | Could amortize long, known dependency chains. | Cycles, ambiguous branches, stale joins and cost grow quickly. Semantic task decisions exceed the mandate. Consider more bounded hops only if measured failures require them. |
| **Bounded engine acquisition plus caller direction** | Exploits information learned after discovery, preserves uncertainty and enables cheap correction without durable state. | Extra rounds can waste work. Require a concrete missing contribution before each probe. Select this and measure both displacement and effort saved. |

Structural providers, ranking and graphs are independent choices inside these approaches. A few typed links in one response already express a small directed graph. A persisted reverse index could pay for repeated high-fanout incoming-reference questions if query-time alternatives miss the resource envelope and a provider can maintain endpoint identity through edits. It would add invalidation, storage, recovery and migration obligations. ANN navigation and an optional native graph feature provide no source semantics. Defer persistence.

If correct units are consistently absent, inspect coverage, extraction and scoped recall first. If acquired support is repeatedly displaced, compare a different assembly rule on the **same** pool before changing ranking. If binding errors dominate, request a scoped fact from the parser owner. A reranker, more expensive expansion policy or learned representation earns a place only with incremental task value after CPU, residency, update and maintenance costs. Stop adding mechanisms when the product gates hold.

### Computation model and reasons for choosing it

A ranked list answers what looks relevant in isolation. A retrieval action answers what can still be learned at a justifiable cost. A delivered group answers what the caller can actually inspect together. These decisions use the same observations but have different objectives. In particular, a short definition may be valuable only after a condition is visible. A low-ranked passage may be worth reading solely to disambiguate two better-ranked ones. No global order of independent passages can express both cases.

**Use a bounded iterative decision over a hierarchy of source units, with a linear fast path.** Start with a question and an allowance. Discovery proposes a focal unit. Verified material can reveal missing prerequisites, exceptions or alternatives. Compare the next action with stopping. Emit a coherent view of the checked observations. Direct evidence verification and a complete local lookup can terminate without expansion. Hierarchy supplies possible extents and provenance. It never mandates descending from repository to file to member for every request.

| Decision | Alternatives, costs and relevant evidence | Recommendation and what would change it |
|---|---|---|
| Interpret the need without inventing an answer | Whole-query retrieval preserves vocabulary uncertainty. Independent subqueries can improve recall but multiply inference and fusion and may drift. [E6](../e6-benchmark-integrity-20261114.md) shows why route identity matters. An internal planner would need a runtime, evaluation and authority to choose hypotheses. | Keep the original need, explicit constraints and a small set of evidence purposes. Probe a missing aspect using observed language. If paraphrases repeatedly lead to unrelated probes or add no value over the unchanged query, remove the cue or test a better intent signal on affected families. |
| Decide between linear, hierarchical and repeated retrieval | A flat pass minimizes sequential waits but cannot use an unseen dependency. Reading every parent grows with unit size. Blind breadth-first search grows with fan-out. [RepoCoder](https://aclanthology.org/2023.emnlp-main.151/) and [IRCoT](https://aclanthology.org/2023.acl-long.557/) exploit information acquired in earlier steps on completion and QA tasks. Both involve generation. | Use checked source observations as feedback. Schedule an enclosing read only when its missing context could change what to seek or show. If reordered independent batches yield the same utility at lower latency, batch those actions. If later reads only duplicate evidence, terminate earlier. No transfer of the papers’ performance claims. |
| Represent relationships without overclaiming | Repeated scoped search costs a query per unresolved direction. Persisted postings or a graph amortize reverse queries but add build cost and invalidation. H7 implicates materialization. The grounding records show the separate risk of false binding. | Keep support-bearing links in the request. Reuse provider facts when available. If repeated incoming queries dominate and a compact incrementally valid provider beats scoped lookup, reconsider persistence separately. A faster traversal cannot repair missing authority. |
| Find complementary material | Similarity can drown out a short exception. [MMR](https://www.cs.cmu.edu/afs/cs/Web/People/jgc/publication/MMR_DiversityBased_Reranking_SIGIR_1998.pdf) balances relevance and novelty. Pairwise scoring adds work and a near-duplicate may differ only by negation. E10 file caps lost useful evidence. | Use marginal contribution to an open need, exact overlap and explicit alternatives. A definition and its exception can form one option. If equally bounded diversity ranking wins on fixed acquired pools without losing qualifiers, reconsider the rule. |
| Choose and compress context | Rank prefixes are cheap. Independent value per byte can starve a necessary long prerequisite. Exact subset search with shared prerequisites grows combinatorially. [Lost in the Middle](https://aclanthology.org/2024.tacl-1.9/) found position sensitivity in long-context tasks. It offers no universal ordering. | Compare feasible groups with dependencies included. Keep related evidence adjacent and preserve original spans. Measure displacement and order sensitivity on actual renderings. If greedy choices repeatedly block better complete sets, test a bounded exchange on the same small pools before adding a solver. |
| Continue across turns | [Agentic-Grep](https://arxiv.org/abs/2612.13150) explores trajectory-aware ranking, expansion and previously shown content for issue localization. A persistent session or trained reranker adds lifecycle, privacy and compute costs. R4 found address and payload failures. | Start with explicit references and caller-declared retained material. Measure omitted useful reminders, repeated verification, handle cost and actual tokens. Prefer redelivery if references cost more or the caller lacks the text. Consider state only for measured repeat work that cannot be avoided safely otherwise. |

**External evidence is comparative context.** [Docling’s chunking documentation](https://docling-project.github.io/docling/concepts/chunking/) describes structural elements, metadata, token-aware splitting and table header handling. [Its document representation](https://github.com/docling-project/docling-core/blob/main/docling_core/types/doc/document.py) illustrates page and region provenance. Keeping headings, chunking by structure or retaining coordinates alone would be weak differentiation. The question is whether the engine acquires the relevant *other* material and presents it with honest applicability at lower total effort. Test against a configured retrieval stack with those capabilities enabled where appropriate.

## 5. One request, one engine owner

**Physical boundary.** Use a typed operation on `ZvecGrep` subject to normal public contract review. Use the existing `EngineService` to coordinate a private retrieval pipeline in `zg-engine/src/pipelines/`. The names below describe responsibilities, not new public types or mandatory modules. [ADR 0003](../decisions/0003-engine-api-and-boundary-adapters.md) governs dependency direction.

```text
caller need or prior reference
    → adapter → typed engine operation → validate scope, capabilities and limits
    → indexed discovery or referenced source
    → identify missing support → choose an affordable read or scoped lookup
            ↑                                  ↓
            └── if still useful ← verify and update evidence
    → on stop, organize and bound actual passages
    → canonical result → adapter → visible context and references
                                         ↓
                            caller decides whether to continue
```

The private engine service owns admission, the request allowance and the final result. Acquisition proposes useful reads. The evidence owner checks them. Context selection consumes checked observations and exposes what still fits. Interaction carries the same result to the caller. The [technical specification §3](RAG-TECHNICAL-SPEC.md#3-ownership-and-handoffs) assigns the physical boundaries. Existing Core ranking, `ContextResult` and ordinary rendering remain unchanged.

## 6. Common semantics

| Concept | Required meaning in the proposal |
|---|---|
| Need | Question or follow-up operation, authorized workspace and narrower filters, optional explicit anchors or selected references, requested freshness, permitted routes and effective limits. No compulsory query decomposition. |
| Source | Workspace identity plus normalized relative locator, observed revision or content identity, format and access scope. Different paths remain distinct even with identical bytes. Storage generation describes a read observation. |
| Unit | Source-local extent, role, enclosing unit and order where known, provider and origin. File, declaration, section and record retain their own semantics. Entity and fragment IDs are discovery lineage, never durable proof of identity. |
| Relationship | Directed endpoints or unresolved target, kind, support locations, authority, provider/version, scope and limitations. Distinguish exact text occurrence, possible target and provider-supported fact. For example, containment can be established by matching extents on one revision. Binding requires a resolver with the applicable build scope. |
| Evidence | Exact original material, locator and revision checked at read time. Keep a separate locator for the larger unit, the matched region and **each delivered interval**. Label metadata separately. A digest check establishes content identity only. |
| Context | Ordered groups with a primary passage, complementary passages, supported links or alternatives, omission markers, effective scope, observations, consumption and continuation references. Source text occurs once per delivered interval within a result. |
| Gap | Affected subject or opaque reference, stage, reason, known extent of omission and safe next action when possible. Unknown counts stay unknown. Never disclose inaccessible target names in error details. |

For identical request, observations, source bytes, configuration and allowances, preserve deterministic order and stop reasons. Never let asynchronous completion break a tie. A support dependency can fail independently of either endpoint. Removing a guard, losing the occurrence on recheck or changing the target invalidates the associated assertion of support. Drop it or retain only a clearly labeled lead. Traversal through two supported edges does not prove a third relationship. No universal ontology or transitive confidence score is required.

## 7. M1 behavior on code

**Foundation checkpoint.** On indexed UTF-8 C# source, demonstrate discovery, a checked enclosing read, a scoped lookup of an observed helper, bounded delivery, targeted follow-up and stale rejection through the actual interface. Use the [existing C# tests](../../crates/zg-engine/tests/csharp_symbols.rs) and a Markdown counterexample. This establishes integration only.

**M1 intelligence outcome.** Demonstrate useful initial evidence on unfamiliar vocabulary, local conditions and exceptions, cross-unit effects and competing interpretations. Include cases with no helper name, cases where following a name wastes work and cases where only newly read source exposes the next dependency. Show better first-response support than matched discovery and simple lexical expansion. Verify targeted investigation separately. M2 owns competitive workflow claims. No general EF, SQL, dispatch, runtime or exhaustive impact guarantee follows.

### How the engine decides what to acquire

1. **Keep the need visible.** Preserve the original question, explicit scope, constraints and selected evidence. Identify a few provisional information roles from caller cues and the material found, such as focal operation, qualification, related definition or alternative. They direct attention. They are neither a decomposition the caller must supply nor a claim that an answer exists.
2. **Use different sources of relevance.** Core lexical and semantic discovery locate likely units. Existing names, scopes, signatures, documentation, heading hierarchy and verified containment help identify useful neighbors. An exact occurrence can nominate a target. Scope differences may instead make a comparison useful. Code-outline owns parsing. Without a provider fact, a nearby condition is text for inspection and a same-name match is a possible link.
3. **Compare the next contributions.** A missing condition that may reverse the meaning of a visible passage has priority over another similar hit. A relevant independent alternative can be worth more than a second copy of the dominant interpretation. Compare fit to the need, new support, authority, ambiguity, expected work and ability to deliver the result with its prerequisites. Reuse checked material first. Avoid expanding merely because a token is distinctive.
4. **Let new evidence redirect acquisition.** Read an enclosing extent early when it could recover lost context. Reconsider missing support after each bounded acquisition. A newly exposed dependency may justify a further scoped search immediately. A newly found exception may make a previous lead unnecessary. Stop on no useful affordable action, repeated work, exhausted limits or a choice requiring caller judgment. Enforce a finite action allowance even when many tiny results are available. No recursive traversal of every link.
5. **Select for information utility.** Compare groups of mutually supporting passages against what would actually be visible. Protect the focal observation and any qualification required for honest interpretation. Prefer complementary support or a discriminating alternative over redundant high-ranked material. Consider incremental serialized cost, preserve contrary evidence and declare any incomplete dependency. Return exact source, useful derived structure, limitations and handles. No generic sufficiency score.

The [technical specification](RAG-TECHNICAL-SPEC.md) makes these decisions deterministic and testable. An acquired passage can improve the next search even when its full text is too expensive to deliver. A relationship requiring that passage must still expose its support or be downgraded.

### Illustrative interaction

Suppose the question is “When restoring an employee, could an organization total change?” The following is synthetic input, independent of the historical corpus.

```csharp
// Employees.cs, inside Restore
if (wasInactive && countEnabled)
    RecountOrganization(employee.OrgId);

// Totals.cs, inside RecountOrganization
if (org.IsClosed) return;
org.EmployeeCount = CountActive(org.Id);
```

| Moment | What the caller should receive |
|---|---|
| Initial request without a helper name | Two separately located passages, each with its actual path, revision, lines and byte interval. The first preserves both conditions. The second preserves the early return and assignment. The occurrence points to a same-name declaration candidate. |
| A second implementation is in scope | Show both candidate scopes and a possible-target label. If space is tight, disclose additional alternatives as omitted. No definitive call edge, durable write or exhaustive side-effect claim. |
| Caller selects the totals implementation | Expand the chosen declaration or follow `CountActive` under the narrowed scope. Recheck the selected source first. Return new evidence with a pointer to retained support. |
| File changed since the first request | Return a stale-reference gap and offer rediscovery. A new lookup receives a new identity. No reuse by matching line number. |

If the first hit shows only the call, the enclosing read can reveal both the guard and another operation. For “when is recount skipped?” prioritize the guard and the closed-organization return. For “how is the new total computed?” the assignment makes a scoped lookup of `CountActive` relevant within the same request. Under a tight limit keep the qualified assignment and an explicit missing definition. No candidate link becomes a proven execution path.

A successful response can expose a condition the caller never knew to ask for. It cannot establish deployment, database state, liveness or the correct business conclusion. Even when no caller follows up, the initial context must be useful.

## 8. Integrity, limits and failures

Every additional lookup inherits the caller's access and scope. Recheck original material on reuse. Retain the observation of each read and report mixed views. Never infer a snapshot from a generation, or semantic truth from matching bytes. Unknown, unavailable, ambiguous, stale, incomplete and unauthorized have distinct dispositions.

One finite allowance covers the request, including failed work. The caller or host accounts for cumulative investigation cost. A policy can stop earlier. One round, two leads and fixed passage counts are controls only. The [technical specification §6](RAG-TECHNICAL-SPEC.md#6-verification-observations-and-resource-accounting) defines accounting, admission and safe failure.

The [Core carry-forward findings](../audits/independent-architecture-assessment-20261227.md) have limited roles. F04 belongs to the additive delivery contract. F06 requires honest observations and revalidation. F03 warrants measuring repeated recall. F02 projection is relevant only if attributed payload cost dominates. None requires redesigning Core.

## 9. Traceability and generic reuse

| Owner target | M1 design | Falsifying check |
|---|---|---|
| C1 discovery | Existing lexical, hybrid and structural routes retain the need and observed names. | A question without identifiers requires the caller to guess the implementation, or ordinary exact search pays RAG costs. |
| C2 relationships | Verified occurrence, provider declaration, typed candidate link and alternatives. | An overload, comment, string or inactive branch is called a resolved active call. |
| C3 acquisition | Engine chooses enclosing material, complementary sources or a justified stop before the caller asks again. | All supporting evidence still requires manual follow-up on the chosen positive fixtures. |
| C4 context | Select complementary support and required qualifications under a common limit. | A long parent counts as delivered while its decisive condition is invisible. |
| C5 trust | Revision-bound intervals, provenance and scoped failures. | An edit, rename, BOM shift or changed permission silently inherits validity. |
| C6 interaction | Select, expand, verify, narrow and reuse prior passages through the same operation. | The caller must reconstruct byte offsets, restart discovery or repeatedly pay for unrelated content. |

**Early non-code probe.** Give the same assembly and follow-up logic a Markdown leave policy, definition, exception, prior edition and missing appendix. Use current heading/scope metadata and verified text. A literal section mention can lead to a scoped heading search. Only a provider with link semantics may assert link resolution. Require the applicable edition, visible exception and explicit missing appendix. A duplicate heading must force alternatives. If this requires a dummy symbol, function body or new selector, revise the common contract before it spreads.

**M3** requires independent non-code tasks through real extraction, acquisition, rendering and recheck. A fixture probe alone will not qualify documents. A future page region, table cell or log event needs a provider-owned locator, revision, extraction lineage and way to recover the original. Label converted text and OCR as derived. With no trustworthy mapping, withhold original-source verification.

**M4** can connect a documented feature flag, a configuration key and a guard in code. An exact shared spelling is a lead. A supported link needs applicable version, namespace and source support at both ends. Conflicting defaults and inaccessible environments remain explicit. A correlation identifier in logs similarly supports association within scope, never causality. Add providers only for demonstrated tasks. The same acquisition, evidence and budget rules apply across formats.

## 10. Integration boundaries and parallel work

Acquisition, context, interaction and qualification can work independently against the same observation and result contracts. The engine owns the seams and evidence checks. See [technical specification §3](RAG-TECHNICAL-SPEC.md#3-ownership-and-handoffs). Core and parser remain independent. The absence of a structural fact limits the claims ZG can make. It does not prevent source-based retrieval.

The proposed additive capability has no new persistent data. Withdrawal means disabling exposure and preserving existing tools, formats and client behavior. Any required breaking interface, storage or provider change returns to the owner.

## 11. Qualification and competitive value

The differentiator to test against **ripgrep plus reads** is the work saved going from unfamiliar vocabulary to a decisive source pair, including finding an unmentioned dependency, preserving its guard, exposing uncertainty and rechecking it after an edit. Exact lookup remains a control where extra machinery may be wasteful.

Against a **Docling-based stack**, the claim to test is retrieval across meaningful units after conversion. Can the caller recover the applicable clause, exception, definition and missing reference, verify the originals and extend the result across formats at lower total effort? Give the comparison stack its supported structure, retrieval, reranking and navigation. Pin converter, OCR, chunking, index, models, versions and access. Separate common-input retrieval from end-to-end conversion costs. Compare only overlapping formats. Neither comparison is a superiority claim.

The [qualification contract](RAG-TECHNICAL-SPEC.md#10-verification-and-qualification) separates mechanism correctness, first-response information utility and complete investigation value. No benchmark or downstream model is required to review this design. No workflow or competitive claim can be made from replay alone.

## 12. Material owner decisions

**No open algorithm choice blocks the handoff.** The [initial decision rules](RAG-TECHNICAL-SPEC.md#4-choosing-the-next-useful-acquisition) and [minimum witnesses](RAG-TECHNICAL-SPEC.md#minimum-honest-witnesses) apply until evidence warrants a change.

| Architectural invariants | Adjustable initial policies |
|---|---|
| Caller owns judgment. Engine acquires complementary evidence under one finite allowance. | Cue vocabulary, action order, turn sharing, reservation comparison and trial limits. |
| Generic identities and provider authority, checked source, honest omissions, no invented binding or snapshot. | Window sizes, eligible compact and expanded forms, request-local retention and eviction. |
| One engine result and dependency-aware delivery. Direct search and Core contracts remain intact. | Group tie-breaks, query grouping, optional probe count and interface spelling. |
| Independent engineering checks, diagnostic evidence and substantiated competitive claims. | Representative workloads, calibrated host limits and numerical decision margins. |

Two decisions remain at their actual boundaries. Before public exposure, review the additive Rust and opt-in MCP schema and whether a host requires previously issued references only. The specified default treats references as untrusted locators and independently authorizes every read. Before formal claims, confirm the deployment profile, concurrency and materiality margins. Neither decision prevents offline engineering. Safe access, compatibility and controlled resource use are required regardless of policy.
