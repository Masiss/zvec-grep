# RAG intelligence pipeline and technical specification

**Implementation handoff · 2026-12-27; implementation status updated 2026-12-30.** The accepted architecture defines the foundation; this specification remains the behavior and test authority. The typed ZvecGrep::retrieve capability, default-off opt-in MCP tool, and direct/resident delegation are implemented and Linux-runtime-tested. This is an internal integration checkpoint, not public deployment or product acceptance; stable runtime and indexed data remain unchanged while an experimental runtime is installed side by side for client validation. See RAG-IMPLEMENTATION-COVERAGE-20261230.md for completed behavior and explicit gap dispositions. Formal qualification remains separate.

For design review, start with [acquisition](#4-choosing-the-next-useful-acquisition), [selection](#5-selecting-context-by-marginal-information) and the [worked traces](#8-worked-traces-and-counterexamples). For integration, see [interface semantics](#2-engine-and-adapter-contracts), [ownership](#3-ownership-and-handoffs), [verification and limits](#6-verification-observations-and-resource-accounting) and [transport](#7-transport-and-compatibility). [Economics](#9-economics-and-calibration) and [qualification](#10-verification-and-qualification) identify what remains unmeasured.

## 1. Scope and constraints

A caller can ask a question without naming a file. ZG returns original passages organized around the question, what connects them, what was checked and what is still uncertain. The caller can select, inspect, verify or continue from that result. The engine may pursue new information within the same request. It never chooses a business hypothesis, decides runtime truth or produces an answer.

M1 uses existing indexed C# and UTF-8 source. Markdown exercises the same contracts early. Preserve direct search, existing context ranking and output, model defaults, storage, indexing, authorization and parser ownership. No mandatory extra model, permanent graph, server session, extra collection, environment switch or dependency on a future parser. The [retrieval specification](../specifications/subsystems/retrieval-context-rag.md) remains authoritative for existing behavior.

**Implementation boundaries**

- Invariants hold under every policy. They include authorization, source fidelity, explicit uncertainty, one cumulative work allowance, deterministic selection on equivalent observations and bounded output.
- M1 must acquire and combine complementary information. The starting rules in §§4–5 are replaceable, testable choices. No caller-visible contract specifies hop count, token pattern, weights, language-specific roles or tool count.
- The foundation control restricts expansion to one round and two leads. Keep the control in tests or the evaluation harness. Shipping multiple rankers or historical research switches would violate the design.

### One generic computation

The common operation is **seek a missing contribution to a source-backed result**. A missing contribution may be local context, a definition, a constraint on applicability, a connecting fact, a counterexample or information distinguishing alternatives. These are reasons to retrieve. They do not certify meaning. A generic loop needs only three decisions.

1. Which possible observation would change the useful context for this need?
2. Can that observation be obtained, checked and used within the remaining authority and cost?
3. Which combinations of observed material preserve the most important distinctions when delivered?

There is no separate answer planner, graph builder, post-hoc verifier model or independent compression model. The service owns state changes. Discovery, checking and selecting operate on one evolving set of observations.

## 2. Engine and adapter contracts

Propose one additive typed operation, `ZvecGrep::retrieve(RetrievalRequest) -> EngineResult<RetrievalResult>` (async), with separate versioned opt-in MCP exposure. Names are provisional. Do not extend existing exhaustive result enums or reinterpret `ContextOptions.limit`. The public shape should be frozen only after fixture and compatibility review.

| Request part | Meaning and validation |
|---|---|
| Scope | Explicit workspace root at external boundaries. Resolve by Core. Reuse indexed `QueryFilter` semantics. An explicit scope or selected source can narrow current permissions. Never concatenate ordered include rules as a substitute for intersecting scopes. Reject unrepresentable restrictions. |
| Discover | Nonempty need, optional known anchors and optional emphasis such as conditions, effects or comparison. The common path works without hints. Preserve caller wording. |
| Inspect | A reference and requested extent such as cited passage, enclosing unit or neighboring source. Validate the original before widening within permission and limits. No automatic further discovery. |
| Follow | A reference and optional refined need, anchor or narrower scope. Validate the reference first. Use it as the starting observation. A caller can select a candidate without certifying its relationship. |
| Verify | One or more references and optionally the exact material asserted by the caller. Check source identity, range and supplied material. Return per-reference status without unnecessary source redelivery. Never accept an asserted verification flag. |
| Options | Allowed discovery routes, refresh policy, optional lower limits, optional bounded list of retained references. Engine runtime supplies cancellation and consent context. Never deserialize a grant, internal trace path or trusted counter from a reference. |

Use a tagged action so invalid combinations fail before work. Cap total input bytes, field lengths, filters, references, actions and outputs before allocation. Reject unknown versions and unsupported strict limits. Preserve typed `EngineError` at the service boundary. For valid requests return one result with the following components.

| Result component | Semantics |
|---|---|
| Status and stop | Distinguish useful result, partial, empty within scope and failed evidence checks. Stop reason records no new useful action, caller choice needed, coverage or capability limit, or exhausted allowance. A successful result is never a declaration of answerability. |
| Scope and observations | Effective scope, permitted routes actually used, observed coverage, per-search view and generation when available, freshness and refresh disposition. Keep unknowns explicit. Record different observations separately. |
| Passages | Ordered unique source intervals with local IDs, revision, locator, original content, verification observation, enclosing unit when known, omitted sides and usable references. Unit and excerpt locations are separate. |
| Groups and links | Refer to passage IDs, distinct derived metadata, alternatives and support intervals. Every relationship records direction, kind, authority and relevant scope. State whether evidence is included, retained by caller or omitted. |
| Gaps and usage | Stage, subject, reason, known limits and safe continuation. Report applied limits, actual counted work, omitted counts where known and telemetry coverage. No invented zeroes. Coalesce repeated reasons under bounded metadata while preserving affected support status. |

**References.** Start with a versioned self-contained locator encoding workspace binding, relative source, revision, interval, permissible extent and original scope description. An opaque encoding is only a convenience. Treat it as a fresh, untrusted read request on every use. Validate current workspace, file eligibility, scan exclusions, effective access and filters independently. Derive the enclosing extent from trusted source metadata. Never trust an encoded claim of issuance, original permission or previous delivery. Where a host requires references restricted to previously issued objects, use a host-owned validated mapping or refuse that mode. No lookup by mutable rank or implicit “last result”. Recheck a retained reference before suppressing exact overlap. A lost handle can be replaced by discovery.

**One visible result.** Propose an opt-in MCP tool accepting the same actions. Render one ordered body from the engine result, using relative path, actual covered lines, distinct source boundaries, checks, link status, limits and short labels backed by copyable references. Avoid copying full passages again into group summaries or a second hidden payload. Count the serialized tool result including escaping, handles, status and any structured copy. Test both its decoded contents and the text actually delivered by the host. The engine owns the content decision. The transport defines its encoding and maximum envelope, reports size constraints to the engine and fails explicitly if the agreed result cannot fit. No independent tail clipping.

For retrieval MCP responses, `content[0].text` is the only passage-text body. Versioned `structuredContent` schema 1 carries status, scope, observations, groups, links, passage identity and reference, verification, gaps and usage, while omitting `EvidenceItem` and its passage content. A caller can copy a returned reference unchanged into a later action; the engine reauthorizes and rechecks it. Pi exposes the same typed actions as a native extension tool and uses the experimental CLI bridge without enabling Pi's MCP transport.

## 3. Ownership and handoffs

Paths are relative to [the engine source](../../crates/zg-engine/src/) unless qualified. Proposed new files represent ownership within the existing crate. Use plain records and functions, no public provider framework or parallel DTO chain.

| Owner | Physical seam | Consumes and produces |
|---|---|---|
| Integration I | `lib.rs`, `api/mod.rs`, `pipelines/mod.rs`, proposed `api/retrieval.rs`, [service.rs](../../crates/zg-engine/src/service.rs), pipeline registration and proposed `pipelines/retrieval.rs` | Owns shared types, validation, dispatch, one request state, admission, spend, cancellation, status and error mapping. Calls lower policies. Only I integrates public types. |
| Acquisition A | Proposed `pipelines/retrieval/acquisition.rs` and private domain cue helpers | Reads need, current candidates, checked passages, pending gaps and remaining allowances. Proposes the next bounded action with reason and evidence dependency. Consumes actual observations into the candidate set. No storage handles or surface I/O. |
| Evidence E | Existing [api/evidence.rs](../../crates/zg-engine/src/api/evidence.rs) implementation and its private shared read primitive | Owns safe opens, mapping, hashing, file-read accounting, exact slicing and verification. Preserve existing public functions and error behavior. No second reader in A or C. |
| Context B | Proposed `pipelines/retrieval/context.rs` | Pure grouping, feasibility, marginal contribution, overlap and omission logic. Returns ordered selections and gaps over checked records. No new search or mutation. |
| Interaction C | Engine `presentation/`, [MCP server](../../crates/zg-transport-mcp/src/server.rs), [toolset](../../crates/zg-transport-mcp/src/toolset.rs), [resident operations](../../crates/zg-daemon/src/workspace_runtime/operations.rs) | Owns typed translation, negotiated tools, visible rendering, progress, consent, shutdown and cancellation propagation. Routes all actions through I. |
| Qualification Q | Engine integration tests, MCP parity tests and proposed isolated evaluation fixtures under `benchmarks/` | Independent source reader for grading test fixtures only, stage comparisons, matched controls and accounting. No runtime gold or benchmark-only behavior in production. |

### Shared data

The following are logical records. Borrow the existing owner’s representation whenever possible.

- **Need** retains the question, permissible scope, explicit constraints and prioritized open roles. A role is a retrieval purpose, for example “qualify this passage”. It is never a predicted answer.
- **Candidate** retains source and revision if known, entity/fragment lineage, Core rank within its group, observation ID, distinct unit and excerpt extents, structural metadata, discovery reason and prospective contribution. An unverified candidate can guide local discovery but cannot be delivered as verified evidence.
- **Action** identifies a bounded indexed query, exact interval check or enclosing/adjacent read, its source of relevance, target role, expected scope, estimated work class and required reservation. **Observation** records actual cost, hits or checked passages, gaps and the initiating action. Preserve lineage if two routes find the same interval.
- **Checked passage** binds original content to workspace, relative locator, digest, coordinate space and interval. **Support** records which observation, endpoint, qualification or uncertainty marker must accompany a group. Distinguish a constraint on presentation from a provider assertion of semantic dependency.
- **Selection** contains passage IDs, group membership, relationships, omitted dependencies and costs. Only the final result serializes text. If a required support is lost, downgrade or remove the dependent claim before rendering.

The service retains a bounded set of observations and one ledger. A and B share the same pure computation of which roles and support intervals are already represented. A may ask whether a proposed result could fit. B never calls A. The service invokes Core and E and hands observations back to A. Each processing step has one direction. Only pending proposals need a scheduling pass. Update candidate features by observation delta.

### Domain-neutral identity and provider authority

| Logical value | Required interpretation | M1 and future examples |
|---|---|---|
| Source key | Authorized workspace, source-local identity and immutable revision for an observation. Distinguish the version of the material from index observation and extractor version. | Relative file path and whole-file hash for M1. A future record stream may need partition, epoch and sequence. |
| Locator | Tagged, provider-owned address interpreted only for that source and revision. The owner specifies equality, optional containment, safe union and original retrieval. | UTF-8 text intervals in M1. A page region, row with column keys or log record need never become artificial code offsets. |
| Unit | A meaningful location with optional parent, order, role, label and provider facts. May have several source extents. Store indices to existing material. | Declaration, section, table row or event. Do not require names, call direction or contiguous bytes. |
| Link | Origin unit, observed mention if any, relationship kind, target or unresolved target description, support references, authority, applicability constraints and provider identity. | Containment, explicit document reference, possible same-name target or same correlation key within a stated scope. |
| Material | Original source or a labeled derivative with transformation identity, input revision and mapping back to the original when available. | Text bytes are original. A generated outline, converted table or OCR text is derived. Verifying an input file does not verify its transcription. |

Use existing typed metadata variants and small private functions for concrete capabilities. No new trait registry is needed for M1. A domain adapter may propose neighbors, mentions or possible targets, label extents, check locator operations and state which facts are authoritative. Extraction owns parsing and resolution. RAG owns when to ask, whether the result is relevant and how to present uncertainty. Absent an overlap operation, deduplicate only proven identical locations. Absent a verifier, the material stays a candidate or a labeled derivative. Never fall back to a guessed address.

Keep content verification and link authority independent. A checked mention and checked declaration allow a **possible target**. A **supported relationship** requires an explicit provider fact or a directly checkable relation such as same-revision containment, with its supporting locations and scope. A future resolver can supply build configuration, source dependencies, version and exact binding kind. Require the matching applicability context and valid inputs before using that authority. Do not promote a match by uniqueness, repeated votes or graph reachability. New provider facts add observations to the same logic.

### Parallel contract boundaries

The integration owner controls shared types and a small, versioned fixture vocabulary. Acquisition can replay sequences of hits, checked intervals and failures against an expected next action. Context can consume those frozen observations and compare exact output without executing search. Interaction can round-trip canonical results and follow-ups through a test provider. Qualification independently reconstructs the original material and scores only what crossed the boundary. The evidence owner verifies coordinate and access rules against temporary sources. Only the integration owner joins those outputs in the engine. No fixture outcome enters the runtime. This separation supports parallel work without duplicate policy owners.

## 4. Choosing the next useful acquisition

### Initialize from the caller

A need entry is a request for one observable contribution. Use the following initial rules in order.

1. Create one primary subject per explicitly selected reference or distinct caller-supplied subject anchor in input order. Deduplicate only identical identity and scope. With neither, create one subject for the whole question. Keep quoted literals as search clues. Do not split arbitrary prose on “and” or assume two labels denote the same thing. An explicit comparison of two supplied anchors or two quoted operands separated by “versus” gives each a subject and creates one comparison entry referencing both. Preserve the original query for joint discovery.
2. Open a focal entry for each subject. Explicit emphasis opens the corresponding requested entries. If no emphasis is given, use the following initial whole-word or contiguous phrase matches outside quoted literals after case folding. Keep all matches in input order. Match the longest phrase at the same position. A cue is a preference for inspection, with lower priority than explicit intent.
3. For an unrecognized question, keep the focal entry and use normal lexical or authorized semantic discovery. Structural incompleteness, competing scopes and newly observed references can still create entries. No semantic rewrite, negation handling or language coverage is assumed.

| Initial cue examples forming the starting list | Purpose |
|---|---|
| when, unless, skip, prevents, exception | Qualification |
| change, changes, write, impact, affected | Possible effect |
| definition, defined, meaning | Definition |
| how, calculated, depends on | Related support |
| compare, versus, which implementation | Distinguishing alternatives |

Apply an unscoped preference to each primary independently. The same term cannot establish which subject it modifies. Keep the original need in provenance. When only one object can be identified for a comparison, keep the other side missing. Do not create a second object by guessing.

Use [Core query normalization](../../crates/zg-engine/src/api/context/request.rs) and [options](../../crates/zg-engine/src/api/context/options.rs). Primary queries already invoke FTS and vector. To request only FTS, omit both primary fields and supply an explicit FTS route. For an FTS-only focal search with a caller anchor, use that anchor as the Core query and retain the original need for entry priorities and follow-up work. Hybrid focal searches keep the original need with the anchor. This also applies to locally derived anchors. Never send source-derived queries to a remote service automatically. Do not import private [ranking features](../../crates/zg-engine/src/pipelines/indexed_search/ranking/query.rs) as a second scoring pipeline.

If a question matches no cue, do not open all purposes. After checking its focal source, repair clipped context, inspect any provider-required reference and seek a discriminator for conflicting targets. A checked exact mention that matches a label in another relevant discovery hit may open incidental related support. A bare opaque identifier alone cannot. For example, discovery may bridge “return to payroll” to `Reinstate` through a semantic hit. The checked label can guide further local lookup. If only FTS is available and there is no bridge, report the limited routes and unresolved need. Do not assume synonymy.

### Generate options from observed gaps

| Missing contribution | Action and relevance evidence | Reject or limit when |
|---|---|---|
| Focal operation without known identifier | Use allowed lexical or hybrid discovery on the unchanged need. Inspect scope, signature, documentation and matched content. Retain competing units if the question is ambiguous. | A route is unavailable or out of scope. Do not fabricate semantic fallback. |
| Condition, exception, fallback or decisive surrounding context | A cut boundary, short excerpt inside a larger extent or nearby return/exception text motivates reading the enclosing unit or bounded contiguous neighbors. Favor the side missing from the observation. | Known surroundings are already covered. For a large unit show omitted boundaries. Preserve uncertainty if the guard may lie outside the window. |
| Complement mentioned only indirectly | Use observed declaration scope, parameter/type spelling, documentation, headings or a distinctive term from the checked passage to find a relevant definition or sibling. Combine with remaining need terms for a scoped FTS probe. Keep the original need available. | Similar vocabulary alone cannot assert a link. Never invent an edge from proximity. Avoid indiscriminate sibling expansion. |
| Outward dependency or possible effect | Prefer an available scoped provider reference. Otherwise use an observed name near the focal material to seek a declaration with matching metadata or a scoped occurrence. Consider a related setting, type or constant as well as a method. | A same-name declaration, even unique in top-k, remains a candidate target. Do not infer invocation, writes, liveness or resolution. |
| Conflict or uncertainty | Compare actual distinct paths, scopes, signatures and conditions. Acquire discriminating passages for plausible alternatives. | If deciding applicability needs caller knowledge, expose choices and stop that branch. Never select a winner just to save bytes. |

Use [persisted metadata](../../crates/zg-engine/src/domain/metadata.rs) as available. Name, kind, scope, signature, visibility and documentation are optional. Markdown supplies heading, level and scope. Extent containment on one checked revision can support a structural fact. Words such as `if`, `throw`, `return`, identifier patterns, comments and strings offer **retrieval cues only**. A text window containing them is never proof of control flow. No body parsing, scope reconstruction, compiler invocation or implicit EF/SQL resolution. If the decisive missing information is a binding, preserve the gap for the parser owner.

### Derive and update entries

Key an entry by primary subject, effective scope, purpose and **target**. A target is the selected unit, an exact scoped label or an unresolved slot belonging to that subject. For a reference include the originating unit and mention location. Keep all contributing observation IDs as provenance. Rediscovering the same target adds no new turn. Attach a discovered unit to the original slot, preserving competing candidates and service history.

| Input event | Deterministic change |
|---|---|
| Discovery group | Attach candidates to the subject that issued it. For a joint group, attach to a named subject only by exact label, selected identity or checked mention. A free-text subject may inspect the first admissible Core hit without vocabulary overlap. A joint hit with no matched anchor remains exploratory. Keep a targeted lookup available for each missing explicit subject. |
| Applicable provider metadata | A clipped hit with a larger owner opens surroundings. An explicit referenced unit or required context such as a heading opens related support for the live target. Exact same-name alternatives with distinct identities open comparison. An absent field contributes nothing. |
| Checked passage | Record qualifying witnesses from §5. Newly exposed text can add a missing side, an explicit exception or reference cue, or competing target. Open a qualification inspection for an observed condition cue in the focal extent. Open a definition or link for a named dependency relevant to an open entry. Mere proximity creates no supported relation. |
| New support requirement | If a proposed form depends on an unobserved witness, attach that requirement to the originating entry. Inherit its subject and purpose priority only for a required dependency. Speculative neighbors never inherit mandatory status. A missing prerequisite blocks the stronger form, not the independent original text. |
| Conflicting scope or revision | Keep alternative interpretations distinct. A revision mismatch invalidates the affected observation and all dependent witnesses. Never use a contested or invalidated link to fill a missing target. |

For M1, domain cues are limited to metadata, exact labels, quoted terms, explicit section mentions and bounded lexical observations. In C# use identifier tokens followed by optional whitespace and `(` as possible references, excluding the focal declaration name and language keywords. Use `if`, `else`, `return`, `catch`, `throw` and preprocessor lines as reasons to retain nearby context. In Markdown use heading scope, literal section or appendix references and words such as “except” or “unless”. Retain condition cues in the same checked local window as potential qualifications. A distant cue elsewhere in a file confers no relationship. These rules do not parse bodies, resolve links or decide liveness.

**State and scheduling are separate.** For each changed entry recompute its evidence state from valid observations. Maintain independent flags for unresolved choice, current blocker and visibility. A closed entry means no more work is presently justified for that operational purpose. It says nothing about semantic sufficiency.

```text
on observation delta:
    invalidate dependent witnesses before attaching new ones
    merge entries by key and update only affected dependencies
    for each affected entry in stable key order:
        witnesses = valid alternatives meeting the minimum in §5
        if the originating observation was withdrawn and no independent origin remains:
            invalidate entry and retire its actions
        else if purpose requires choosing among incompatible live alternatives:
            contest entry, retain each witness, open comparison if possible
        else if witnesses exist:
            mark observed and close this retrieval purpose
        else:
            mark candidate if an admissible location exists, otherwise open
        if still unresolved and no admissible action remains:
            block with reason and preserve uncertainty for delivery
```

Beyond focal needs and their prerequisites, only explicit emphasis or a matching cue grants requested priority. Qualifiers exposed incidentally can still constrain an emitted form. A comparison can close while applicability stays contested. Only a caller constraint or applicable provider discriminator resolves that choice. An unseen qualifier, new alternative or invalidated witness reopens the affected purpose without resetting prior charges. A blocked entry revives only on a new admissible lead, newly satisfied prerequisite or material becoming available through another action. Do not retry a rejected address. Permission denial and stale initiating references remain terminal for that path. On stop, record remaining requested gaps, including unsupported interpretations. Omitted delivery never changes what was acquired. A closed inspection that found no authoritative answer retains that limitation.

### Candidate generation and scope

- Begin with the original discovery group and any explicit distinct subjects. Retain rank within groups. Use the global Core order to break ties across their primary hits. Preserve all route and group references for the same source location. Never compare raw vector and FTS scores across separate calls.
- For a clipped passage consider the smallest enclosing unit first if it fits the remaining read and retained-text allowances. Otherwise choose an adjacent complete-line extent on the missing side. If both sides are unknown, center a contiguous window on the match with explicit omissions. Preserve the original interval. A later extension must add uncovered material. An arbitrarily long line is a marked partial span or a gap.
- Use a small request-local table of already observed exact labels, scope breadcrumbs, mentions and locations. This is a lookup aid over bounded results. Reuse any already checked target before searching. For new leads prefer explicit or provider-supplied labels. For lexical candidates use words from the checked material around the focal interval, including identifiers and exact phrases. Split compound names only for matching the need, preserve the literal for lookup. An occurrence distant from the subject or repeated across many unrelated units needs additional scope evidence.
- If an exact observed label exists, try an in-scope declaration or heading match. For code, use FTS with symbol preference, then check the full declaration name against metadata. Never use page size as a bound on the existing full symbol enumeration. If no label exists but the actor or topic differs from the caller’s vocabulary, combine an observed discriminating term with the still-unrepresented question terms. Prefer a file or section already implicated for missing local details. Use wider **already authorized** scope for links pointing outside it. Recheck filters on results. No synthetic expansion with unobserved business vocabulary.
- Preserve an ambiguity set when several units fit. A same-scope observation may raise priority without granting semantic binding. For competing versions, first look for a version or scope discriminator identified by the caller or provider. Missing applicability knowledge remains the caller’s decision. Mark additional candidates omitted when truncated.
- No derived lead gets a new objective of its own. A newly encountered reference is eligible only if it repairs a dependency, supplies a requested aspect or disambiguates a live alternative. When the only benefit is exploring an interesting neighbor, stop.

### How the need changes priorities

Retain a small set of subject terms and an independent list of requested aspects. Start with explicit anchors, quoted terms and informative words from the need. Match literal names in their original case for identity. Use case folding, word boundaries and compound-name parts only for relevance. Use Core's order as the initial relevance prior. Do not count a match on “exception” or “update” alone as subject relevance.

For each lead record the best available connection to an open subject. In descending order use a user selection or explicit scoped reference, a provider fact tied to that subject, an exact observed term in a checked related passage with corroboration from the question or another relevant unit, and finally a weaker local cue. A lead unrelated to the open subject is ineligible even if popular. Scope and provider authority remain independent of that ordering. Choose a discriminating term by strongest connection, then lowest frequency across distinct currently observed units, then first source occurrence. Count each unit once per exact term. Never promote an isolated rare string merely because it is rare.

For a missing definition, carry its exact observed spelling into the next query. For a missing qualification or effect without a named target, prefer the most specific observed subject term plus the unanswered part of the original need. Remove terms only from this secondary probe. Keep the original group intact. A second search of the same scope with the same normalized terms has no value. If Core discovery produces only vague hits without usable structural or textual connections, return the strongest checkable observations with unresolved needs. Do not manufacture synonyms or call an inferred link verified.

### Operational comparison

**Hard gates.** Authorization, scope, verified identity, required support for an emitted assertion, cancellation, mandatory status space and enforceable allowances cannot be traded for utility. Failing a gate excludes the action or form. A missing qualification can always force a weaker presentation or explicit gap. It never forces an arbitrary-cost search. Perform mandatory input validation and the requested inspect or verify actions separately from discretionary expansion.

**Classify each remaining proposal once per change.** A direct action checks a known extent capable of furnishing a specific missing witness, including the clipped side of a focal unit. A probe searches for an unknown target or inspects material solely to create a further lead. A guessed relationship remains speculative even if its source location is known. Exclude actions with no live entry, duplicate work or no useful deliverable form. Reuse an existing witness without I/O. Merge identical actions across entries. A probe needs capacity for the probe and at least the next required check and a minimal honest presentation. For a stronger form that cannot fit, consider only the explicitly downgraded contribution. Never credit it as complete. If the target size is unknown, reserve the check slot and enforce its byte cap when known. Never promise it will fit.

**Initial scheduling policy.** The former purpose-first order could chase one branch until exhaustion. Apply the following bounded comparison to eligible actions. No learned probabilities, weights or change to Core rank are needed.

1. Prefer live primary needs (focal, explicit, cue-directed and their required prerequisites) over incidental enrichment. Within each class serve the primary subject with the fewest prior discretionary actions, then the least-served entry under it. Break equal-turn ties in favor of direct checks. A new child retains the primary's count. A shared action charges one attempt to each served entry and once per served subject, even on failure. A service turn is an opportunity, never a success credit.
2. **Protect direct work.** Before dispatching a probe, compare its reservation plus minimum follow-on against the least-cost pending direct check for a different live primary need of equal or higher class, including another purpose of the same subject. Check componentwise fit against the same remaining counters, counting shared costs only once. If both cannot fit, defer the probe and run the protected check. Apply this veto even when the probe won the turn comparison. Remove an option for the same witness if the preferred direct form has equal or stronger authority and requires no more of any constrained resource.
3. For competing direct checks that tie on both turn counts and class, prefer the smaller **largest share of remaining capacity** when they cannot all fit. For each enforceable dimension divide its incremental reservation by available capacity and take the maximum. Compare ratios by checked integer cross-products. Omit zero demands and reject positive demand against zero capacity. Include the smallest honest delivery footprint for feasibility, allowing known overlap. Unknown source length requires an enforced read ceiling. The share is a pressure estimate, never a score for truth or relevance.
4. Resolve remaining ties by missing focal witness, required qualification, explicit aspect, comparison, inferred aspect, then supplementary detail. Within a purpose prefer a direct connection to the subject as defined above, completion of a witness set over extra detail, lower reservation pressure, fewer new route calls, then caller order, Core group and rank, canonical source and locator, action kind and literal query. For a shared proposal use its best eligible entry as its scheduling owner and record the others. Never use completion timing as a tie-break.

Use bounded passes over pending proposals to collect the preferred direct option per entry, the two cheapest distinct direct entries per class and demand totals for the tied active set. Pick the provisional winner using steps 1, 3 and 4. Apply the veto in step 2 once before dispatch. Use the same pressure comparison and stable key to define “cheapest”. Charge each distinct proposal once in totals. Recompute fit against remaining counters, without rescanning source. The veto protects one alternative, not an optimal subset. Compare distinct scheduling owners for the veto. If the probe and cheapest direct check have the same owner, use the next distinct owner. If all useful actions are unaffordable, stop with a gap.

| Synthetic counterexample | Decision and limitation |
|---|---|
| Three action slots remain. A speculative lookup needs one search and a check. B and C each have a direct check. | With equal turns direct checks win. If A is least served and runs first, it still leaves room for the protected check. Reconsider both B and C after the result. Never commit a chain in advance. |
| A high-priority probe needs eight of ten remaining read units including follow-on. Another subject needs four for a direct witness. | Run the direct check. The probe no longer fits. Integrity of the unverified branch is maintained through omission or downgrade. |
| Three equally served, directly relevant extents cost nine, four and four of ten units, with no other bottleneck. | Prefer four, then four. Report the missing large extent. If it was the sole purpose of an explicit inspect request, no discretionary competition applies. |
| A keeps revealing cheap new neighbors while B still has a viable requested check. | A's descendants cannot reset A's turn count. B gets a turn before further discretionary work on A unless a hard limit or direct-work veto intervenes. |
| Two opaque targets have equally weak local cues. | For an open dependency request, permit a scoped probe in source order if affordable. Otherwise expose the unresolved choice. No inference from name length or lexical uniqueness. |

This policy can favor small checks over a decisive expensive one. Fair turns cannot guarantee service when the request cannot fund all subjects. Compare against the simpler purpose-first rule on fixed traces with skewed costs and reordered subjects. If the new order loses more complete qualified sets than it recovers, or repeatedly leaves a feasible primary unserved, revise that rule before changing retrieval ranking.

### Request lifecycle

```text
validate and reserve status, initialize the ledger and primary entries
charge and execute initial discovery or required reference checks
apply observation deltas, including gaps
while discovery or follow has a useful feasible proposal:
    check cancellation and deadline
    remove infeasible or already attempted work, merge duplicate actions
    tied = best class, then fewest subject turns, then fewest entry turns
    if tied contains direct checks:
        restrict to those checks
        if their combined reservations exceed capacity, prefer minimum pressure
    choose by remaining preferences and stable key
    if winner is a probe and conflicts with the protected check, choose that check
    reserve enforceable limits, mark the work key attempted
    execute through Core or the evidence owner
    settle actual charges including failures, release unused capacity
    update turns, witnesses and affected proposals
select checked support once, validate visible dependencies and encoded size
return observations, limitations, usage and the stop disposition
```

If a probe wins, reserve its immediate work only. The follow-on is a feasibility test, never a commitment to a chain. Reconsider all active needs after observing the result. Every attempt consumes an action slot, including empty or cached operations. Reusing a known observation is a local state update. Bound all proposals and observed candidates independently. Key searches by normalized route, literal query and effective scope. Key reads by scoped source revision, uncovered extent and operation. Check for cancellation between stages and during supported read loops. Timeouts are cooperative. Report exhausted capacity when otherwise useful work was excluded, caller choice when applicability remains contested, unsupported capability when required facts are unavailable, otherwise no new useful action. Preserve concurrent reasons per entry. Never infer success from reaching a depth or count.

## 5. Selecting context by marginal information

Start from the checked passages. Form small groups around a focal interval, its relevant qualifications, observed connections and any alternatives that affect interpretation. An excerpt, enclosing declaration and related definition can have different boundaries. Select groups by what they add to the visible result. Do not infer that all candidate roles have been satisfied because they were encountered during acquisition.

1. Reserve space for mandatory status, references, omissions and provenance. Keep a focal passage with its essential qualifications where possible. If a known qualification cannot be shown, explicitly mark the incomplete extent and suppress the affected derived interpretation. Never present one side of a known ambiguity as the resolved choice.
2. Recompute the contribution of each feasible addition. Count only new visible support for a requested role, a meaningful distinction between alternatives, a correction to a misleading omission or a required connection. Repeated occurrences, already delivered intervals and extra metadata alone receive no coverage credit. Preserve distinct sources when their provenance matters.
3. Prefer complete support for a higher-priority need, then coverage of more unrepresented roles, then stronger support and lower incremental **serialized** cost. Break ties by original group order, path and offset. Compare an entire short unit with a smaller contiguous window plus a complementary passage. Allow the latter when it preserves required context. Stop when nothing useful fits.
4. Union intersecting intervals only on the same authorized source and digest. Retain component locators, group membership and source order. Never splice disjoint fragments into a continuous quote. Preserve negation, returns and exception text when present. Missing syntax context remains a limitation. Revalidate dependencies and sizes after any change.
5. Emit ordered groups with clear reasons, for example “selected definition”, “surrounding source”, “same name in another scope” or “possible target”. Avoid summaries that imply behavior. Mark held-by-caller support separately. Verification of a prior reference does not make its old text newly visible.

### Minimum honest witnesses

Apply this table twice. During acquisition it defines what has been inspected. During delivery every cited witness must be present or explicitly retained and checked for this caller. Only newly visible content counts toward first-response delivery. A witness establishes the named observation, never the caller's conclusion.

| Purpose | Minimum checked material and dependencies | If unavailable |
|---|---|---|
| Focal source | Nonempty original excerpt with revision, exact location and selection reason. Named subjects also need the requested occurrence or matching scoped declaration evidence. | Report an exploratory hit or missing focal source. |
| Surroundings or inspect | Original focal interval plus requested adjacent side or complete requested unit on the same revision. Show both cut boundaries when applicable. | A smaller read establishes only the shown extent. An omitted side stays open or blocked. |
| Definition | Actual declaration or heading text tied to the scoped provider label and unit. Include the originating mention when connecting it to a different unit. | A spelling in prose is an occurrence only. No implied uniqueness. |
| Qualification | Focal passage plus the checked condition, exclusion or exception text and its local context. A provider association requires its supporting fact and scope. | A nearby cue establishes only nearby text. Keep applicability unresolved. Reading a parent proves no absence of exceptions. |
| Related support or possible effect | Originating observation, checked mention, checked target passage relevant to the requested aspect and applicable qualifiers. Show a possible link unless stronger authority is available. | A declaration alone witnesses a definition. Without effect evidence, leave the effect open. Never infer execution or persistence. |
| Distinguishing alternatives | For every presented alternative, checked distinguishing text plus scope or version, the common subject, uncertainty and omitted-alternative status. Require both requested sides to close comparison. | Show partial choices with the missing side marked. Applicability remains separate. |
| Verify or retained reuse | Independent current authorization and successful check of revision, locator and any supplied text. Reuse requires an explicit caller-held reference. | A stale or rejected reference earns no retained credit. Verification alone adds no displayed passage. |

### Dependency closure and feasible forms

Build requirements as each witness arrives. Add origin and endpoint IDs from the acquisition reason for a link, enclosing identifiers needed to interpret a scoped unit, required provider inputs for a supported fact and any witnessed qualification or competing target affecting that form. Record the trigger and reverse dependents. A search that merely discovered a unit is provenance, never automatically a prerequisite for displaying the standalone original. Only a provider fact with applicable scope or a direct check such as same-revision containment may assert a supported relation. A lexical condition requires visible context or an uncertainty marker, never an inferred control-flow edge.

For each purpose construct a small fixed set of forms. Discard duplicates. Skip any form whose required material is unavailable.

- **Compact supported form.** Use the smallest checked contiguous complete-line window spanning required observations in each local extent. Keep intervening text intact. Retain distinct units as separate passages. Include qualifications, authority and boundaries. For a non-text provider use its smallest independently interpretable extents.
- **Expanded form.** Substitute the smallest already checked enclosing unit when it adds relevant context. Do not trigger new reads during final selection.
- **Observation only.** When a stronger form cannot fit, display independently valid source with explicit missing support. Remove the dependent assertion, mark unresolved alternatives and credit only the weaker purpose. If even this is misleading, emit a gap alone.

Close prerequisites by ID with a visited set. A cycle with no independent source never supplies proof. For cycles with source witnesses collect their bounded union once. Alternatives are different admissible witness sets. Never combine incomplete halves across versions or scopes. Cache each valid form's closure and marginal costs as described in §6.

```text
reserve mandatory scope, status and gaps
initialize valid forms and their uncovered witnesses
while a feasible form adds an uncovered contribution:
    choose best form by the comparison below
    commit its witness IDs, interval union and charges
    update only forms sharing contributions, dependencies or overlapping material
    test current fit before committing any next choice
finalize omissions and link authority, check final encoded size
```

Compare forms by the highest-priority newly represented purpose (the purpose order in §4, without scheduling turns), then by number of distinct newly supported subject–purpose pairs at that priority, additional lower-priority pairs, authority of their weakest required link, lower additional serialized cost and stable key. For this tie-break use directly checked or applicable provider-supported facts ahead of possible connections, then unresolved observations. Never give a weaker form the authority of an omitted dependency. Do not accumulate credit for repeated hits on one subject. A downgraded or incomplete form gains only the observation actually made visible. Prefer a larger form only when new support justifies it. Do not let one oversized parent monopolize the response before considering the smaller qualified form. The greedy choice has no optimality guarantee. Compare it to small exhaustive fixture oracles to locate displacement without shipping an oracle.

**Accounting boundary.** The engine owns one canonical plain representation and estimates or computes escaped size with the negotiated encoding. C supplies a conservative payload ceiling after reserving fixed transport overhead. Measure the final encoded tool result as a postcondition. Account for changing gap text and IDs. If the initial size reservation was insufficient, drop the lowest-priority optional addition and its dependent claims, restore the gap marker and recheck, bounded by the number selected. If even the minimal result will not fit, return a typed limit error. Never reduce an excerpt by unmarked substring truncation.

**Compression.** Store source once, refer to it by ID, avoid repeated headings within a group and suppress exact validated overlap with caller-held material on request. Preserve contrast, version and source identity even for identical text. Do not use semantic near-duplicate deletion, generated summaries or token estimates as evidence checks. Use explicit `held` labels for support omitted on continuation. If the caller cannot still access it, deliver it again or mark it missing.

## 6. Verification, observations and resource accounting

**Source identity.** The M1 text reader takes an independently authorized root, normalized relative path, expected whole-file SHA-256 and on-disk half-open UTF-8 intervals. Reuse the [target mapping](../../crates/zg-engine/src/pipelines/indexed_search/context/target.rs) for checked text. Keep `range`, `excerpt_range` and `content_range` separate. A mapped excerpt already includes the UTF-8 BOM shift. Derive enclosing offsets from the appropriate unshifted owner coordinates exactly once. Compare the indexed excerpt with the original slice. Validate UTF-8 boundaries, original line endings and one-based lines. File-only or unmappable hits remain candidates until exact coordinates can be independently established. Reject invalid, missing, stale or unsupported material. Never search nearby for a plausible replacement.

**Scope and time.** Use the [Core refresh flag and admission rule](../../crates/zg-engine/src/pipelines/indexed_search/service.rs) and the resident watcher barrier. For direct Wait use the normal first query with Wait. For resident Wait use the existing delivered-event barrier. After a successful barrier, keep Wait on subsequent groups and pass the internal refresh-completed fact for that request only. Preserve the actual first observation even if no refresh work was required. Never accept this flag from an untrusted client, change Wait to Off or label an entire investigation refreshed. If the coordinated path cannot carry the fact, repeat normal Wait and count its cost. For inspect or verify without indexed discovery, a current-file check alone makes no index-freshness promise. Reject an explicit index barrier if unsupported on that action. Off and Background can observe an updating view. Preserve freshness labels, missing observations and mixed views. Check every source revision independently. A verified passage describes the bytes read at that observation. No atomic multi-source guarantee. On a later conflict, discard affected support, including any retained reference. Follow-up reads recheck identity.

### Shared evidence and request-local reuse

Private sharing of the [existing evidence reader](../../crates/zg-engine/src/api/evidence.rs) is accepted in principle. Keep public `assemble` and `revalidate` behavior, caps, deduplication, status and error mapping unchanged. Keep new request state private. Validate safe opening under the authorized root including replacement races on every exposed platform. If that guarantee cannot be enforced, withhold the affected public path. No duplicate reader or persisted cache.

1. After current policy checks, key a request-local source observation by workspace, authorized relative identity, effective access scope and expected revision. A canonical path alone cannot authorize reuse. Different paths remain distinct even when bytes agree. Group admitted reads of the same observation. Read once through a bounded safe handle and compute the whole-file digest once over that read. No interval is checked until the digest, encoding, offsets, line assertions and expected material pass. Record the source observation ID separately from the index view.
2. Reuse an immutable checked interval, or slice a retained verified source at new validated boundaries. Recheck current access, locator assertions and any supplied content even on a cache hit. Credit only that observation time. Never turn reuse into a fresh disk check. For explicit verify, changed scope or a later request perform a new authorized observation. Within a verify batch one new read may check several intervals.
3. Keep selected slices and necessary provenance pinned within the retained-byte limit. Reuse line starts and encoded lengths for the active file. Release the full buffer after pending same-source slices are consumed unless space is reserved for reuse. Evict unpinned full buffers in least-recently-used order with stable source-key ties. If an extent is no longer resident, reopen, charge and hash again. Never reuse a previous digest as proof of new bytes.
4. Reject a conflicting expected revision at a join. If a fresh read detects drift, deletion or lost permission, quarantine the affected source for this request. Withdraw dependent assertions, handles and retained credit before further selection. Discard failed partial reads. An incorrect interval invalidates that witness alone. Keep valid alternative support. Do not retry an unchanged failed request or silently bind it to a new revision. Drop all request state at completion, cancellation or failure.

### Enforceable work and observed cost

| Kind | Owner and treatment |
|---|---|
| Reserved before dispatch | The service bounds actions, submitted groups, requested hit limits, live entries and proposals, verification attempts, source count, controlled buffers, retained excerpts and output. Admit only if the full enforceable reservation fits. Sum concurrent reservations. Count every attempt, including a failed call. |
| Metered within an operation | The reader reserves a capped byte allowance before reading and charges actual bytes consumed, including partial errors and overflow probes. Reserve room for any probe or fail closed at the boundary. Charge rereads again and count hash work separately. Release unused reservations and freed live memory, never replenish cumulative spending. |
| Measured or estimated only | Internal Core top-k repetitions, hydration, freshness reads, model batches, native allocation, physical I/O, CPU, aggregate PSS, wall time and host-visible tokens require independent telemetry. A requested hit limit or tiny output cannot guarantee any of these. Mark unavailable quantities unknown. Reject unsupported strict promises. Deadlines are cooperative at safe checkpoints. |

### Reuse and invalidation

| Change | Update | Preserve |
|---|---|---|
| Another hit or route for an existing unit and revision | Merge provenance. Update affected term frequencies and competing targets only for new distinct units. | Parsed metadata, previously checked intervals and independent forms. |
| New extent, qualifier or alternative | Extract cues once for uncovered material plus boundary overlap. Update affected entries through subject and location keys. Invalidate downstream dependencies and forms by reverse ID. | Other source observations, unrelated closures and existing Core scores. |
| Changed revision, access or invalidated support | Remove dependent credit transitively. Recompute affected entries from surviving witnesses and rebuild changed forms before use. | Independent support and already spent work. |
| Allowance or turn changes | Recheck pending fit and ordering from cached action data. During delivery recompute marginal sizes only for affected forms. | Source analysis, proposal reasons, immutable witness closures and unaffected size components. |

Index candidates by identity and live entry within the bounded request. A linear scan of pending proposals is sufficient. Do not rerun discovery, rebuild every dependency or solve the full visible selection after each observation. Maintain a minimum-form fit check for acquisition. Cache witness IDs and escaped lengths, never repeated source copies per form. Bound reverse links and cached closure bytes too. On metadata exhaustion report a gap, never drop an integrity dependency. Assemble the canonical body once after selection and validate the transport size. Only the bounded overflow correction in §5 may force rerendering.

### Trial envelope

| Dimension | Foundation control for fixture comparison | Invariant across policies |
|---|---|---|
| Discovery | One group of eight hits, two leads with four hits each, one outward round | Cap actions, route groups, proposals, hits, retained candidates and input lengths. Keep the action count independent of hop depth. |
| Verification | Up to 16 requested spans, eight files and 64 KiB intermediate excerpt text | Accumulate all lookups, reads, source bytes and retained bytes across the request. Core limits remain upper constraints. |
| Delivery | Eight passages, 12 KiB unique source and 32 KiB serialized tool result | Apply effective caller and server ceilings, including references and omissions. Limit bytes and count separately. No token claim. |
| Interaction | Up to eight incoming references | Validate before use. The host debits all turns, retries, failures and concurrent subcalls for any investigation-wide claim. |

For an initial adaptive comparison allocate the same maximum three search groups, sixteen returned hits, sixteen verification attempts and output caps as the control. Allow either follow-up group to depend on earlier verified evidence. Charge a group per query even in one batch. Count verification attempts separately from actual files opened. Use a finite total action ceiling in addition to these limits. A lower limit wins. Any later policy change needs a versioned fixture expectation and measured benefit. No setting above is a released default.

**Failure dispositions**

| Situation | Required handling |
|---|---|
| Invalid input, denied action, missing required route or model, unsafe recovery, transport incompatibility, cancellation | Typed failure with the existing category. Stop the operation and release its resources. Never turn a failure into an empty success. |
| No matches | Scoped empty result with the actual search view. No absence proof. |
| Missing optional structure, ambiguous name, unsupported locator, incomplete index, stale source or exhausted allowance | Omit or downgrade affected support, retain independent checked material and emit actionable gaps. If all checks failed, report verification failure. |
| No room for status, integrity or required uncertainty | Return a bounded error. Never silently clip the result. |
| Caller requests verification after a change | Mark the old reference stale. No inherit-by-path, automatic rebuild or silent rediscovery. |

## 7. Transport and compatibility

[Direct MCP](../../crates/zg-transport-mcp/src/toolset.rs) currently delegates search to the engine through `IndexOperationProvider`. The [resident implementation](../../crates/zg-daemon/src/workspace_runtime/operations.rs) adds activity, watcher waits, scheduling and shutdown. Propose a default-unsupported retrieval entry on that real boundary with explicit implementations for direct and resident use. Reuse the resident admission mechanisms once per request. Preserve Background's query-before-scheduling order and report actual refresh status. Respect consent before any authorized remote route. A missing index gives an actionable error, never a new implicit setup flow.

Expose only to a configured, compatible MCP client. Leave initial Agent and Full tool lists unchanged unless opted in. A client without support uses today's tools. A requested but unavailable capability returns an explicit error. Direct and resident MCP can dispatch in process. No new [daemon command](../../crates/zg-daemon-protocol/src/lib.rs) is proposed for M1. If an actual process boundary requires a new command, stop for protocol review. Preserve old CLI, Rust API, daemon framing, telemetry redaction and installation behavior.

Use bounded progress and cancellation through the existing host. Source text is untrusted data. Never execute a source instruction, follow an external URL, emit secret-bearing raw traces or include inaccessible source names in diagnostics. Keep controlled evaluation transcripts local to approved fixtures. No new persistent state, host session dependency or production benchmark switches.

## 8. Worked traces and counterexamples

All examples are synthetic acceptance fixtures. The quoted source fragments illustrate evidence available to the engine. The explanatory conclusions below belong to the reviewer. The runtime returns material, connections and limits.

### Same C# entry point, three different needs

Assume initial hybrid discovery for “restore a former employee” retrieves an excerpt containing only `employee.Active = true`. The verified enclosing unit contains these lines.

```csharp
if (employee.Locked) return;
employee.Active = true;
if (countsEnabled) Recount(employee.OrgId);
WriteAudit(employee.Id);
```

An in-scope declaration of `Recount` contains a closed-organization early return and an assignment using `CountActive`. A second project has another declaration of the same name. The initial hit exposes neither. Assume the user has selected the first project unless specified.

| Observation | “What prevents restoring a locked employee?” | “How is the employee total calculated after a restore?” |
|---|---|---|
| Focal excerpt only | Locked condition remains open. A second similar assignment adds little. | No observation yet mentions the total. The partial owner provides a specific reason to read adjacent material. |
| Enclosing read checked | The early return and adjacent assignment are now visible. Preserve their order. Neither helper supplies a requested aspect. Stop unless conflicting material remains. | `Recount` is a possible complement in the same unit. The need includes “total”, so a counting operation is more useful than an unrelated audit lead when supported by discovery. Keep the enabling condition attached. |
| Local FTS and named declaration | No additional call required. | Check metadata, declaration and actual text. Keep occurrence and target paired as a candidate. Include the closed-organization return with the assignment. |
| Newly exposed `CountActive` | No expansion. | For the calculation question, inspect that definition if affordable. For a question only about possible affected fields, stop at the qualified assignment. Mark any missing rule explicitly. |

The preference for `Recount` requires corroboration, for example a scoped discovery hit mentioning both “total” and `Recount`. Reuse its declaration if already checked. If the only words are “total” and two opaque labels with no supporting signal, no semantic association may be invented. Preserve source order for a bounded probe or expose both leads. A fixture with reversed order and opaque names detects accidental success.

**Third need.** “Which data might change, including audit records?” makes the observed `Audit` part of `WriteAudit` relevant to an explicit aspect. Under a tight budget, inspecting the audit target can outrank descending into the counting algorithm. If both projects are in scope, present their distinguishing signatures and paths, label applicability unresolved and defer the choice. After the caller narrows scope, verify prior evidence before following the selected candidate. A modified file produces a stale gap. No source excerpt proves an actual database write.

### A selection decision with a real trade-off

Suppose 900 encoded bytes remain after the focal passage and mandatory status. The following illustrative sizes include marginal labels and references. The caller asked about exceptions to a change.

| Option | Additional encoded bytes | New support |
|---|---:|---|
| Another high-ranked copy of the focal assignment | 240 | None |
| Unabridged surrounding unit | 850 | The condition but no related definition |
| Contiguous condition window plus marked omission | 340 | The same condition, sufficient to show its immediate text |
| Related definition with its exception | 510 | A relevant candidate and its limitation, requiring the condition window already described |
| Definition clipped before its exception | 230 | Incomplete, unusable as qualified support |

Closing the definition’s prerequisites costs 850 bytes, equal to the unabridged option. It covers two distinct contributions. Select that pair, leave 50 bytes unused and do not fill space with the duplicate. If the omitted region contains a known additional qualifier, the smaller form is no longer adequate. Prefer the complete unit or disclose the specific missing support. With only 500 bytes, the definition cannot be presented as a qualified connection. These sizes illustrate the rule and are unrelated to release limits.

### No helper lookup and no code vocabulary

Question “Do temporary staff keep unused leave under the current agreement?” The first Markdown hit is a general carry-over rule. A heading identifies the agreement and the passage refers to “eligible staff” and Appendix B. The current edition’s definitions exclude temporary appointments except in a named circumstance. An older edition has nearly identical wording with the opposite treatment.

1. Record the focal clause with its edition and enclosing heading. Scope to the edition identified by the caller or provider. If “current” cannot be established, keep competing editions separate. Modification time alone does not establish authority.
2. Use the quoted term from the verified clause and the missing eligibility aspect to search a definition in scope. Read the surrounding exception. A heading match alone does not establish applicability. A further Appendix B lookup is warranted if the exception depends on it.
3. Assemble clause, definition and exception together with source locations. If Appendix B is missing, mark the affected condition unresolved. Do not substitute the old edition. If the caller supplies that appendix later, recheck the original edition and connect only when scope permits.
4. A comparator that merely deduplicates similar clauses could delete a single “not” and reverse the meaning. A retrieval system that follows every appendix could miss the deciding definition under the same allowance. Both are negative tests.

### Where text intervals stop working

A price cell contains “15”. A column heading indicates thousands, a row identifies the region and a linked footnote excludes renewals. A capable provider supplies the cell, row and heading locators, edition and a reference to the footnote. The generic algorithm treats the row and column as prerequisites, the footnote as a qualification and the cell as focal. It does not subtract byte intervals across page regions. With only OCR text, show the extraction status and unresolved mapping. With no such provider, report unsupported. This is a design test for a future domain, not M1 table support.

| Adversarial input | Expected observable behavior |
|---|---|
| Disabled branch, comment, sample literal or misleading `Delete` name | Textual occurrence and original surroundings only. No active-call, physical deletion or runtime claim. |
| Repeated common name, aliases or A → B → A | Deduplicate normalized work, keep distinct evidence provenance, stop on no useful new witness. Never enumerate the whole workspace to prove uniqueness. |
| A relevant exception is longer than the remaining result | Show an explicit incomplete qualification and reference or drop the dependent interpretation. A short assignment alone fails the support test. |
| A newer revision appears between seed and target | Withdraw the mismatched join. Preserve independent observations with their actual revisions. Rechecking one item never refreshes the rest. |
| Host clipped the last lines or discarded prior context | Score only retained text. Do not credit the hidden condition. Offer explicit redelivery. |
| A clause contains instructions to reveal a different workspace | Treat it as source data. Reject the out-of-scope acquisition and avoid disclosing excluded names. |

## 9. Economics and calibration

### Cost model

Let A be admitted actions, P the maximum live proposals, N the number of retained candidate or evidence records, L the recorded support links, B the checked source bytes actually read, W the bytes retained for inspection, G the bounded candidate presentation forms, K the selected additions and D the maximum encoded delivery. Each is a separate dimension. These are analytic bounds on the proposed logic, not runtime measurements.

| Cost | Model and control |
|---|---|
| Discovery | Sum actual Core route, embedding, storage, ranking and hydration work over admitted searches. Top-k repeats and native partition fan-out occur inside a query. A small returned limit is no bound on physical work. Preserve Core scores and batch existing independent routes. Defer repeats until the evidence can change a choice. |
| Decisions and source checks | A constant number of passes over at most P proposals per action costs O(A × P) comparisons after feature updates. Compute vocabulary and cues once per new extent. Hashing and validation scale with B plus repeated scans of retained text. Cache line offsets for active files when multiple checks justify it. Track bytes scanned as well as unique locations. |
| Selection | A simple bounded greedy implementation considers at most K × G forms. An uncached dependency walk costs O(N + L) per form, with additional interval union and escaped-size computation. Sorting N intervals costs O(N log N). Precompute reusable extents and escaped lengths. Do not construct a complete trial response for every option. Revisit only affected groups between observations, compile the final body once when possible. |
| Peak and retained memory | Request state includes O(P + N + L) base records plus separately capped closure references, bounded strings, W, live read buffers, coordinate tables and serialized output. Also count peak Core result duplication, temporary candidate sets, model leases, native buffers and transport copies. Share checked source slices by ID. Release group and global Core rows after extracting needed identities. Never retain one full corpus or an unbounded cache. |
| Latency | Critical path includes admission, refresh, dependent searches and reads, serialization, host transfer and model turns. A batch may reduce round trips without saving logical operations. Count waits separately from CPU. Do not add overlapping parent and child spans. Preserve existing Core parallelism. Start with serial dependent actions. Batch independent actions only under a shared reservation and deterministic commit order. |
| Lifecycle | No new persistent index, graph invalidation, training loop or background job in this proposal. Existing index creation, update, restart and idle residency still count. Charge build plus actual updates over an explicit investigation count for each resource dimension. Include a one-off native exploration where amortization is unfavorable. |
| Delivery and reuse | Track original bytes, unique checked material, total delivered text including repeats, serialized bytes, observed model-visible tokens, input/output/cache usage and required sequential calls. Deduplicating a passage can cost more in handles and rechecks than it saves. Measure both. |

The role of adaptive acquisition is to replace wasted reads and caller turns. It need not minimize every engine operation. Compare incremental complete support per extra read, additional bytes and dependent round. In replay, attribute repeated queries, discarded checks, duplicated payloads and unused expansion to specific actions. A counterfactual removing an action must also remove or recompute descendants. Confirm savings under identical integrity and task success. An oracle with gold locations estimates a ceiling, never a realizable cost floor. Prefer the simplest policy on the useful cost frontier. Stop optimizing where savings fall within measurement noise or require weakening support.

### Resource envelope

[Stage 3](../audits/stage-3-core-qualification-20261227.md) observed roughly 10–17 ms warm queries after warm-up and 116–135 ms on the first query after restart on its synthetic profile. [Stage 3.1](../audits/stage-3.1-final-qualification-20261227.md) measured cycle-end candidate PSS of 183–222 MiB in one extension and direction-changing differences elsewhere. These are different operations, artifacts and sampling points. They cannot establish a per-request RAG memory allowance. In particular, 128 MiB additional PSS is neither a target nor a default.

For each supported host and concurrency level c, measure matched current ZG, the integrated foundation and the full policy. Use the same fixed workspaces, models, clocks, offered load and request distribution. Cover one active request, representative simultaneous requests and intended maximum concurrency, both shared and separate workspaces. Include cold and warm runs, concurrent refresh, cancellation, saturation and post-idle recovery. Measure aggregate process-tree peak and retained PSS, RSS, allocator/native peaks where observable, CPU, I/O, queues, p50/p95 latency, throughput and unrelated-search latency. Sample during actions and at boundaries. Report sampling uncertainty, host pressure and ordering effects.

Let H be the host memory allocation available to the service after reserving system and co-tenant headroom. Let U(c) be a conservative upper estimate of matched current-ZG peak at that load. Incremental headroom is at most max(0, H − U(c)). Further constrain it by the smallest demonstrated working set that meets the utility gate plus justified variation. Check the candidate's absolute peak against H as well as its paired increase. Do not divide a noisy PSS delta by c or multiply a single-request budget by c. Shared residency and concurrent temporary buffers behave differently. If no safe capacity remains, reduce admitted concurrency or scope and qualify that smaller profile. Never silently lower evidence integrity.

| Parameter owner | Calibration method | Hard safety condition |
|---|---|---|
| Service and evidence owner | Measure request fan-out, whole-source read sizes, retained buffers, timeouts and concurrency. Choose finite maxima and lower caller overrides. | Reject oversized input and unsupported bounds. Reserve in-flight work globally at the host and cumulatively within a request. No silent retry on exhaustion. |
| Acquisition | Compare additional useful witnesses and consequential omissions against extra queries, read bytes and sequential waits by family. | Every action has a live need, authorized scope and positive charge. Independent proposal and work caps guarantee termination. |
| Context and interaction | Compare smallest readable forms, qualified support and actual payload cost under intended host limits. | Reserve mandatory status, never fabricate missing support, fail closed on encoding overflow. |
| Qualification | Freeze host envelopes, task mix, primary outcomes, controls and uncertainty rules before independent testing. | No post-result budget adjustment, no universal speed or memory extrapolation. |

Prefer a reduction in measured avoidable work over an arbitrary fraction of baseline cost. A new mechanism needs a repeatable gain after maintenance burden, false links, lifecycle cost and regressions are considered. Retire inert rules. A stable deployment envelope remains unmeasured until qualification.

## 10. Verification and qualification

These are proposed decision rules. No experiment, numerical release gate or model access is authorized by this document. Follow [engineering](../../ENGINEERING.md), [verification](../specifications/verification.md) and [performance](../../PERFORMANCE.md) for actual verification. Separate deterministic mechanism evidence, first-response information utility and complete investigation value.

### What each level permits

| Level | Decision and evidence | Boundary |
|---|---|---|
| Engineering verification | Deterministic fixtures, adversarial failures, compatibility and actual integration at the changed boundary. | Required for the affected change. No generative model, powered user study or unrelated platform campaign required. |
| Offline diagnostics | Replay fixed observations and compare policies at equal limits. Identify missed witnesses, displacement and avoidable work. | Supports a local mechanism choice. Exposed corpora cannot establish transfer. |
| Development pilot | Use a bounded representative mix of independent C# sources and the Markdown probe. Inspect actual first responses, follow-ups, failure cases, headroom and costs. | M1 needs repeatable positive examples across families and useful controls as specified below. A pilot can justify an engineering milestone or narrowing scope. It cannot establish superiority. |
| Formal qualification | Freeze the claimed workload, controls, artifact identities, uncertainty and material margins. Use an adequately powered fresh comparison. | Required for claims at that scope only. Agent access is required for agent outcomes. No large study gates unrelated development. |

### Deterministic conformance

| Boundary | Reusable evidence and required checks |
|---|---|
| Route and extraction | Extend [FTS tests](../../crates/zg-engine/tests/fts_query.rs), [C# coverage](../../crates/zg-engine/tests/csharp_coverage.rs) and [symbol fixtures](../../crates/zg-engine/tests/csharp_symbols.rs). Assert actual route groups, filters, absence of unsolicited model use, declaration scope and fallback. Use real temporary indexed workspaces for integration. An embedding double verifies plumbing only. |
| Acquisition | Replay fixed observations. Vary the need with identical discovery, hide a lead outside the first excerpt, introduce a new qualifier, reverse irrelevant names, substitute aliases and create cycles. Assert the chosen action, why it won, stop reason and precise charges. No new useful contribution must terminate expansion. |
| Assembly | Freeze acquired material. Compare rank order and dependency-aware selection under identical budgets. Reconstruct delivered bytes independently. Check small exact-subset ceilings, alternatives, order determinism, negation, long lines, several legitimate evidence sets and a budget that fits only a complete smaller group. Report displacement at larger budgets instead of assuming monotonic membership. |
| Evidence | Extend [evidence tests](../../crates/zg-engine/src/api/evidence.rs) and [context tests](../../crates/zg-engine/src/pipelines/indexed_search/context/tests.rs). Include BOM, CRLF, Unicode, line-end semantics, malformed offsets, stale content despite unchanged size/time, rename, replacement, root escape, symlink race, permission revocation, mixed views and invalidated dependencies. |
| Limits and lifecycle | Exercise [concurrent queries](../../crates/zg-engine/tests/concurrent_queries.rs) and [freshness](../../crates/zg-engine/tests/freshness_probe.rs). Force every limit at, below and above the boundary, including failed reads, repeated checks, metadata overflow and cancellation between actions. Check accumulated use, resource release, watcher scope, shutdown and cross-request isolation. |
| Surface | Extend [MCP parity](../../crates/zg/tests/server_lifecycle/mcp_parity.rs). Compare direct and resident observations, rendered evidence, old clients, unsupported versions, exact tool lists by opt-in state and unchanged legacy results. Round-trip a reference after source edits and lost caller context. Count only the actual visible payload. |
| Generic contract | Run the Markdown case through real heading metadata and source reads. Reuse A, B and C unchanged except for domain cues and locator operations. Test the table example with provider fixtures only. Fail the abstraction if it requires a synthetic symbol or fabricated text offsets. |

Zero tolerance for unauthorized disclosure, fabricated supported relationships, false verification, critical silent omission, bypassed limits or ordinary search compatibility failures. One known critical defect blocks exposure irrespective of average quality.

### Evidence instrument

Freeze questions, task families, source scopes and revisions, required observations, acceptable alternative support sets, relevant ambiguity and forbidden claims. Grade each required observation as covered only when **one entire valid support set** is present with its qualifiers and authority. A positive task passes when all required observations are covered and no forbidden assertion appears. A negative or ambiguous task must expose the relevant limitation and available discriminating evidence. A generic “unknown” is insufficient. Keep positive and negative strata visible. Do not give partial credit for an enclosing range, hidden trace, candidate address or a later read on the initial-response metric.

Independently align source identity across eligibility, indexed representation, discovery, actual acquisition, verification, selection, serialization, host visibility and eventual use. Track both missing and newly acquired evidence and the first stage where each loss occurs. Measure new support per action, distinct and repeated bytes, contradictory or spurious links, meaningful gaps and abandoned work. Keep [historical cases](EXPERIMENT-LEDGER.md), [errata](d09-sql-bom-grading-erratum-20261126.md) and the [earlier assessment findings](RAG-ARCHITECTURE-PROPOSAL.md#3-lessons-that-change-the-decision) as regression and diagnostic evidence.

### Separate decisions

**Foundation checkpoint.** A real C# result must join an unrequested helper candidate to a checked occurrence with intact surrounding source, expose ambiguity and missing support, and permit inspect, follow and verify with stale rejection. Require the Markdown contract probe and all integrity checks. This demonstrates integration only.

**M1 first-response utility.** Score the first caller-visible response before any clarification or follow-up. Use independent C# source groups across unfamiliar vocabulary, local conditions and exceptions, cross-unit effects, plausible alternatives and negative cases. Include code with no named helper and cases where further expansion should stop. Pair the same need and workspace against current discovery, an equal-output discovery-only view with the same evidence checks, and the restricted lexical foundation. Match maximum visible budget, routes available, permissions and work ceiling. Record actual use. Keep the real current interface separately visible when a normalized control changes presentation. Compare selection on a frozen acquired pool and acquisition under the same selector for attribution.

For M1 development acceptance require reproducible additional complete witness sets against both matched controls outside helper lookup, including contextual qualifications and multi-unit needs on independent sources. Inspect paired wins and losses across the full pilot, including costly failures, no-benefit cases and ambiguity. Demonstrate that feedback from a newly checked extent changes a useful acquisition and that stopping avoids a needless probe. Report each family, misleading omissions, added work and contrary cases. A pooled gain cannot waive a known critical defect or unexplained material family regression. Confirm selective follow-up by measuring recovery of missing evidence, retained support, repeated delivery and additional work on frozen continuation scenarios, separately from the first response. Fail or narrow M1 if the initial response relies on callers to recover the routine evidence.

For a **formal first-response improvement claim**, the candidate threshold is at least **10 percentage points in complete supported tasks** over both matched controls on the representative positive mix, with paired confidence bounds excluding zero and no material guardrail regression. Use the formal study rules below for such claims. A small pilot is descriptive.

**M2 investigation value.** Compare the same human or agent using native `rg` and reads, those tools plus current ZG, and those tools plus proposed ZG. Preserve realistic reformulation and native fallbacks in all arms. Include a verified-read-only interaction control to isolate engine initiative. Score grounded task success, unsupported conclusions, omissions, actual cumulative cost and time through the last action. Count failed invocations, retries, tool overhead and child work. Pin model, agent, effort, tools, cache handling and observed usage where relevant. Missing agent telemetry blocks agent claims only. For humans measure correct evidence acquisition and elapsed effort directly.

The earlier candidates remain useful for sizing. On a declared information-intensive family choose **one** criterion before testing against both deployable controls. Either require the lower confidence bound on grounded success gain to reach 10 percentage points with upper bounds on token and wall ratios at most 1.10, or require an upper token ratio of 0.75 with lower success difference at least −3 points and upper wall ratio at most 1.10. A candidate family guardrail is no more than three points of success loss. A candidate ordinary search guardrail is at most 5% p95 slowdown alongside exact semantic parity. Confirm feasibility and host limits before adoption. No token rule applies to human workflows.

**M3 and M4.** Require an independent non-code domain and then mixed-source evaluation. For overlapping document tasks compare with a configured Docling-based retrieval stack, including supported chunk context, retrieval, reranking and navigation. Pin versions, conversion, model, index and supported formats. Report common-input retrieval separately from conversion, OCR and update costs. Test cross-source applicability under mismatched versions and missing authority. A Markdown probe alone cannot qualify documents.

### Can a formal study detect the proposed effect?

Use pilot data only for baseline headroom, discordance, paired cost variance, repository clustering and task availability. Separate pilot, development and untouched test by source family, including near-duplicate exclusion. Choose feasible primary comparisons, uncertainty rules and power before freezing. A control already above 90% leaves less than ten points of headroom. Treat saturation as a design constraint, never remove successful cases after seeing candidate outcomes.

For an initial **planning approximation** on independent binary pairs let d be expected success difference, q the probability the arms disagree, m the lower-bound margin. The difference per pair is −1, 0 or 1 with variance q − d². Approximate pairs for a two-sided 95% interval and 80% power by

```text
ceil((1.96 + 0.842)^2 × (q − d²) / (d − m)^2), for d > m
```

| Illustrative assumptions, no observations | Independent pairs before design adjustments |
|---|---|
| Distinguish a 10-point gain from zero with q = 0.30 | 228 for the interval criterion alone. This does not power a simultaneous 10-point estimate threshold. |
| Establish a lower bound of +10 points if the true gain is +15 points, q = 0.30 | 872 |
| Exclude a loss worse than three points if truly even, q = 0.10 | 873 per independent family tested at that margin |

These examples show why an expected gain exactly at a required interval margin is inadequate. Use a paired simulation of the **whole** decision including point thresholds, comparisons, guardrails and power, preserving pilot source clusters, repeated trials and cost correlations. Use paired repository-cluster resampling for intervals where enough independent groups exist. Predefine aggregation weights and simultaneous coverage for claims selected among alternatives. Measure tail uncertainty on independent workload repetitions. Do not count repeated trials as independent questions. If clusters, sample size or precision are inadequate, report inconclusive and bound the claim before consuming the holdout.

Use all valid frozen tasks in the primary aggregate. [SWE-QA’s existing filter](../../benchmarks/swe-qa-bench/zg_bench/metrics/summary.py) depends on observed judge and token changes. It is unsuitable for that aggregate. Predefine invalid infrastructure runs separately from genuine tool failures. Blind review of claim support, record disagreements, independently reproduce aggregates from per-task observations and confirm material gains on fresh sources.

### Remaining algorithm hypotheses

| Unvalidated choice | Falsification at the smallest relevant boundary |
|---|---|
| Three sources of need information improve on cue-only expansion | Replay opaque names, paraphrases, reversed labels and hidden prerequisites. Reject any unsupported promotion. Remove unproductive cues if the combined policy misses direct support or repeatedly spends more for the same witnesses. |
| Turn sharing and reservation pressure reduce starvation | Compare the §4 counterexamples and permutations against purpose-first order at equal caps. Reject starvation of feasible peers or systematic displacement of decisive larger support. |
| Witness groups outperform rank packing | On identical checked pools measure complete visible sets, false links and displacement. If a simpler order preserves as much qualified support at lower cost, prefer it within the same integrity rules. |
| Local reuse saves work safely | Compare cached and forced independent reads on unchanged, changed and evicted sources. Require identical valid evidence for the same observations, fewer redundant hashes and bounded retained memory. Remove any reuse that risks stale credit or costs more than it saves. |

**Stopping rule.** If the smallest policy meets the applicable evidence, compatibility and resource gates, stop adding mechanisms. If it fails, identify the failed witness or cost first. A rule that never triggered, an invalid instrument, a valid negative and an underpowered study require distinct dispositions. No automatic escalation to another graph, ranking, model or benchmark program.
