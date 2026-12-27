# RAG architecture proposal for owner review

**M0 · 2026-12-27 · Proposed, unvalidated.** This is a design decision for review. It grants no implementation, interface, migration or release approval.

## 1. Decision in brief

**Give the engine responsibility for the next useful lookup when the source itself suggests it. Give the caller control when the next step requires judgment.** For example, a request about restoring an employee should be able to surface the condition around a restore operation and the definition of a helper mentioned there, even if the question never named that helper. If there are two implementations, show the distinction and let the caller choose a scope. Neither source proves what ran.

I recommend a single opt-in engine operation with two ways to start it, from a need or from prior evidence. Reuse Core discovery. Inspect a bounded set of results for a missing context or reference, acquire a complementary passage, verify the sources and return one organized result with usable follow-up references. For M1 allow **one source-driven expansion round per request**. A follow-up can open a passage directly or start another bounded inquiry. No mandatory conversation state, new index, new ranker or generative model.

This solves two different problems. An engine that only issues better addresses leaves discovery of the second source to every caller. A fixed initial compilation cannot know which overloaded implementation, policy version or deployment the caller means. The hybrid must demonstrate value on **both** the initial response and the complete investigation. If added work fails to buy that value, narrow or revise the capability before shipping.

### Authority and baseline

- **TARGET** comes from [RAG-PRODUCT](RAG-PRODUCT.md) and the [roadmap](RAG-ROADMAP.md). [Product](../../PRODUCT.md) and [design](../../DESIGN.md) record product and observable commitments. [Architecture](../../ARCHITECTURE.md), [engineering](../../ENGINEERING.md) and [performance](../../PERFORMANCE.md) retain ownership, change control and qualification respectively. See the [subsystem contract](../specifications/subsystems/retrieval-context-rag.md) and [ADR 0009](../decisions/0009-canonical-knowledge-authority.md). This proposal does not override them.
- **CURRENT** below is source inspection at local `main` `1d71601274ac93a05489f5083476699eaa47edba`. At entry the local tracking ref matched, one worktree was registered and only `AGENTS.md.bak` was untracked. No fetch. The diff from `7004015efa3fe5e8368526106f32f120ac8e5f29` is documentation and repository guidance only. Core is complete for this campaign. The [release backlog](../release/CORE-QUALIFICATION-BACKLOG.md) remains open.
- **Historical** observations come from Astra's *Independent RAG Architecture & Research Assessment* (27 December, §§2–14), its cited records and the separate local research record `eb207e48:docs/rag/phase0-agent-facing-evidence-20261227.md`. That research commit is outside this checkout's main history. Its offline preflight did not establish downstream lift. The [Core findings ledger](../audits/independent-architecture-assessment-20261227.md) covers a different assessment.
- **Inference** denotes the judgments below about likely costs and value. All proposed behavior, sizes, criteria and examples are unvalidated. No benchmark, runtime or installed artifact was exercised here.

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
| **Bounded engine acquisition plus caller direction** | Exploits information learned after discovery, preserves uncertainty and enables cheap correction without durable state. | One extra search round can still be wasted. Missing anchors or weak structure limit utility. Select this and measure both displacement and effort saved. |

Structural providers, ranking and graphs are independent choices inside these approaches. A few typed links in one response already express a small directed graph. A persisted reverse index could pay for repeated high-fanout incoming-reference questions if query-time alternatives miss the resource envelope and a provider can maintain endpoint identity through edits. It would add invalidation, storage, recovery and migration obligations. ANN navigation and an optional native graph feature provide no source semantics. Defer persistence.

If correct units are consistently absent, inspect coverage, extraction and scoped recall first. If acquired support is repeatedly displaced, compare a different assembly rule on the **same** pool before changing ranking. If binding errors dominate, request a scoped fact from the parser owner. A reranker, deeper adaptive retrieval or learned representation earns a place only with incremental task value after CPU, residency, update and maintenance costs. Stop adding mechanisms when the product gates hold.

## 5. One request, one engine owner

**Proposed physical boundary.** Add a typed operation on `ZvecGrep` after approval. Use the existing `EngineService` to coordinate a private retrieval pipeline in `zg-engine/src/pipelines/`. The names below describe responsibilities, not new public types or mandatory modules. [ADR 0003](../decisions/0003-engine-api-and-boundary-adapters.md) governs dependency direction.

```text
caller need or prior reference
    → adapter → typed engine operation → validate scope, capabilities and limits
    → indexed discovery or referenced source
    → inspect units and identify missing support
    → zero or one additional round of scoped lookups
    → source verification → organize and bound actual passages
    → canonical result → adapter → visible context and references
                                         ↓
                            caller decides whether to continue
```

| Owner | Exclusive responsibility | Handoff |
|---|---|---|
| Integration owner in engine service, boundary in `src/api/` | Request validation, one work allowance, cancellation, Core admission, reference checks, errors, final limits | A scoped need to acquisition, a read allowance to evidence, a delivery allowance to assembly |
| A, private acquisition logic | Use indexed search and available structural metadata, choose follow-up anchors, record reasons and exclusions | Ordered source candidates, original route/group and read observation, proposed intervals, relation support dependencies and unresolved gaps |
| Evidence owner in `zg-engine` | Reuse current path, hashing, coordinate and range checks. Share the existing implementation privately if tighter accounting requires it. | Checked passages or typed gaps, with measured consumption where available |
| B, private context logic | Pure selection and grouping over checked material, deduplication, explicit omissions and source references | One ordered result. Groups point into it. No I/O, secondary ranker or transport policy |
| C, engine presentation and real adapters | Engine owns canonical content and continuation semantics. MCP owns schema, consent and delivery. Daemon owns resident dispatch, protocol owns wire compatibility. | Same meaning across transports. Adapters cannot independently select, widen scope or read files |
| Q, tests and evaluation | Capture stage identities, final rendered payload and host-visible transcript, check against independent source and resource records | No labels, fixture answers or scoring rules enter the engine |

Use the owning types in process. The handoffs describe information that must survive, without a second copy of every Core row. Existing retrieval order and `ContextResult` stay intact. The new operation chooses which **additional source passages** to acquire and deliver under its own reviewed contract. It never changes the score of an existing hit or installs a second selector in ordinary search.

The smallest integration risk to settle is whether the existing indexed hits contain enough distinctive anchors and whether their coordinates can be converted into safe source reads. Before adopting a public shape, replay fixed hits against original files, including a truncated owner, an omitted hash and duplicate targets. If the excerpt hides the lead, measure the loss separately from ranking. The smallest alternative is an earlier bounded enclosing read under the same allowance. If even that lacks a trustworthy lead, require an explicit gap or a provider fact.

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

**Scope proposed for review.** Start with indexed UTF-8 C# workspaces, existing declarations and plain source. Support discovery without known identifiers, local understanding and one outward lookup for a named helper. Cover duplicates, missing evidence and misleading text. This exercises the existing [C# foundation](../../crates/zg-engine/tests/csharp_symbols.rs) and historical failure cases without requiring EF, SQL binding, receiver analysis, executable branch classification or general impact analysis. Use a Rust fixture as a portability check. C# is the suggested starting point because it exercises declaration lookup, conditions and ambiguous external effects in one familiar workload. Other languages keep today's behavior.

### Acquisition policy

1. **Select the path.** Leave exact search on its existing route. For a context request use one existing indexed search with the caller's scope and allowed routes. Use hybrid discovery when requested and available, FTS for lexical-only needs. Preserve the original need and explicit names. Do not send source-derived text to a remote model during expansion.
2. **Locate the seed.** Visit the globally ordered hits. Prefer an explicit selected reference when supplied. Keep the first admissible primary passage with declaration identity and its enclosing range when known. If a short passage cuts off that unit, request the complete enclosing extent where it fits. For a large unit keep a contiguous region around the match with visible boundaries and a way to request more. Never infer a complete branch from that window.
3. **Look for missing support.** Inspect the actual indexed excerpt first. A request for more surrounding source is a verification-batch read and cannot supply new leads until follow-up. In the bounded seed text, prefer an explicit requested target, then a provider reference if present, then distinctive identifier occurrences. For the initial code fallback, consider identifier tokens immediately followed by an opening parenthesis after whitespace. Ignore the seed's own declaration name and common language keywords. Prefer names absent from the current declaration set, then longer names, then source order. Preserve spelling. This is a cheap lexical lead, including in comments or strings. It establishes neither valid syntax nor a call.
4. **Spend only on new evidence.** If a matching declaration is already present, use it. Otherwise submit up to two distinct leads as separate local FTS groups with symbol preference, inheriting filters. Validate exact name against declaration metadata and retain the originating occurrence. Use this bounded top-k path in M1 instead of enumerating every declaration. An exact declaration name supports a declaration fact only within the provider’s scope. A sole returned match is still a candidate for the occurrence. With multiple matches retain distinct scope/signature choices and flag ambiguity. Never choose a binding on rank alone. Missing metadata permits text evidence only.
5. **Stop and verify.** End on no actionable lead, repeated target, exhausted allowance, ambiguity requiring caller scope or completion of the round. No recursive search from new hits. Indexed text may guide this speculative local lookup. Batch the chosen source spans and their supports for verification before delivery. Discard stale seeds and any dependent connection. Independently useful checked passages may survive with a gap. Do not silently replace a changed file with current bytes.
6. **Compile once.** In primary order take the focal passage and its available enclosing context, then new supporting material before unrelated lower-ranked hits. Keep scope distinctions, qualifications and contrary alternatives together. Within a role use Core order, then relative path and offset for ties. Merge overlapping intervals only on identical source, revision and access scope. Preserve the original locator mapping. Do not bridge hidden text or deduplicate by similarity. If a unit would displace the essential pair, use a marked, smaller contiguous excerpt or give a gap and reference. Never splice control flow into a new apparent statement.

The selection rule is deliberately falsifiable. On questions with a known missing helper, a delivered pair should improve support over the same visible budget spent on the seed list. On purely local questions the extra search may add noise. Record that displacement and the cost of unsuccessful probes.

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

A successful response can expose a condition the caller never knew to ask for. It cannot establish deployment, database state, liveness or the correct business conclusion. Even when no caller follows up, the initial context must be useful.

### Interaction and delivery

Propose one versioned opt-in capability on the typed engine and MCP for M1 with discovery, inspect, follow and verify intents. Use the same operation in direct and resident MCP. Keep existing search, tool profiles, CLI output and daemon peers compatible. Advertise the extension only to opted-in clients with matching capability support. A separate CLI convenience surface can follow demand. An old peer returns explicit unavailability or retains its original tools.

Issue a portable, versioned reference carrying workspace binding, source-relative identity, expected digest, original interval and applicable scope. The client passes it back unchanged. Let a host display short local aliases. Treat every field as untrusted. A reference conveys no authority. Re-resolve access independently under current policy and intersect with the request. If access depends on prior issuance, use a validated host mapping or reject the request. A self-asserted project or path is insufficient.

For an inspect request, read the chosen unit or bounded adjacent detail. For verify, check identity and the cited content without forcing a repeat delivery. For follow, reuse the same acquisition policy starting from the chosen passage. Accept a bounded list of already-held spans. Suppress only exact covered intervals after checking identity and only when the caller retains the text. Allow explicit redelivery. Never suppress a changed passage or an indispensable qualifier silently. This saves output where safe. Source rechecks can still cost I/O.

Return one canonical ordered body with references, distinct source and derived fields and compact gaps. Charge labels, escaped content, alternatives and references to a separate serialized-size limit. Reserve room for status before selecting material. If a renderer cannot preserve a passage, reduce the engine selection at a complete boundary or fail explicitly. Grade only what the host makes available to the caller.

## 8. Integrity, limits and failures

### Scope and freshness

Apply existing [workspace and authorization rules](../specifications/subsystems/workspace-config-authorization.md) before every operation. Keep the resolved root, scan exclusions, filters, model permissions and read scope through expansion. Reject absolute, escaping, symlinked, excluded and unauthorized reads, including altered references and path changes between validation and opening. Require a safe open under the authorized root for public evidence access. Existing component checks alone are insufficient evidence of race safety. Treat source as data. No source execution, network link following, default upload or logging of private text, credentials or raw handles.

Use [Core read and publication rules](../decisions/0004-workspace-index-ownership-publication-recovery.md). Respect the requested refresh barrier through the existing coordinator. Never initiate an unrequested build, migration or model change. Keep the actual observation of each search. Published readers can see the old generation during rebuild staging. Eligible Off/Background reads can borrow an updating writer. Wait uses normal admission after refresh, subject to watcher delivery limits. Release leases between independent calls. Recheck scope and identity at each join. Report mixed views and never combine conflicting revisions of one source as a single fact. Even successful per-item checks have different observation times.

For text, use half-open on-disk UTF-8 intervals. Map decoded ranges exactly once. The indexed content target already accounts for a UTF-8 BOM in mapped text ranges. Never apply that adjustment again to the excerpt or assume the entity range has the same coordinate basis. Require byte equality for the matched excerpt within its reread extent. Derive lines from the verified original. Unknown hash, untranslatable coordinates, unsupported encoding or a changed digest preclude verified delivery. Keep such leads explicitly separate or omit them with reasons. No fuzzy relocation.

### Budget ownership

Proposed **M1 trial envelope** for small C# investigations, subject to offline feasibility and later owner review. These are design inputs, independent of historical pack defaults.

| Dimension | Proposed bound and accounting |
|---|---|
| Discovery | One primary group, at most eight hits. Up to two local follow-up groups with four hits each in one further round. At most two seed units inspected for leads. No recursive fan-out or automatic retries. Count executed routes, repeated top-k calls and model batches separately. |
| Source acquisition | One verification batch per initial response, at most 16 spans in eight files, up to 64 KiB of intermediate excerpts. Inherit Core's source-read policy. Count whole-file hashing, failed reads and overflow probes separately from snippet bytes. |
| Delivery | Up to eight passages, 12 KiB total unique source text and 32 KiB serialized result including references, warnings and metadata. Use the smaller caller limit. Reject an envelope too small for mandatory status. No token guarantee. |
| Follow-up | At most eight incoming references per call, including prior receipts. The host owns any investigation-wide allowance and passes remaining limits. Charge verification, all attempts, repeated deliveries and failed operations. If no trusted accumulator exists, claim per-call bounds only. |

Enforce limits before scheduling and allocation wherever possible. Bound query and reference lengths, model concurrency and queued work. Use existing blocking workers. Check cancellation and the remaining deadline around stages and between file reads. Do not promise interruption inside an indivisible native call. Release owned work on stop. Keep only request-local data and release duplicate group content promptly.

**Feasibility constraint.** An output limit cannot bound all internal reads. Core's freshness check may itself read a changed file. `assemble` has a fixed acquisition policy, with an overflow probe, and does not return exact I/O consumption or take a cancellation token. Do not reset a source budget by splitting into batches. For a tighter requested cap, reject unsupported limits unless the evidence owner can enforce them. If strict accounting or safe opens require a shared internal reader change, bring that minimal dependency to review. Do not duplicate the reader in RAG. Attribute actual work independently in qualification.

| Condition | Observable disposition |
|---|---|
| Invalid request, denied operation, unavailable required model, incompatible store, unsafe recovery or cancellation | Typed engine error carried through the adapter. No fabricated empty success or silent change of route. |
| Authorized search with no hits | Empty within stated scope, route and read view. No exhaustive absence inference. |
| Optional structure unavailable, missing target, ambiguous spelling, partial index, stale source or exhausted expansion allowance | Return usable checked evidence with scoped gaps, alternatives and an explicit stop reason. If all attempted checks fail, report failed verification, distinguish it from zero matches. |
| Incomplete support after assembly or transport | Mark the loss and remove dependent assertions. On unrepresentable mandatory status or unsafe truncation fail delivery. Unknown host clipping invalidates a visibility claim. |

The [Core carry-forward findings](../audits/independent-architecture-assessment-20261227.md) have limited roles. F04 belongs to the additive result budget. F06 requires honest observations and revalidation. F03 warrants measuring repeated recall across requests. F02 projection is relevant only if attributed payload cost dominates. None requires reopening Core now.

## 9. Traceability and generic reuse

| Owner target | M1 design | Falsifying check |
|---|---|---|
| C1 discovery | Existing lexical, hybrid and structural routes retain the need and observed names. | A question without identifiers requires the caller to guess the implementation, or ordinary exact search pays RAG costs. |
| C2 relationships | Verified occurrence, provider declaration, typed candidate link and alternatives. | An overload, comment, string or inactive branch is called a resolved active call. |
| C3 acquisition | Engine supplies enclosing material and a new target before the caller asks again. | All supporting evidence still requires manual follow-up on the chosen positive fixtures. |
| C4 context | Preserve focal passages, conditions, dependencies and omissions under a common limit. | A long parent counts as delivered while its decisive condition is invisible. |
| C5 trust | Revision-bound intervals, provenance and scoped failures. | An edit, rename, BOM shift or changed permission silently inherits validity. |
| C6 interaction | Select, expand, verify, narrow and reuse prior passages through the same operation. | The caller must reconstruct byte offsets, restart discovery or repeatedly pay for unrelated content. |

**Early non-code probe.** Give the same assembly and follow-up logic a Markdown leave policy, definition, exception, prior edition and missing appendix. Use current heading/scope metadata and verified text. A literal section mention can lead to a scoped heading search. Only a provider with link semantics may assert link resolution. Require the applicable edition, visible exception and explicit missing appendix. A duplicate heading must force alternatives. If this requires a dummy symbol, function body or new selector, revise the common contract before it spreads.

**M3** requires independent non-code tasks through real extraction, acquisition, rendering and recheck. A fixture probe alone will not qualify documents. A future page region, table cell or log event needs a provider-owned locator, revision, extraction lineage and way to recover the original. Label converted text and OCR as derived. With no trustworthy mapping, withhold original-source verification.

**M4** can connect a documented feature flag, a configuration key and a guard in code. An exact shared spelling is a lead. A supported link needs applicable version, namespace and source support at both ends. Conflicting defaults and inaccessible environments remain explicit. A correlation identifier in logs similarly supports association within scope, never causality. Add providers only for demonstrated tasks. The same acquisition, evidence and budget rules apply across formats.

## 10. Integration boundaries and parallel work

**Dependency order for a future approved change**, independent of branch topology or dates.

1. One integration owner closes the minimal common contract first. Freeze examples for identities, coordinates, evidence versus derived data, link dependencies, gap codes, budget units, ordering and compatibility. Include a C# pair and the Markdown counterexample. The integration owner alone reconciles shared engine types, service entry points and protocol negotiation.
2. A can exercise Core discovery and lookup on known workspaces. B can compile frozen candidate and checked-passage fixtures with forced omissions. C can test the same result and follow-up contract through adapter doubles and existing evidence checks. Q can independently build source oracles, negative cases, cost accounting and capture checks. No track requires downstream model access for these tasks.
3. Join A and the evidence boundary before relying on B's selection results. Integrate B against actual checked passages. Join C to the real engine and then expose negotiated transport support. Q observes every join. Require end-to-end parity and adversarial checks before making the capability available. Parallel preparation never authorizes conflicting edits to Core ranking, parser, storage or result schemas.

Only the engine integration owner changes shared request/result contracts. C owns transport mappings, A and B own disjoint policy logic, Q owns independent expectations. Missing extraction facts are requests to the extraction owner. Until supplied, report unsupported behavior. No campaign dependency on new parser features.

**Compatibility and rollback.** Compare ordinary search order, result bytes, route selection, auth, cancellation and startup against the pinned baseline. Exercise old/new clients and daemon versions in both directions under the [interface contract](../specifications/subsystems/interfaces-daemon.md). Do not advertise unsupported operations. Disable the additive capability or revert its isolated integration if integrity, cost or compatibility fails. Existing clients keep existing search. No persistent RAG state, index rebuild, model rollback or experimental environment switch is needed.

## 11. Qualification and competitive value

The differentiator to test against **ripgrep plus reads** is the work saved going from unfamiliar vocabulary to a decisive source pair, including finding an unmentioned dependency, preserving its guard, exposing uncertainty and rechecking it after an edit. Exact lookup remains a control where extra machinery may be wasteful.

Against a **Docling-based stack**, the claim to test is retrieval across meaningful units after conversion. Can the caller recover the applicable clause, exception, definition and missing reference, verify the originals and extend the result across formats at lower total effort? Give the comparison stack its supported structure, retrieval, reranking and navigation. Pin converter, OCR, chunking, index, models, versions and access. Separate common-input retrieval from end-to-end conversion costs. Compare only overlapping formats. Neither comparison is a superiority claim.

### What would count

| Gate | Proposed evidence and decision |
|---|---|
| M1 deterministic integrity | On every supported fixture reconstruct each visible interval independently from the original. Zero unauthorized reads, false verifications, fabricated supported links, silent critical omissions or limit violations. Exercise Unicode, BOM, CRLF, huge units, changed bytes with unchanged size/time, deletion, path replacement, concurrent refresh, stale handles, cancellation and transport clipping. Any critical defect blocks release. |
| M1 integrated usefulness | Require a real indexed first response with an unrequested complementary definition and preserved condition on positive fixtures from multiple source groups. Require ambiguity and unsupported cases to remain qualified, a successful targeted follow-up, and an edit to invalidate reuse. Demonstrate the first-turn gain against search and an equal-output discovery-only control. Check an agent-directed read-only variant and first-response-only variant on the same tasks to isolate where value arises. |
| M2 code differentiation | On a preregistered representative cross-file family, propose **at least 10 percentage points more grounded task successes** with total inference tokens and task wall each at most 10% higher, **or at least 25% fewer total inference tokens** with success within 3 points of baseline or better and wall at most 10% higher. Meet the selected test against both deployable controls. A smaller or uncertain effect supports no differentiation claim. |
| Guardrails | Predeclare the primary comparison and direction. Require paired 95% intervals to support the chosen margins, with repeated trials clustered by task and related repository groups accounted for. Require no material loss in local understanding, negatives or ordinary search. Proposed limits are at most 3 points success loss per family and 5% p95 slowdown for unchanged search. Report critical omission and unsupported-claim rates separately. |
| Local resource envelope | For the small-workspace CPU profile propose zero extra persistent storage, no new resident model and at most 128 MiB additional peak PSS per active request versus current ZG at concurrency one. Record CPU time, absolute p50/p95, retained memory, I/O, concurrent load and build/update amortization. Freeze host, corpus size, absolute time and concurrency limits before qualification. Exceeding the declared envelope blocks that profile. |
| M3 and M4 | Repeat integrity and meaningful workflow comparisons independently on the second domain and mixed tasks against deployable composed alternatives. Require reuse of the shared contract, provenance across conversions and independent evidence of benefit before expanding claims. |

These are proposed review thresholds for the named profile. A double-digit success improvement should change roughly one outcome in ten. The efficiency alternative must save a substantial share of total inference after follow-ups. Select a feasible primary branch using pilot headroom before freezing the test. Do not apply token thresholds to human workflows. Evaluate those by timed, correct evidence acquisition with comparable access.

### How to keep the comparison informative

- **Gold and losses.** Freeze required claims, acceptable alternative sets of jointly sufficient passages, forbidden assertions and authority limits. Count a supported claim only when one complete valid set is visible. Track eligibility → indexed unit → candidate → acquired and checked passage → selected interval → rendered output → host-visible text → grounded use. Separate first response from cumulative delivery. Attribute losses using the same source/revision coordinates. Report noise, duplicates, false links, displacement and newly useful support per extra lookup. No gold terms at runtime.
- **Controls.** Pair native tools including `rg` and read, the same tools plus current ZG, and those tools plus proposed ZG. Permit realistic reformulation in every arm. Match task scope, access, agent, model, effort, cache policy, budgets and allowed actions. Include exact, unfamiliar-vocabulary, local, cross-file, misleading and unanswerable cases. Blind grading where possible, independently adjudicate disagreements and verify model identity and actual delivery before claiming agent outcomes.
- **Accounting.** Include failed calls, retries, child work, sequential rounds, unique and repeated source bytes, wire bytes, visible tokens, total input/output/reasoning and cache usage without double counting. Keep retrieval time distinct from harness and task wall. Report both cold and amortized costs at a named usage volume. Record source, executable, loaded SDK, model, index type, corpus, configuration, host pressure and run order per [performance guidance](../../PERFORMANCE.md).
- **Validity.** Use historical sets for regression. Separate pilot, development and fresh independent test by source family. Check headroom and uncertainty on pilot only. Aggregate from all valid frozen tasks. The current [SWE-QA summary](../../benchmarks/swe-qa-bench/zg_bench/metrics/summary.py) filters on observed token and judge changes. Never use that filtered aggregate for the primary result. Preserve tool-use failures as outcomes. Predefine invalid infrastructure runs, record missing telemetry, distinguish null from underpowered and reproduce the primary result independently.

The shortest informative comparison uses the integrated slice on the same task families with those three deployable controls. Offline replay can establish integrity and locate losses before agent access exists. It cannot establish downstream success. If the integrated design falls short, identify the dominant lost evidence or cost first. Change a mechanism only when that diagnosis predicts a better result. No general restart of prior experiments.

## 12. Owner review

| Material decision | Recommendation and uncertainty |
|---|---|
| Scope of M1 | Approve C# local conditions and one outward helper lookup with a Markdown probe. The key uncertainty is whether lexical leads plus outline metadata produce enough correct complements without receiver resolution. Requiring resolved impact would introduce a separate provider dependency. |
| Product boundary | Approve bounded proactive acquisition and direct follow-up as peers. Keep task decisions external. Revisit depth only if a second predictable step is repeatedly left to callers. |
| Public exposure | Review an additive typed operation and opt-in MCP capability for direct and resident use. Decide whether a dedicated CLI surface is required at first release. Exact schema, protocol version and any shared evidence-reader change require separate compatibility review. |
| Qualification | Confirm the target workload, resource profile and materiality criteria before a detailed verification plan. Generic and mixed claims remain separate gates. No owner decision on a graph, new model, parser upgrade or storage migration is needed to assess this proposal. |

**Review stops here.** The architecture recommendation is pending. Detailed execution planning, source changes, runtime work and qualification remain outside this pass.
