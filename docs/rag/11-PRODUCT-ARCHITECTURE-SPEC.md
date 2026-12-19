# 11 — Zvec-Grep Product & Architecture Specification

> **Project knowledge — RAG design/research evidence (not standalone canonical specification).** This document records ZVEC-GREP work accumulated during development; it is not obsolete merely because dated. Current canonical contracts are in [`PRODUCT.md`](../../PRODUCT.md), [`ARCHITECTURE.md`](../../ARCHITECTURE.md), [`ENGINEERING.md`](../../ENGINEERING.md), [`docs/specifications/`](../../docs/specifications/README.md), and product-wide [`docs/decisions/`](../../docs/decisions/README.md). Specific proposals/statuses/paths here may be dated or superseded by later decisions/current source; technical rationale, constraints, measurements, and rejected approaches remain project knowledge and may be cited by canonical specs.

**Version:** 1.0-draft · **Date:** 2026-11-28 · **Status:** PROPOSED

**Product identity:** Zvec-native, lightweight code search and context engine for humans and AI coding agents.

Normative terms MUST / SHOULD / MAY describe proposed target requirements, not claims that code already satisfies them. Owner approval is required for adoption. Source references [P1–P7], external references [E1–E9], and reported receipts [R1–R5] are defined in [SOURCE-REGISTER-DELTA.md](SOURCE-REGISTER-DELTA.md).

## 1. Goal and product boundary

Upstream unifies ripgrep, BM25 and vector search through one local-first interface; users can search without knowing exact identifiers, then verify using exact source. Preserve that identity [P1]. Extend it so a coding agent can obtain a compact, useful, source-grounded context in one request, reducing discovery/read calls, processed tokens and total workflow cost without reducing task correctness.

**Index once, retrieve intelligently, deliver grounded context.**

- Search: locate files, paths, symbols, text and relevant fragments; retain direct lexical/regex and indexed FTS/vector/hybrid modes.
- Context: collect useful evidence for a natural-language question or task within explicit resource bounds. The engine drives acquisition, matching and assembly; external agent reasons, decides and generates answers.
- Shared workspace, search core and source model. No duplicate index or agent orchestration stack required.
- Preserve multi-format search and human CLI use; code context is an extension, not removal of upstream functionality.

Primary success measure: grounded task correctness with fewer tokens/calls/cost than ordinary grep/read. Retrieval recall is diagnostic, not sufficient product success. A single context request can return PARTIAL; no guarantee of complete knowledge or a correct final answer for every query.

## 2. Architectural invariants

| ID | Requirement |
|---|---|
| A1 | **Zvec-native:** Native Zvec is canonical searchable storage and indexed retrieval core; retain native lexical, vector and scalar capabilities. Auxiliary stores may support source identities/relations/statistics but MUST NOT silently replace Zvec or become an independent competing search corpus. |
| A2 | **Local-first, CPU-first:** default operation MUST work without external LLM or mandatory remote services. Permissioned model options remain explicit, never implicit source egress. |
| A3 | **One workspace embedding model:** model/config/device identity bound to workspace; retain Potion Code 16M v2 default for current research. No model or schema change implied. |
| A4 | **Engine-driven context:** one request from agent; bounded internal work; no required second agent or generative planner. |
| A5 | **Language-neutral contracts:** one retrieval/matching/assembly contract; language-specific extraction/resolution only where syntax/semantics demand it. Missing support is explicit; generic search remains available. |
| A6 | **Source truth:** exact original source, workspace/path/hash/range, freshness and provenance; uncertainty stays uncertain. |
| A7 | **Incremental:** reuse unchanged data, invalidate modified records, publish recoverable consistent generations; no full rebuild on normal edit path. |
| A8 | **Bounded and observable:** budget work, bytes, memory, latency and cancellation; no unbounded graph traversal, full-corpus scan or LLM loop for ordinary query. |
| A9 | **Compatibility:** preserve established engine/CLI/MCP/daemon contracts and default search behavior. New behavior opt-in until qualified. |
| A10 | **Architecture before policy:** algorithms are replaceable implementations of stable responsibilities, not permanent layers added for each failed benchmark. |

## 3. Target technology foundation

Native Zvec 0.8 integration, Rust `ZvecGrep` engine, embedded lexical/regex, native FTS, FP16 vector / HNSW (current workspace), scalar metadata, Tree-sitter / format-specific extractors, one workspace model (Potion default), workspace manifests/generations, incremental scanner, CLI/MCP/daemon. Existing graph sidecar may support typed relationships; coverage and freshness must be established. No extractor currently emits relation records and the store opens disabled, so typed relationships are a target, not an existing capability. [P2–P5]

This is the maintained fork's technology foundation, not an assertion that all these features originated in upstream. Native API feasibility MUST be verified at the pinned binding/ABI; do not assume arbitrary joins, per-term DF, nullable vectors, or graph operators. Current fragment records couple FTS, scalar and vector storage; changing this is a format decision [P5]. No new datastore, model or heavy dependency is authorized here.

## 4. Logical architecture

```mermaid
flowchart TD
  S[Workspace source] --> D[Discovery and admission]
  D --> X[Extraction and normalization]
  X --> M[Common source model]
  M --> Z[Zvec Native: FTS / vector / scalar]
  M --> A[Auxiliary facts and statistics if needed]
  Z --> G[Generation and snapshot contract]
  A --> G
  U[CLI / MCP / daemon request] --> Q[Interpret query and explicit scope]
  Q --> R[Candidate retrieval]
  G --> R
  R --> F[Evidence matching]
  F --> C[Context assembly under budget]
  C --> V[Source verification and rendering]
  V --> O[Grounded context / partial / error]
  O --> L[External agent reasons and answers]
```

Logical responsibilities need not map one-to-one to Rust modules. Direct search may return ranked hits without executing the full context assembler. Both capabilities use the same native core and admission rules. Verification can occur during hydration and must hold at delivery. The assembler MAY request bounded acquisition via retrieval when justified; the current experimental baseline keeps candidate pool fixed. No recursion without explicit ledger.

## 5. Index engine

### 5.1 Discovery and admission

Input: workspace root, persisted scan policy, supported formats, permissions, previous generation. Output: admitted file inventory, changes, skipped/excluded/error reasons. Query filters do not rewrite scan policy. An ignored code directory (e.g. `env/` in historical Clap study) is a coverage issue, not a ranking issue. Exclusion and unsupported coverage must be distinguishable from absence of evidence. [R1]

### 5.2 Extraction

Convert admitted source to language-neutral records. Extract exact spans, identities, names, kinds, ownership, signatures/docs and source-visible relations when supported. Language adapters own syntax/semantic extraction, not query relevance or context budget. No compile/run/live DB authority assumed. Avoid duplication of source facts across auxiliary indexes.

### 5.3 Common source model (logical, not schema migration)

| Record | Minimum logical fields / contract |
|---|---|
| File | workspace identity, normalized path, source hash, generation, format/language, admission status |
| Entity | file identity, stable-in-snapshot entity ID, kind, symbol, scope, signature, source range; optional docs |
| Fragment | fragment ID, owner entity, exact source range/content reference, searchable fields, embedding identity |
| Relation | source and target references (or unresolved target), kind, source-site evidence, resolution method/status, confidence if calibrated |
| Statistics | scope, tokenizer/version, generation and counts; state corpus vs candidate-pool scope explicitly |

Range contract: canonical byte offsets use UTF-8 half-open `[start,end)` over actual source bytes; line/column presentation is derived consistently with BOM/newlines and explicit inclusive/exclusive conventions. Existing implementation range formats may be adapted at boundaries; no silent schema rewrite. Unresolved/ambiguous relations never become verified simply from a shared name. Relation existence is not proof of execution or relevance.

### 5.4 Native persistence and lifecycle

Zvec remains primary indexed storage for searchable records. Use native metadata/filter/search where the pinned API allows. Additional statistics/relations MUST bind to the same source generation or be invalidated/fail closed. Prefer existing sidecar or bounded on-demand extraction to duplicating a full graph. Do not silently substitute candidate-pool DF for corpus DF under the same policy name.

Read/decode/extract/embed/write stages SHOULD have bounded live bytes as well as task counts; cancellation and errors must not publish a partially inconsistent generation. Recovery/rollback and ordinary no-op/incremental behavior remain first-class. Performance refinements require attribution, not speculative rewrite.

## 6. Query engine

### 6.1 Query interpretation

Input: original text, workspace, explicit filters/mode, budget. Output: original query retained, literal identifiers/path anchors, information aspects, optional relation intents, explicit constraints vs inferred hints. A filename mention is not automatically a restriction: compare cross-file dependency questions. Deterministic extraction may leave aspects unknown; no fabricated semantic decomposition or answer. No mandatory external LLM.

### 6.2 Candidate retrieval

Retrieve via existing lexical/semantic routes, exact symbol/path and scalar filtering, optional bounded relation lookup. All routes produce one source-anchored candidate contract; keep per-route provenance, ranks/scores and scope. Deduplicate identity/range carefully; preserve true fragment-level signals, not parent rank copied into siblings. Fusion is a relevance mechanism, not evidence proof. Record depth/truncation; do not claim full recall. Pool growth/adaptive recall requires separate demonstrated value under the same budget ledger.

### 6.3 Evidence matching

Input: interpreted query, candidate source/metadata, permitted facts/statistics. Output: candidate evidence signals (e.g. relevance, matched aspects, source identity, lexical weights, relation support, confidence/unknowns). No direct ownership of pack slots or byte quota. Relevance and answerability are distinct; a match is an estimate of potential evidence, not a verified conclusion.

Prefer useful existing FTS/vector and metadata. Coverage/IDF are candidate signal families; exact weighting and eligibility remain policy choices. Context-dependent marginal coverage belongs to assembly, not static candidate score. No separate Rust/C# ranker. Structural matching requires proven data quality, not merely presence of graph schema.

### 6.4 Context assembly

Input: matched candidates, optional bounded source hydration/relations, request budget. Output: selected evidence spans, typed supporting facts, costs, provenance and known gaps. One budget authority; a unified objective, not a requirement for one monolithic function. Retrieval fragment identity and delivered span boundaries may differ, provided spans are verified and all actual costs accounted for.

Prefer high-value evidence sets: marginal aspect contribution, dependencies, redundancy/overlap, displacement loss, source/metadata cost. A possible objective (illustrative, not approved algorithm): maximize estimated set coverage and relevance minus redundancy and displacement, subject to hard byte/item/work budgets. No gold input in runtime. Keep TES and answerability policy as experimental controls; reserve is an implementation technique, not a permanent layer. Low-confidence hints may be represented compactly rather than consuming full source bodies, but must never be counted as verified source evidence.

### 6.5 Verification and delivery

Validate root, file hash, generation/freshness, exact range and bytes before delivery. Stale or unavailable source: refresh within allowed budget or return explicit PARTIAL/error. No fabricated contiguous citation from disjoint spans, no inferred relation reported as verified. Expose source evidence, candidate/inferred facts and unknown/gaps distinctly. Verification establishes integrity, not semantic sufficiency. Transport adapters share engine behavior and enforce identical scope/caps; no separate ranking in renderer.

## 7. Logical interfaces (illustrative, not public API proposal)

```text
QueryRequest    { scope, text, explicit_filters, mode, budget, cancellation }
InterpretedQuery{ original, hard_constraints, hints, aspects?, relation_intents? }
Candidate      { source_ref, entity_ref?, fragment_ref?, route_signals, retrieval_provenance }
MatchedEvidence{ candidate_ref, support_signals, matched_aspects, uncertainty }
EvidenceItem   { source_ref, exact_spans, text_or_fact, provenance, verification_status, cost }
ContextResult  { items, status, known_gaps, truncation, snapshot, resource_usage }
```

Existing `ZvecGrep::context`/typed engine APIs and transport DTO separation are the starting boundary [P3]. These field names specify data responsibilities only. Define exact internal representation and public compatibility after mapping actual code. Status concept: OK (execution/integrity, not completeness), PARTIAL (known gaps/bounds), ERROR (unsafe/unavailable request). Keep historical VERIFIED/candidate/unknown conclusion semantics [P4].

## 8. Resource contract

| Dimension | Target / current research bound |
|---|---|
| Inference | CPU default, one workspace embedding, zero required generative model calls |
| External requests | One context call; internal retrieval and hydration bounded |
| Source pack | 24,576 actual source bytes / 64 items (current experimental cap) — enforced only with `ZVEC_RAG_FRAGMENT_RELEVANCE` (or `ZVEC_RAG_FRAGMENT_SELECT_V2`); the default indexed-search path applies group limits (`DEFAULT_CONTEXT_LIMIT` 10, `DEFAULT_CONTEXT_TOTAL_LIMIT` 30) and no byte cap |
| Serialized response | Independently measure all metadata, wrapper, source bytes and tokens; do not infer total response cap from source cap |
| Retrieval work | Explicit max route/depth/hydration/read/time limits; numerical policy to freeze before qualification |
| Memory | Bounded indexing live bytes, candidate pool, cache and query materialization; numerical RSS/PSS limits to agree |
| Index lifecycle | Incremental by default; no production rebuild/format change implied |

The original R0 pilot had different item/read/call constraints; do not silently replace its frozen contract with this research cap [P4]. Reserve <=3/4096 B belongs to the latest experimental implementation, not product architecture. Budget changes require owner decision and measured trade-offs.

## 9. Non-goals

No chatbot, autonomous agent, compiler/LSP replacement, enterprise GraphRAG, new database platform, mandatory neural reranker, LLM-generated whole-repo summaries, live business DB access, or special-case language/benchmark pipelines. No requirement to reproduce all competitors' capabilities. Do not remove upstream direct search, human workflows or document search.

## 10. Acceptance contract

| Gate | Required evidence |
|---|---|
| Correctness | Exact source bytes/ranges, scope, stale/integrity checks, no unsupported verified relation, bounded behavior on errors/cancel |
| Compatibility | Existing search and disabled behavior parity on declared scope; CLI/MCP/daemon equivalence and lifecycle tests |
| Acquisition | Index coverage and candidate recall measured separately; misses classified as discovery/representation/retrieval/assembly |
| Evidence quality | Frozen independent holdout; assertion gains AND losses, sufficiency, precision, source/token budget, per-language/query-class breakdown |
| Product value | Same external agent/model/config, fair grep/read baseline, blind correctness/citation grading; total calls, tokens, cost, wall time, residual context and abstention |
| Resources | Paired p50/p95 latency, CPU, RSS/PSS, indexing time/peak memory/disk, no-op and incremental behavior; separate warm/cold and host load |
| Release | Packaging, native ABI/library identity, supported platforms, rollback, explicit owner approval |

Hard integrity failures are never traded for recall. Numerical quality/cost targets and allowed regressions remain owner-open; freeze before running, never reinterpret a failed gate as PASS. Reused holdouts are regression cohorts for changed policy, not fresh independent validation. Measure actual rendered packs; distinguish source evidence metrics from final-answer performance.

## 11. Baseline and decision record

Maintained core: RC3 lineage, canonical `main` documented at pinned `7a2d1ba` [P2/P3]. Research: TES and offline v3; reported Rust opt-in answerability with candidate-pool IDF and displacement guard, not exact v3 port [R2–R5]. Default-on NO-GO. See [13](13-RAG-ANSWERABILITY-20261128.md) for reported numbers and limits. R0–R6 remain historical canonical plan; one-request engine direction is a proposed evolution of acquisition/assembly ownership, not retroactive redefinition of R4 or evidence that R5/R6 passed.

Design references: upstream [P1], native Zvec [P5], existing Rust boundaries [P3], original RAG [P4], and the nine external projects [E1–E9] analyzed in [12](12-EXTERNAL-TOOLS-REFERENCE.md). No external benchmark is proof of performance on zg.

Adoption of this document alone authorizes no implementation rewrite, schema migration, benchmark, reindex, merge, push, deployment or default change.
