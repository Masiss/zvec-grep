# ZVEC-GREP Product Specification

Status: **canonical product specification**; reviewed against current source on 2026-12-27.
Scope: the independent, Rust-native ZVEC-GREP product in this repository.
Change control: product-level behavior changes require updating this document. User-observable behavior is described in [`DESIGN.md`](DESIGN.md), implementation ownership in [`ARCHITECTURE.md`](ARCHITECTURE.md), engineering obligations in [`ENGINEERING.md`](ENGINEERING.md), and performance evidence/qualification in [`PERFORMANCE.md`](PERFORMANCE.md). The five canonical overviews govern their respective concerns; detailed invariants live in [`docs/specifications/`](docs/specifications/README.md) and durable decisions in [`docs/decisions/`](docs/decisions/README.md).

## 1. Product identity and purpose

ZVEC-GREP is a **lightweight, local-first, Rust-native engine for generic intelligent information retrieval and context**. It helps people, applications and agents find, connect and verify information in a workspace. Code is the first development domain. Supported text, documents, configuration and data can coexist in the same workspace. Retrieval and structural support depend on format and operation.

It is an independent product, not a distribution or adaptation of the upstream `zvec-grep` project. Upstream material is provenance/context only, not current product authority. The product is implemented in Rust, runs on developer machines and CI hosts, and keeps workspace content and index storage under user control.

The product exists to solve three linked problems efficiently:

1. **Find references quickly.** Search source text directly without requiring an index or an embedding model.
2. **Retrieve and assemble useful workspace context.** Maintain a persistent local index with lexical, structural, and semantic signals, then return compact, addressable evidence instead of dumping whole files.
3. **Expose the same retrieval semantics to people and agents.** Provide a CLI, a long-lived daemon, MCP tools, a typed Rust engine API, and native integration boundaries without duplicating retrieval logic.

The primary design philosophy is: **one engine, clear execution paths, explicit ownership, small public contracts, and predictable resource use**.

### Capability status and qualification

Use these labels consistently across product and design documentation:

- **CURRENT** — implemented behavior supported by current source/tests; not automatically release-qualified.
- **TARGET** — intended product or subsystem contract whose implementation is incomplete or not yet evidenced.
- **EXPERIMENTAL** — optional/research-facing behavior with a limited support envelope.
- **QUALIFIED** — verified only for the named artifact, configuration, workload and environment.
- **UNKNOWN / NOT QUALIFIED** — the evidence does not establish the stated claim.

Feature availability and qualification are separate axes. A feature can be CURRENT while its performance, package, platform or production deployment remains NOT QUALIFIED. The detailed gap ledger is [`docs/specifications/alignment-plan.md`](docs/specifications/alignment-plan.md); performance claims are bounded by [`PERFORMANCE.md`](PERFORMANCE.md).

## 2. Users and operating contexts

People, applications and agents work within the same workspace boundaries.

- People searching local material, including developers navigating code from a terminal.
- Agents and assistant hosts retrieving workspace context through MCP or the local daemon.
- Rust applications embedding `zg-engine` directly.
- Package and CI operators building, testing, and qualifying local native artifacts.

Supporting operating contexts:

- A real project workspace, identified by a `.zvec-grep/` directory discovered from a working directory or an explicit root.
- The user's home configuration under `.zvec-grep/`, containing daemon state, authorization, configuration, model caches, and logs as applicable.
- An offline/model-free workflow for direct lexical search and FTS queries against an already-built index. Creating the current persistent indexed store requires an embedding model, even when later queries use FTS only.
- A model-backed workflow when semantic indexing or semantic query capability is requested and a model artifact is available.

The product does not require a hosted service, a specific editor, or an always-running daemon for basic CLI use.

## 3. Capability contract

### 3.1 Direct lexical search

The direct lexical path returns text matches using native lexical search behavior and does not depend on the persistent index or on embedding models. It supports:

- regex-style content search over workspace files with include/exclude and file-type rules;
- surrounding line context, match previews, source locations, and machine-readable output;
- optional file-outline or structural forms where exposed by the CLI;
- deterministic ordering and explicit truncation/limit behavior.

Direct lexical search is available immediately, is cheap for one-off queries, and is intentionally independent from indexed retrieval. It must never silently require model initialization or index publication.

### 3.2 Indexed retrieval

The indexed path maintains a persistent workspace index and returns evidence rooted in indexed content. It supports:

- full-text/keyword retrieval;
- semantic vector retrieval when a selected embedding model and vector collection are available;
- hybrid/fused retrieval over available lexical and semantic evidence;
- structural symbol search and code-outline metadata for supported code languages;
- Markdown-aware metadata and chunks;
- incremental refresh from file changes, watcher events, and explicit rebuilds;
- filters, limits, result previews, and evidence coordinates.

The engine chooses or runs the retrieval routes required by the request. Missing optional model/runtime capability must produce an explicit documented result or error, not a fabricated semantic result. Indexed responses remain addressable to workspace files, source ranges, symbols, and index identity.

### 3.3 Context assembly

Context retrieval is an indexed-retrieval consumer. `ContextOptions.limit` bounds each query group's ranked search, while the engine deduplicates and globally orders the returned candidates with primary-group coverage priority. The current response also retains per-group `ContextItem` values for compatibility. It does not enforce a global content-byte or token budget, and context selection may return the complete deduplicated candidate set. Do not describe those results as a bounded evidence pack.

The separate verified-evidence API validates source hashes and byte ranges and bounds returned item count and content bytes. It also caps acquisition at 256 requests, 64 source files and 64 MiB read per operation; acquisition-cap hits are explicit gaps. A future globally budgeted context contract must define selection, global output ownership and transport compatibility before it is marked CURRENT.

### 3.4 RAG

**CURRENT.** Core provides the retrieval, structural facts, context ordering and separate evidence checks described above. Core is complete for this development campaign and remains in maintenance. [Release and performance qualification](PERFORMANCE.md) remain separate. ZG has no answer-generation operation.

**TARGET.** For supported information needs, ZG proactively chooses and combines retrieval operations, follows relevant structure and relationships, acquires complementary material and delivers compact, bounded, source-grounded context. It distinguishes observations, supported relationships, candidates and gaps. Callers can inspect, verify, refine and extend evidence across turns. They own task planning, hypotheses, semantic judgment, final answers and actions. Ordinary supported inquiries should benefit from engine intelligence on the initial request.

Judge value by better grounded task outcomes at comparable total cost or materially less total work at comparable quality. Compare with ripgrep and native reads, existing ZG and, for overlapping document workloads, a qualified Docling-based retrieval stack. Preserve low-friction exact search. Generic qualification requires demonstrated reuse beyond code. See the [retrieval contract](docs/specifications/subsystems/retrieval-context-rag.md) and [owner direction](docs/rag/RAG-PRODUCT.md).

### 3.5 Code outline and structural metadata

**TARGET.** Code-outline and parser intelligence evolve independently, with ambitions beyond conventional LSP capabilities where useful. RAG consumes available structural facts within their stated authority.

**CURRENT.** For supported languages, the engine integrates the production `code-outline` parser frontend and persists declaration metadata (symbol type, name, scope, signature, documentation, visibility, language). Supported languages are C, C++, C#, Go, Java, JavaScript, Python, Rust, and TypeScript. Code-outline is an extraction/metadata capability; experimental parser decomposition and alternative semantic parsers are not product capabilities. Unsupported or unparseable files remain searchable as text where their file format permits it.

### 3.6 Interfaces

The same engine semantics are exposed through bounded interfaces:

- **CLI (`zg`)**: direct and daemon-backed operations for lexical search, indexing, status, indexed search/context retrieval, configuration, authorization, installation/MCP setup, and model/artifact management.
- **Daemon**: a user-scoped local loopback server managing workspace runtimes, watchers, background jobs, index/session caches, and MCP streams. It exposes a versioned internal daemon protocol and loopback HTTP/MCP endpoints. It prevents duplicate ownership of mutable workspace index state across concurrent requests.
- **MCP transport**: stdio and HTTP MCP tool exposure translating tool calls into typed engine requests. MCP preserves tool schemas, freshness and workspace coordinates, progress, and authorization semantics; it is not a separate retrieval engine.
- **Rust engine API (`zg-engine`)**: the internal application boundary, centered on `ZvecGrep` and typed request/result/error types. Applications use this API rather than reaching into storage internals.
- **Native boundaries**: native index storage, FP16 vector representation, model execution adapters currently used for embeddings, and host-native process/file integrations stay behind owning crates/FFI modules. Backend availability does not imply a core answer-generation operation.

Interface-specific presentation may differ, but retrieval ranking, evidence semantics, index format, authorization decisions, model defaults, and lifecycle guarantees are defined once in the engine and shared.

### 3.7 Workspaces, configuration, and lifecycle

A workspace owns a `.zvec-grep` directory with its index, staging, sidecar state, lock/lease files, and local metadata. Moving a workspace requires moving the source tree and `.zvec-grep` together; moving only the metadata directory is unsupported. Configuration merges defaults, user configuration, workspace configuration, and request options according to the documented precedence. Authorization for remote embedding or model access is explicit and stored separately; it is never inferred merely from a query or index operation. Watchers, jobs, model runtimes, and index sessions have bounded lifetimes and clean shutdown semantics.

### 3.8 Compatibility

Public CLI/MCP behavior, persisted index version handling, daemon framing/protocol compatibility, error semantics, ranking behavior, embedding defaults, and recovery behavior are contracts. Unsupported persisted formats must be rejected or require an explicit rebuild/migration as documented; they must not be silently interpreted with different semantics. The retired TypeScript implementation and captured fixtures are legacy/upstream compatibility evidence, not a runtime dependency or an authority over current Rust behavior.

### 3.9 Capability and qualification snapshot

| Capability | Product state | Acceptance boundary |
|---|---|---|
| Direct lexical search | **CURRENT** | Must remain usable without opening the index, starting a model runtime or requiring the daemon. Evidence: [`path_search/tests.rs`](crates/zg-engine/src/pipelines/path_search/tests.rs), [`rg_files.rs`](crates/zg/tests/rg_files.rs). |
| Indexed lexical, semantic and hybrid retrieval | **CURRENT** | Semantic behavior depends on a compatible index/model route; missing optional capability is explicit, never fabricated. Evidence: [`indexed_search/pipeline/tests.rs`](crates/zg-engine/src/pipelines/indexed_search/pipeline/tests.rs), [`fts_query.rs`](crates/zg-engine/tests/fts_query.rs). |
| Structural/code-outline retrieval | **CURRENT** for supported languages | Unsupported or unparseable files remain text-searchable where their format permits; parser support is not universal. Evidence: [`outline/tests.rs`](crates/zg-engine/src/extraction/code/outline/tests.rs), [`csharp_coverage.rs`](crates/zg-engine/tests/csharp_coverage.rs). |
| Context retrieval and verified evidence assembly | **CURRENT**, with distinct bounds | Context search has per-group limits and deterministic global ordering but no global content-byte/token budget. `api::evidence::assemble` bounds items, content bytes, request count, unique source count and source bytes, returning explicit gaps. Evidence: [`indexed_search/context/tests.rs`](crates/zg-engine/src/pipelines/indexed_search/context/tests.rs), [`api/evidence.rs`](crates/zg-engine/src/api/evidence.rs). |
| Answer generation | **NOT PROVIDED by the core** | Callers own semantic judgment and answer generation. Model runtimes in the current core serve embedding operations. |
| CLI, daemon, MCP and typed Rust API | **CURRENT** | Adapters preserve engine semantics and protocol/authorization boundaries. Evidence: [`mcp_parity.rs`](crates/zg/tests/server_lifecycle/mcp_parity.rs), [`server_lifecycle.rs`](crates/zg/tests/server_lifecycle.rs). |
| Latest native write candidate as a complete product | **NOT QUALIFIED** | Component evidence exists, but global E2E performance qualification and a global cost floor do not. See [`PERFORMANCE.md`](PERFORMANCE.md). |
| Any explicit target-only behavior | **TARGET only if named by a detailed contract** | This overview does not promote dated proposals or research hypotheses into product promises. Check the owning subsystem spec and the historical [`alignment-plan.md`](docs/specifications/alignment-plan.md) provenance. |

The product defines resource-efficiency objectives, not a universal latency/throughput SLA. Any implementation not established as CURRENT remains TARGET only where a subsystem/contract specification names it; do not infer target behavior from a dated proposal. A release or production claim must name the relevant version, model/index type, workload, platform and qualification evidence.

## 4. Explicit non-goals and boundaries

ZVEC-GREP is not:

- a hosted search service, multi-tenant cloud platform, or remote code-indexing SaaS;
- a general-purpose vector database or replacement for `zvec`;
- a JavaScript/Node.js application, compatibility shim, or wrapper around the upstream TypeScript product;
- an IDE/UI application or universal note-taking system;
- a research platform for experimental parser decomposition, alternate retrieval representations, or Flat-RAM replacement, unless separately approved as a product change;
- a system that uploads source content, queries, or credentials by default;
- a guarantee that every file format is parsed semantically. Unsupported files may be treated as opaque or text under file/scanning rules.

New vector fragment collections default to the Flat index integration (ADR 0010). HNSW remains an optional, supported backend and existing HNSW indexes remain readable without automatic migration or rebuild. Graph capabilities remain optional/experimental.

## 5. Quality requirements

Products built from these specifications must meet the following observable qualities.

### 5.1 Correctness and evidence integrity

- Results must refer to real workspace files/ranges and preserve source provenance; missing or stale files must be reported as explicit gaps/status, not fabricated matches.
- Indexing must be lossless with respect to scan coverage: any file accepted by scan rules is either indexed, left unchanged, or reported as failed/skipped with a reason.
- Full builds and rebuilds publish atomically from admitted readers' perspective: they observe the previous complete generation or the new complete generation, never a half-written directory swap. Incremental refresh mutates the active generation in place under exclusive writer admission and drains normal read sessions; indexed `Off`/`Background` queries may borrow the registered writer session and do not receive a query-wide immutable snapshot. Incremental refresh does not publish a replacement generation or promise rollback.
- Ranking and tie-breaking must be deterministic for identical inputs and index state.
- Authorization and scope checks must happen before remote model use or workspace mutation.

### 5.2 Reliability and recovery

- Full build/rebuild crash or cancellation before manifest commit preserves the previous published generation; interrupted publication is recovered through the durable build record or fails closed. Incremental refresh is in-place and may leave partial native/WAL state after failure or cancellation. Recover WAL before reuse; if recovery cannot establish a usable store, return a typed error or recovery/freshness status. A failed pass must not report success. After safe recovery, a subsequent successful refresh converges to current workspace state; previous-generation rollback is not required for incremental refresh.
- A malformed, outdated, or partially written index must fail with a typed, actionable error or trigger the documented rebuild path.
- Concurrent CLI, daemon, MCP, watcher, and direct requests must not corrupt shared workspace state. Mutable index ownership is serialized per workspace. Read results report whether they used the published session, a writer-borrowed updating session, or completed after refresh; the updating view does not claim immutable logical snapshot consistency.
- Daemon restart is safe for persisted state; in-memory prompts/jobs/caches are explicitly ephemeral.
- File deletions, renames, and rapid watch bursts must converge to the current workspace state.

### 5.3 Security and privacy

- Workspace content stays local unless a user explicitly invokes a remote-capable operation under its authorization policy.
- Tokens, API keys, and credentials are redacted from logs/errors and never persisted in URLs or plain daemon records.
- Daemon endpoints bind to the intended local scope, enforce origin/authentication rules, and validate inputs at boundaries.
- Path traversal, symlink loops/escapes, malicious archive/path names, and untrusted model/package inputs are handled defensively at their owning boundary.
- MCP/CLI/daemon tools cannot bypass engine authorization by choosing a different transport.

### 5.4 Performance and resource efficiency

- Direct lexical search avoids index startup, model loading, and daemon startup when not needed.
- Indexed startup/cold search has bounded, measured latency; model runtimes initialize lazily and are reused within explicit ownership scopes, not per request.
- Memory use is bounded by configured budgets, selected result windows, streaming/batching, and idle eviction. The engine must not materialize an entire workspace or vector collection unnecessarily.
- Index storage uses compact vector representation (FP16 fields) and preserves required precision behavior; writes use bounded micro-batches with backpressure.
- Long operations are cancellable, report progress where supported, and do not block unrelated workspaces.
- Performance claims must be backed by reproducible benchmark evidence under recorded host conditions; no unmeasured claim is a requirement of correctness.

### 5.5 Observability and operability

- Errors are typed enough for callers to distinguish invalid input, authorization, unavailable model/runtime, stale/unsupported index, busy/locked state, cancellation, and I/O failure.
- Daemon status/health, job state/progress, and index freshness are inspectable without reading internal files directly.
- Logs have stable locations, respect severity configuration, avoid secret leakage, and separate bootstrap failures from runtime logs.
- User-facing diagnostics explain recovery actions (for example, rebuild or reauthorize) without requiring source inspection.

## 6. Resource-efficiency objectives

These are engineering objectives rather than fixed marketing numbers:

1. **No unnecessary work on the direct path.** One-off lexical search must not initialize the index, model runtimes, or daemon.
2. **One mutable writer per workspace.** Serialize index mutation through an engine-owned lease/session so concurrent processes/requests cannot duplicate heavy work or corrupt state.
3. **Reuse expensive resources on the resident path.** Daemon runtime, models, index read sessions, and watcher state are reused with idle expiration and explicit shutdown.
4. **Stream and batch.** Scan/extract/embed/commit stages process bounded batches; large results and index writes are paginated or bounded; cancellation is checked at stage boundaries and within expensive loops.
5. **Prefer existing copies and existing work.** Incremental refresh reuses unchanged file rows and index state; retrieval reuses indexed metadata/embeddings rather than recomputing them.
6. **Keep unused optional features out of the hot path.** New vector collections use Flat by default (ADR 0010); unselected HNSW/graph modes, alternative parsers, and unused native capabilities must not be loaded or paid for.

## 7. Documentation and authority

Current normative knowledge is in:

1. [`PRODUCT.md`](PRODUCT.md) — product identity, commitments, scope and non-goals.
2. [`DESIGN.md`](DESIGN.md) — user-visible behavior, surface semantics and current/target boundaries.
3. [`ARCHITECTURE.md`](ARCHITECTURE.md) — ownership, data/control flows, persistence and recovery invariants.
4. [`ENGINEERING.md`](ENGINEERING.md) — change discipline, verification, resource and maintenance obligations.
5. [`PERFORMANCE.md`](PERFORMANCE.md) — measured costs, accepted/rejected hypotheses and qualification limits.
6. `docs/specifications/` — detailed subsystem, contract, native, verification and alignment specifications.
7. `docs/decisions/` — product-wide architecture decision records.

For RAG, the [owner direction](docs/rag/RAG-PRODUCT.md) supplies the detailed product goals behind §3.4 and the [roadmap](docs/rag/RAG-ROADMAP.md) orders intended outcomes. This overview and the [subsystem specification](docs/specifications/subsystems/retrieval-context-rag.md) record the canonical TARGET. Proposals require review before adoption. Source and tests establish CURRENT behavior.

Our accumulated technical design/research/benchmark/decision records are **project knowledge** (`docs/rag/`, `docs/refactor/`, `docs/release/`, `docs/archive/v1/`, `docs/archive/workspace-history/`, dated reports, `research/`, project benchmark suites/evidence, native rationale). They are inherited by and cited by canonical specifications; they are not automatically obsolete merely because dated, though individual proposals/statuses/paths may be superseded. Their rationale, constraints, measurements, and rejected approaches remain evidence.

**Upstream documentation** (original TypeScript archive, upstream benchmark suites/docs, dependency docs, inherited/mixed README portions) is separated by location and authority: it preserves upstream provenance/tool facts but does not define current ZVEC-GREP product architecture. See [`docs/README.md`](docs/README.md) for the full origin/location/authority map.
