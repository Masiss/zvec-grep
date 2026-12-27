# ZVEC-GREP Design and User Behavior

Status: **canonical user-observable design**; reviewed against source and subsystem specifications on 2026-12-27.
Authority: [`PRODUCT.md`](PRODUCT.md) defines product intent and commitments. This document describes how people and agents experience those commitments. [`ARCHITECTURE.md`](ARCHITECTURE.md) owns implementation boundaries; [`ENGINEERING.md`](ENGINEERING.md) owns change and verification obligations; [`PERFORMANCE.md`](PERFORMANCE.md) owns measurements and qualification state. Detailed contracts live in [`docs/specifications/`](docs/specifications/README.md).

## 1. Reading behavior and status

Current Rust source and tests define **CURRENT** behavior. Product and subsystem specifications define the intended contract. Known implementation differences belong in [`docs/specifications/alignment-plan.md`](docs/specifications/alignment-plan.md), not in assumptions hidden in examples.

- **CURRENT** — implemented behavior with source/test evidence; not automatically release- or production-qualified.
- **TARGET** — an intended contract or capability not yet shown to be fully implemented.
- **EXPERIMENTAL** — optional or research-facing behavior whose support/scale envelope is limited.
- **QUALIFIED** — evidence for a named artifact, configuration, workload and environment only; never a blanket guarantee.
- **UNKNOWN / NOT QUALIFIED** — evidence is absent, incomplete, contaminated, or does not cover the claim.

A green unit or crate test does not by itself qualify a package, native SDK, model runtime, recovery path, or end-to-end performance claim.

## 2. User mental model

ZVEC-GREP is one local-first retrieval engine with multiple adapters. A user can search source text directly, or maintain a workspace index for lexical, semantic, structural and context retrieval. The CLI, local daemon, MCP transport and embedded Rust API should express the same engine semantics; they differ in input/output, process lifetime, progress and authorization, not in ranking or storage policy.

Core retrieval answers **which existing workspace evidence is relevant and where it came from**. Context retrieval ranks and groups addressable candidates. The separate verified-evidence API checks source identity and bounds its output and acquisition. The current context response has no global content-byte/token budget. Callers direct the task, interpret evidence and produce answers. The engine orchestrates retrieval within a request.

## 3. Interaction surfaces

| Surface | User-facing role | Contract owner |
|---|---|---|
| `zg` / `zg-cli` | Search, index, inspect status/readiness, configure, install and manage a local server. Human-readable output is for people; structured output is for tools. Progress/diagnostics must not corrupt result streams. | `crates/zg`, `crates/zg-cli`; [`crates/zg/tests/`](crates/zg/tests/), [CLI/interface spec](docs/specifications/subsystems/interfaces-daemon.md) |
| Local daemon | Reuses workspace runtimes, watchers, jobs and model/index residency across requests. It is a local service, not a hosted control plane. | `crates/zg-daemon`, `crates/zg-daemon-protocol`; [`crates/zg-daemon/src/workspace_runtime/tests/`](crates/zg-daemon/src/workspace_runtime/tests/) |
| MCP | Exposes engine-backed search/context capabilities to agent hosts. The `agent` toolset is the constrained default; `full` is an explicit broader surface. MCP does not call CLI internals to implement retrieval. | `crates/zg-transport-mcp`, [MCP parity tests](crates/zg/tests/server_lifecycle/mcp_parity.rs), protocol and authorization specs |
| Rust engine API | Typed `ZvecGrep` application boundary for direct embedding. Callers choose domain options, not native handles or artifact URLs. | `crates/zg-engine/src/api/`, engine integration tests under [`crates/zg-engine/tests/`](crates/zg-engine/tests/) |

The root [`README.md`](README.md) is the operational command guide. This overview intentionally does not duplicate its full flag reference or MCP schema.

## 4. Search and context semantics

### Direct lexical search

The direct `--rg` path searches the current file tree without opening the persistent index, starting a model runtime, or requiring the daemon. It is the low-startup, model-free path for exact text/pattern search. Managed argument parsing, file selection, path display and output presentation remain shared engine behavior where appropriate. The embedded native search primitive is used; a system `rg` executable is not a build prerequisite.

### Indexed retrieval

Indexed routes operate over a workspace index and can use lexical/FTS, vector/semantic, structural metadata, or a fused route as configured. A semantic route requires a compatible vector collection and model capability; model unavailability or authorization failure is an explicit state, not permission to silently substitute a different model or fabricate semantic results. Existing persisted index type/version is respected; unsupported or corrupt state follows the documented error/recovery contract rather than an undocumented auto-migration.

The CLI joins positional words into one hybrid query. Explicit `--hybrid`, `--fts` and `--vector` query groups remain distinct. Managed `--rg` retains pattern/path syntax. See the examples and compatibility note in [`README.md`](README.md) and the exact route contract in [`retrieval-context-rag.md`](docs/specifications/subsystems/retrieval-context-rag.md).

### Context and external-agent boundary

**CURRENT.** Context retrieval returns addressable candidates with source coordinates. `limit` applies per query group; global ordering gives primary groups coverage priority but does not currently cap the returned union by bytes or items. Verified evidence assembly has separate item, content-byte and source-acquisition limits. The core has no generation operation, and generation options are not part of the current indexed-search contract.

**TARGET.** A request for understanding can return a relevant definition together with its condition or exception and related source, even if the caller supplied no names. The caller sees which passages actually arrived, what connects them, how each was checked and what remains ambiguous, stale, omitted or unsupported. They can narrow scope, follow a result or recheck the original without reconstructing offsets. Changed evidence loses its prior validity. Direct lookup remains independent. See [RAG product intent](docs/rag/RAG-PRODUCT.md).

## 5. Workspace, indexing and freshness

A workspace is resolved from an explicit root or supported workspace markers; Git presence alone is not a prerequisite. Persistent state is kept under `.zvec-grep/` in the workspace, while user-scoped configuration, authorization, daemon state and model caches live under the user's home configuration as documented by the subsystem specs.

The user-visible refresh modes are part of the query contract:

| Request mode | Direct mode | Resident/server mode |
|---|---|---|
| Default | `off`: query the current index without automatic update. Direct lexical `--rg` reads source files and is independent of the index. | `background`: serve the current index and expose freshness/background-refresh status while update work is managed by the server. |
| `wait` | Wait for the requested freshness/update work before serving. | Same wait-for-freshness behavior. |
| `off` | No automatic update. | No automatic update. |
| `background` | Unavailable; CLI warns and falls back to `off`. | Use current index while background refresh proceeds; status may be `possibly_stale`. |

Exact route/timeout/admission details are defined in [`retrieval-context-rag.md`](docs/specifications/subsystems/retrieval-context-rag.md) and [`interfaces-daemon.md`](docs/specifications/subsystems/interfaces-daemon.md). Current coverage includes [`freshness_probe.rs`](crates/zg-engine/tests/freshness_probe.rs), daemon freshness tests, and CLI refresh/output tests.

The user-visible lifecycle is:

1. Discover/select files under the workspace's scan and ignore policy.
2. Extract text and supported structural metadata; invoke a model only for routes requiring one.
3. Build or update the index through the engine's single-writer coordination.
4. Publish/recover by path: full builds and rebuilds stage a new generation and expose it atomically at manifest commit; incremental refresh holds exclusive writer admission and mutates in place with WAL recovery, without previous-generation rollback. Normal read sessions are drained during mutation, while eligible `Off`/`Background` context queries may borrow the active writer session. That updating view is lifetime-safe but is not a query-wide immutable snapshot. Safe recovery may leave partial but structurally usable mutation results that a later successful refresh must converge; failed or unsafe recovery returns an error/status instead of a healthy-looking success.
5. Serve reads under the selected freshness policy; explicit refresh/rebuild and watcher-driven updates converge through the same workspace ownership rules.

A successful command means the operation returned according to its contract. It does not imply that every source file was indexable, that an index is production-qualified, or that a stale view was refreshed unless the requested freshness policy requires it. Status/readiness checks are diagnostics, not substitutes for query, recovery or integrity tests.

## 6. Configuration, privacy and failure behavior

- Effective configuration precedence is deterministic across surfaces: defaults → user config → workspace manifest settings → environment overrides → request options. Path rules, validation and invalid-value handling are defined in [`workspace-config-authorization.md`](docs/specifications/subsystems/workspace-config-authorization.md); do not invent precedence in a CLI or transport adapter.
- Local processing is the default product posture. Direct lexical search needs no model; persistent indexed creation currently requires an embedding model. Remote embedding requires configured capability and explicit authorization. The current core has no generation operation. Model artifact downloads follow catalog/integrity/cache policy and do not imply permission to send source remotely. Requests must respect grant/revoke, secret-redaction and scope checks.
- Errors identify the failed operation and preserve typed causes at the engine boundary. Adapters may map errors for their interface, but should not turn authorization, incompatible format, corruption or provider failures into success-shaped empty results.
- Compatibility is explicit for CLI/MCP schemas, configuration and persisted formats. Existing index formats are not silently migrated or rebuilt merely because a newer implementation exists.
- Recovery guarantees are path-specific. Full rebuild publication keeps the prior generation until manifest commit. Incremental writes mutate in place and rely on WAL recovery plus a later successful refresh for convergence. Published readers are admitted through workspace locks; eligible `Off`/`Background` queries may borrow the active writer, and the response labels that updating read view without promising an immutable query snapshot. If storage cannot be recovered safely, return a typed error or recovery/freshness status; do not serve it as healthy or report a successful refresh. See [`indexing-storage.md`](docs/specifications/subsystems/indexing-storage.md).

## 7. Current behavior and qualification boundary

| Area | Current/intended state | Evidence boundary |
|---|---|---|
| Direct lexical search | **CURRENT**; model/index/daemon independent. | CLI and engine path-search tests; command behavior in `README.md`. |
| Indexed lexical, semantic and hybrid retrieval | **CURRENT**, conditional on index contents, selected route, model availability and configured policy. | Retrieval/FTS/model specs and engine integration tests; no universal ranking or latency guarantee. |
| Structural/code-outline evidence | **CURRENT** for supported languages and extraction contracts. | Extraction tests and `docs/code-outline-fix-e2e-baseline-20261220.md`; unsupported language behavior remains explicit. |
| Context retrieval and verified evidence assembly | **CURRENT** with distinct limits; no global context byte/token budget and no core generation operation. | Context/RAG subsystem spec and `api/evidence.rs`. |
| Answer generation and agent orchestration | **External responsibility**. | Not implemented in `zg-engine`; external agents consume verified evidence. |
| Workspace mutation and restart recovery | Implemented path-specific contracts; validate the exact operation and native SDK. | Indexing/storage specs, crash/reopen/WAL tests, and receipts linked from [`PERFORMANCE.md`](PERFORMANCE.md). |
| Latest native write candidate as a whole product | **NOT QUALIFIED**. Component results exist; global E2E performance qualification and a global cost floor do not. | [`PERFORMANCE.md`](PERFORMANCE.md), especially the 0121–0125 and queue-accounting evidence. |

No fixed throughput, memory, quality or latency SLA is implied unless a separately versioned acceptance contract names the workload, artifact, environment and threshold. Product acceptance is correctness, provenance, privacy, bounded resource behavior, compatibility and appropriate release qualification—not merely command success.

Target-only behavior must be named in the relevant product/subsystem contract and tracked in the alignment ledger; no dated research proposal silently becomes CURRENT. The latest native write candidate remains NOT QUALIFIED at whole-product E2E level even though individual components and an exact-SDK engine suite have evidence.

## 8. Change map

For a source-level change map by responsibility, read [`ARCHITECTURE.md`](ARCHITECTURE.md) section 10. For current tests and verification requirements, read [`ENGINEERING.md`](ENGINEERING.md) and the relevant subsystem spec. This design overview is a contract map, not a second implementation inventory.
