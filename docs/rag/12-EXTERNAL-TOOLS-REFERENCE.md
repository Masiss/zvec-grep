# 12 — External tools: architecture reference

**Date:** 2026-11-28. **Status:** public documentation review; design implications are INFERRED. Not a comparative benchmark or a full code audit. Owner supplied eight projects and then added CodeGraph. Links and source IDs in [SOURCE-REGISTER-DELTA.md](SOURCE-REGISTER-DELTA.md). Mutable branch URLs describe material reviewed during this session, not immutable release evidence.

## 1. Evaluation lens

Preserve upstream zg's ripgrep/BM25/vector unified local-first search and native Zvec core [P1–P5]. Compare representation, acquisition, matching, assembly, verification, operational footprint and product outcome; not feature counts. Engine-driven single request without mandatory external LLM is the current target. Other projects can rely on agent orchestration or larger models; their benefits are not automatically transferable.

## 2. Reference matrix

| Tool | Documented mechanism | Learn / consider | Do not import by default |
|---|---|---|---|
| Kensaku [E1] | Local file/text search; compact metadata; bounded extraction/write channel | Resource ownership, incremental indexing, separate warm/cold and RSS measurements | Desktop/file-search architecture as code RAG |
| Sweet Search [E2] | BM25F, CodeRankEmbed, routing, score fusion, exact symbol injection, typed graph expansion, contextual late interaction, context packaging | Distinct acquisition/matching/assembly; field-aware signals, exact anchors, useful span delivery | Whole neural stack, all ranking heuristics, adaptive budgets without cost evidence |
| Gortex [E3] | Persistent provenance-tiered code graph, SQLite FTS5/BM25 + baked GloVe-50d, adaptive fusion, AST windows mapped to symbols | Source identity, provenance and confidence; graph queries alongside hybrid search | SQLite/graph-first replacement of native Zvec; broad LSP/analysis platform |
| Graphify [E4] | Tree-sitter code graph, EXTRACTED/INFERRED edges, community analysis and scoped traversal | Distinguish extracted from inferred facts; useful compact relation paths | Graph-only retrieval or semantic processing of non-code by agent model |
| Archify [E5] | Agent-assisted source-backed architecture diagrams, static dependency diagnosis | Source-backed structural facts, explicit limits of analysis | Visualization or agent-driven authoring as retrieval core |
| Utopia [E6] | Ontology, bitemporal fact provenance, Tantivy/pgvector RRF, optional reasoning and agent queries | Identity, derivation, confidence, source validity | Enterprise ontology/DB/agent infrastructure |
| Repowise [E7] | Code graph, Git intelligence, deterministic no-prose option, generated docs, context assembler | Query-independent facts computed once, context assembly as distinct responsibility | Mandatory LLM prose, all risk/history features |
| RAGFlow [E8] | Document extraction, chunking, knowledge compilation, fused retrieval, agentic multi-step retrieval | Quality of representation and explicit ingestion/retrieval boundaries | Enterprise deployment and mandatory generative planning |
| CodeGraph [E9] | Local structural graph, source retrieval and call/path context, unified explore tool | Single-call experience, evidence granularity, compact peripheral context | Replacing hybrid search with graph-only foundation |

## 3. Deeper lessons from the closest tools

### Sweet Search — retrieval & matching

README documents a lexical/hybrid router, field-weighted BM25F, CodeRankEmbed retrieval, quantile-normalized convex combination with RRF fallback, exact-symbol anchor injection, graph expansion, LateOn-Code MaxSim and entity-aware packaging. The contextual token model (149M, with a reported 17M edge tier) is not equivalent to MaxSim over static Potion token vectors. The project's own cross-encoder experiment reportedly cost 3× and did not beat MaxSim. It reports 5–33% cheaper runs on 200 real tasks with equal total solve count (481 vs 481 across setups); these are publisher results, not zg measurements. [E2]

Implication: separate candidate discovery, candidate support signals and pack construction. Do not conclude that zg requires a second model, or that the prior static-Potion MaxSim NO-GO refutes contextual models. Keep one model and current representation unless a separately authorized experiment demonstrates meaningful product benefit.

### Gortex — source model & resolution

Gortex documents AST parsing, in-process resolvers, optional compiler-grade resolution, persisted provenance-tiered graph and a small default 50d GloVe table (~3.8 MB). Its searchable chunks preserve parent symbol identity; graph centrality and edge provenance are additional signals. It also has many heuristic refinements and a large tool surface. [E3]

Implication: Zvec-backed fragment retrieval may coexist with source entity ownership and typed relations; do not aggregate away fragment-specific evidence signals. Structural reachability is not answerability. Confidence must reflect resolution quality, not just edge presence. Reuse zg's own sidecar and metadata only where evidence supports useful coverage.

### CodeGraph — single request & context representation

CodeGraph describes returning source, structural relations and call paths to agents instead of requiring repetitive file discovery. Its product documentation reports 44% lower cost and 62% fewer processed tokens on seven repos in its 2026-08 evaluation, but also approximately 80% more residual retrieval context at the end of multi-turn sessions. These are self-reported, different metrics, not contradictory; not a head-to-head comparison. [E9]

Implication: optimize both useful evidence in one response and session-level token cost. Core evidence should retain exact source; peripheral structural facts may be compact and explicitly typed, not counted as source evidence. An internal multi-operation request does not require many public MCP tools. The exact explore algorithm and current tool surface require source-level confirmation before borrowing implementation.

### Repowise and Graphify — index-time knowledge

Repowise's architecture document describes a ContextAssembler for wiki generation that selects source, signatures, graph, Git and related materials under a token budget; no-prose indexing can avoid LLM generation. This specific assembler is for generation, not proof of the same runtime query policy. Graphify's deterministic code extraction distinguishes explicit and inferred edges; non-code semantic passes may use an assistant model. [E4/E7]

Implication: compute query-independent source facts when beneficial; calculate query relevance at request time. This is not proof that prior zg Reflection variants worked, nor a mandate to precompute broad knowledge graphs. Keep provenance and generation binding.

### Remaining references

Kensaku's benchmark docs distinguish metadata-only memory, full search, index-format comparison and crawl; its bounded extraction/write path is relevant to zg's reported per-file staging footprint. Utopia's temporal provenance inspires validity contracts, not ontology adoption. RAGFlow 1.0 documentation describes knowledge compilation and model-driven retrieval; relevant to conceptual separation but not the local CPU dependency envelope. Archify's source-backed diagnosis is a structural extraction reference, not an evidence matching model. [E1/E5/E6/E8]

## 4. Adopt principles, not architecture clones

| Design concern | Reference | zg decision (proposed) |
|---|---|---|
| Native retrieval | Upstream + Zvec | Preserve core, explicit filters, regex, FTS and vector |
| Query-independent source representation | Gortex, Graphify, Repowise | Common source model bound to native generation; optional validated facts |
| Matching | Sweet Search | Reusable signals with explicit scope and provenance; no compulsory extra model |
| Assembly | CodeGraph, Sweet Search, Repowise | One context budget authority; source spans may differ from retrieval chunks |
| Verification | Graphify, Utopia | Distinguish direct evidence, inferred/candidate and unknown |
| Footprint | Kensaku | Bound live allocations; measure actual indexing/runtime |
| Knowledge compilation | RAGFlow | Only deterministic, useful, bounded data enrichment fits current constraints |

No claim that any one competitor solves zg's C# residual misses. Do not use self-reported competitor benchmark numbers to set numerical zg gates. A same-corpus comparative evaluation would require separately approved harness, version, hardware, resource and model identities, and fair tool contracts.
