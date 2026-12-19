# ZVEC-GREP Architecture Specification

Status: **authoritative architecture specification** (2026-12-19).
Authority: this document defines the target architecture and binding invariants for the Rust-native product described in [`PRODUCT.md`](PRODUCT.md). Engineering obligations are in [`ENGINEERING.md`](ENGINEERING.md). Subsystem details are in [`docs/specifications/`](docs/specifications/README.md).

## 1. Scope and interpretation

The repository is an engine-centered **modular monolith**. One engine library owns retrieval semantics, indexing, persistence coordination, models, authorization, and recovery. User-facing surfaces (CLI, daemon, MCP, host integration) adapt inputs and outputs; they do not implement competing retrieval or storage paths.

This document distinguishes:

- **AS-IS**: what the current source implements at this checkpoint.
- **Target invariants**: rules all implementation must satisfy going forward.
- **TO-BE corrections**: known deviations scheduled in [`docs/specifications/alignment-plan.md`](docs/specifications/alignment-plan.md). Until corrected, existing behavior is preserved, not silently reinterpreted.

Crate names and module paths in this document describe current ownership. Moving logic between modules inside the engine or removing a redundant dependency is preferred over adding new crates, traits, DTO layers, or abstract services.

## 2. Architecture stance

1. **Engine-centered ownership.** `ZvecGrep` is the typed application boundary. Indexing, retrieval, context assembly, configuration, authorization, model management, and lifecycle services live behind it.
2. **Two distinct retrieval paths.** Direct lexical search and indexed retrieval remain separate mechanisms with separate cost/availability properties. They may share pure primitives (file matching, text ranges, formatting), not an execution pipeline.
3. **Explicit boundary adapters only.** Keep boundaries that carry real value: native FFI, daemon protocol, MCP schemas, CLI rendering, and host-native integration. Do not create generic adapter frameworks around in-process calls.
4. **State follows the component that mutates it.** Workspace index state has one writer owner; readers use snapshots/sessions; model runtimes are owned by a runtime manager; daemon job/watch state is owned by the daemon.
5. **Dependency direction is one-way.** Public API and protocol types may flow upward to surfaces; policy and mutation logic stay in the engine or the owning subsystem. No cycles across modules or crates.
6. **Storage is an implementation detail.** Retrieval and indexing speak engine domain types. Native index calls, SQLite sidecars, row encoding, leases, and FP16 vector layout stay behind storage modules.
7. **Fail explicitly, publish atomically.** Readers never observe partial publication. Missing/stale/unsupported state is surfaced as a typed condition or documented recovery path.
8. **No speculative abstractions.** Merge artificially separated responsibilities and move logic to its real owner rather than adding getters, wrapper types, traits, helper modules, or crates to satisfy static analysis.

## 3. System decomposition

### 3.1 Workspace and execution topology

```
                   ┌──────────────────────────────┐
                   │          zg binary           │
                   └───────┬─────────────┬────────┘
                           │             │
                    direct mode      server/daemon mode
                           │             │
              ┌────────────▼───┐   ┌─────▼──────────────┐
              │     zg-cli     │   │     zg-daemon      │
              │ parse/render   │   │ HTTP / MCP / jobs  │
              └───────┬────────┘   │ watch / runtimes   │
                      │            └──┬──────┬──────┬───┘
                      │               │      │      │
                      │        ┌──────▼──┐ ┌─▼────┐ │
                      │        │ protocol│ │ MCP  │ │
                      │        │  wire   │ │transport
                      │        └──────┬──┘ └─┬────┘ │
                      └───────────────┼──────┼──────┘
                                      │      │
                                ┌─────▼──────▼─────┐
                                │     zg-engine    │
                                │  ZvecGrep API    │
                                │ indexing/search  │
                                │ models/context   │
                                │ auth/store state │
                                └──┬───┬───┬───┬───┘
                                   │   │   │   │
                       ┌───────────┘   │   │   └────────────┐
                 ┌─────▼─────┐   ┌─────▼──┐ ┌▼─────────┐ ┌──▼──────────┐
                 │zvec-rust  │   │ zg-host│ │zg-llama  │ │code-outline │
                 │zg-zvec-fp16│  │ native │ │ native   │ │(production) │
                 └───────────┘   └────────┘ └──────────┘ └─────────────┘
```

The resident topology is a local loopback daemon that owns workspace runtimes and job schedulers, or short-lived CLI/MCP processes that use the engine directly where no resident state is needed. Both paths execute the same engine operations.

### 3.2 Crate and module ownership (AS-IS ownership)

| Owner | Responsibility | Must not own |
|---|---|---|
| `zg` | Binary entry, mode selection, process wiring, signal/shutdown glue | retrieval/index logic, CLI rendering details |
| `zg-cli` | Argument parsing, direct/server dispatch, terminal/JSON rendering, installer/MCP setup commands, prompts | index storage, retrieval algorithms, model execution, daemon policy |
| `zg-daemon` | Loopback server, workspace runtime registry, watcher/job scheduler, client protocol connection, MCP stream hosting, authorization UI endpoints | duplicate retrieval/ranking/index logic, independent configuration semantics |
| `zg-daemon-protocol` | Daemon request/reply/event wire types, framing/version negotiation, serialization | server lifecycle, retrieval behavior |
| `zg-transport-mcp` | MCP tool schemas, stdio/HTTP session framing, mapping tool calls to engine/daemon operations, progress/elicitation bridges | CLI command execution, filesystem/index access, ranking |
| `zg-engine` | Typed public API, authorization/config domain, indexing orchestration, extraction, lexical/indexed retrieval, context assembly, RAG orchestration, model catalog/artifacts/runtime leases, index session/recovery, storage abstraction | CLI formatting, daemon HTTP transport, MCP schemas |
| `zg-observability` | Redaction, sanitization, tracing/log formatting primitives shared by surfaces | engine policy or lifecycle ownership |
| `zg-host-native` | Host process/file native integration primitives | retrieval semantics |
| `zvec-rust` | Native index binding and storage protocol mapping | workspace policy, engine types |
| `zg-zvec-fp16` | FP16 vector representation/conversion used by storage and model code | model lifecycle |
| `zg-llama-native` | Optional llama.cpp native loading/bridge | semantic ranking or model selection policy |
| `code-outline` (external production crate) | Language frontend returning declarations/outline facts | indexing, chunking, storage, retrieval |
| `zg-testkit` / `zg-engine-macros` | Test support and internal compile-time helpers | production policy |

`models` (model catalog, artifact cache/verification, runtime manager), `authorization`, `config`, `storage`, `extraction`, `pipelines/indexing`, and `pipelines/indexed_search` are private engine modules. `api` exposes typed request/result contracts; `ZvecGrep` is the orchestration entry point. A crate or surface that needs behavior currently inside another crate must move the concrete implementation to its proper owner, not export engine internals or add a pass-through module.

### 3.3 Dependency direction rules

Allowed target directions (a dependency means compile-time crate dependency, not a call across a process boundary):

- `zg` → `zg-cli`, `zg-daemon`, `zg-daemon-protocol`, `zg-engine`, `zg-observability`.
- `zg-cli` → `zg-engine` (public API), `zg-daemon-protocol`, `zg-observability`. It must not depend on daemon server internals.
- `zg-daemon` → `zg-engine`, `zg-daemon-protocol`, `zg-transport-mcp`, `zg-host-native`, `zg-observability`.
- `zg-transport-mcp` → `zg-engine`, `zg-daemon-protocol`, `zg-observability`; **not** `zg-cli` (TO-BE correction: shared MCP setup values move to their proper owner).
- `zg-daemon-protocol` → public `zg-engine` API types only; it does not reach private modules.
- `zg-engine` → `zvec-rust`, `zg-zvec-fp16`, `zg-host-native`, `zg-llama-native`, `zg-observability`, external production extraction/model libraries.
- Leaf infrastructure crates (`zg-observability`, `zg-host-native`, `zg-zvec-fp16`, `zg-llama-native`, `zvec-rust`) must not depend on `zg-engine`.
- Within `zg-engine`, the dependency direction is: `api` → orchestration/services → domain/pipelines/extraction/models → storage/native adapters → pure utilities. Lower layers never import `api` or surface crates. `api` is the only public module surface; internal modules stay `pub(crate)` unless a real cross-module ownership boundary requires otherwise.

Module cycles are defects unless they express a genuinely shared data type in the domain layer (for example, a domain enum used by two sibling modules), in which case the shared type belongs in the lower domain module, not in an orchestration module. Runtime callbacks are not a license to form a policy cycle; move the orchestration decision to one owner.

## 4. Execution paths and data flow

### 4.1 Direct lexical search

1. CLI/daemon validates options and resolves workspace/scan scope.
2. File selection and scan rules produce deterministic file traversal/filtering.
3. Lexical search executes directly over files using embedded search primitives.
4. Results are normalized into typed evidence/match records with path, line, range, preview, and truncation metadata; renderers format them.
5. No index lock, no model initialization, no embedding, and no daemon dependency is required.

Direct lexical search may use shared pure helpers for path normalization, file types, source ranges, and rendering. It must not call indexed retrieval or mutate index state.

### 4.2 Indexing path

Indexing is an engine-owned per-workspace state machine:

1. **Resolve and authorize.** Resolve workspace root, effective config, model/embedding mode, index generation, and scan rules.
2. **Acquire writer ownership.** Obtain the workspace writer lease/session. If another writer owns the workspace, wait/queue or report busy according to the operation contract; never run concurrent mutations.
3. **Plan/freshness.** Determine whether a no-op, incremental refresh, or rebuild is required from persisted manifest/generation, configured scan identity, and file-state evidence. Validate compatibility of index format/embedding configuration.
4. **Scan and extract.** Enumerate selected files deterministically, read supported files under size/encoding rules, extract chunks/metadata/code outline, and compute source hashes. Unsupported or failed files are recorded with reasons; unchanged files reuse prior rows.
5. **Embed lazily.** Only when semantic vectors are required, obtain a verified model artifact/runtime and embed bounded batches, reusing cached vectors. Model runtime acquisition and download follow model/artifact policy and cancellation.
6. **Stage and commit.** Write index additions/updates/deletions to staging/temporary state in bounded micro-batches with backpressure and checkpoint/recovery metadata. Do not expose staged rows to readers as a complete generation.
7. **Finalize and publish.** Apply deletions/renames, reconcile sidecar metadata, flush durable state, and atomically publish the new generation/checkpoint. Record outcomes and progress.
8. **Recover/cleanup.** On failure or cancellation, preserve the prior published generation, release resources, and leave recoverable staging/temporary state for retry/cleanup.

Index publication is the linearization point. Readers use a published generation/session snapshot and must tolerate concurrent refresh.

### 4.3 Indexed retrieval path

1. Engine validates request, resolves workspace(s), config, freshness policy, filters, and limits.
2. If refresh-on-query policy requires it, freshness check may trigger/await indexing within the same ownership rules; otherwise explicit stale state is returned or handled per contract.
3. Query planning selects routes: lexical/FTS, semantic/vector (if model/vector capability is selected), structural/symbol, and any metadata filters. Capability absence is explicit; the planner does not silently substitute a different semantic model.
4. Each route executes against the published index session using bounded retrieval depth and deterministic tie-breaking.
5. Fusion/ranking combines candidate evidence according to the ranking contract (reciprocal-rank style fusion and documented structural/path/lexical adjustments); it preserves stable identity fields and explanations/features where exposed.
6. Post-processing applies deduplication, grouping/filters, context windows, previews, and limit/pagination.
7. The typed result carries coordinates, scores/ranks, freshness/index identity, and gap/truncation information.

Structural symbol queries use the same index/session ownership; they are a retrieval surface over persisted structural metadata, not a second index.

### 4.4 Context assembly and RAG

Context assembly takes retrieval candidates (or executes retrieval internally through the same engine request) and selects/orders fragments under explicit budgets. It maintains citation/evidence identity, prefers complete addressable fragments, applies deduplication/overlap handling, and reports unselected/truncated candidates. RAG composes this context with optional model execution and authorization; it owns orchestration only, not a parallel index or ranking implementation.

### 4.5 Extraction and model execution

Extraction is dispatched by file format/category. Text/code/Markdown extractors produce bounded entities/chunks and typed metadata. Code-outline supplies declaration metadata for supported languages; plain text fallback preserves coverage for files that cannot be structurally parsed. Archive/image/binary categories follow explicit skip or bounded extraction rules; they are never parsed by loading unbounded data into memory.

Model execution is owned by the models subsystem:

- catalog entries describe model identity, runtime kind, reference, dimensions, and artifact/verification rules;
- artifact management downloads/caches/verifies model files using per-entry locks and atomic placement;
- runtime management lazily instantiates backends (Model2Vec, Transformers/ORT, llama.cpp) behind engine-owned runtime handles;
- embeddings are batched and cancelled cooperatively; vectors are stored in the index's compact FP16 representation;
- runtimes are reused per resident owner with bounded idle lifetime and clean teardown.

### 4.6 Daemon and MCP paths

`zg-daemon` receives protocol requests on loopback, authenticates/validates them, resolves the target workspace runtime, and executes engine operations through the runtime/scheduler. The runtime registry owns per-workspace dirty/index revisions, watcher state, and scheduler jobs; it also owns idle eviction/shutdown. Indexing jobs are deduplicated/serialized per workspace, while reads can proceed against safe snapshots.

`zg-transport-mcp` maps MCP tool schemas to engine/daemon calls. MCP sessions are stateless with respect to the index; persistent state lives in the daemon/engine. Progress, cancellations, elicitation/consent, and errors are bridged explicitly. A stdio MCP server must not require a daemon when its operations can execute directly through the engine under the same ownership rules.

## 5. State ownership and concurrency

| State | Owner | Lifetime | Serialization/isolation |
|---|---|---|---|
| Published index generation, manifest, vector/FTS data, sidecar | Workspace storage under `zg-engine` | Durable until rebuild/removal | One writer lease/session per workspace; readers open snapshots |
| Staging/temp index state and checkpoints | Indexing service | Until publish/cleanup | Writer-only; invisible to published readers |
| Workspace lock/lease files | Engine storage/session subsystem | Process/operation lifetime | OS/file lock + engine protocol; crash stale-lock recovery |
| Model runtime instances and embedding caches | Engine model runtime manager | Lazy to idle TTL or shutdown | Shared handle with safe concurrent embed calls; bounded capacity |
| Model artifacts and cache locks | Engine artifact manager | Durable cache | Per-entry/download lock; verify-before-use; atomic install |
| Effective configuration/authorization view | Engine config/auth modules | Per request/resolution | Immutable snapshots per operation; writes use storage locking |
| Daemon runtime registry (workspace, dirty revision, watcher) | `zg-daemon` runtime manager | Daemon lifetime with idle eviction | Per-workspace lookup/create is synchronized; no global lock across I/O |
| Jobs and progress | `zg-daemon` scheduler | Queued→terminal or cancel/shutdown | Bounded queue; cancellation tokens; dedupe per workspace policy |
| MCP sessions/tool calls | `zg-transport-mcp` / daemon session | Connection/session lifetime | Per-call isolation; engine/daemon owns mutable workspace state |
| Logs and telemetry | `zg-observability` consumers | Per process/file rotation | Append-safe, redacted at emission |

Concurrency rules:

- Do not hold synchronous locks across `.await`, filesystem I/O, network/model calls, or user interaction. Use narrow critical sections and release before awaiting.
- CPU/blocking work (hashing, parsing, indexing, embedding prep, native calls) runs on appropriate blocking/worker contexts without starving async transport tasks.
- Shared mutable state uses engine-owned concurrency primitives with documented invariants; avoid duplicated locks/caches between CLI, MCP, daemon, and engine.
- Watcher events are hints; convergence is established by comparing workspace state/generation, not by trusting event order or completeness.
- Cancellation is cooperative and checked at stage boundaries and inside long loops; dropping a future must not leave locks held or partial state visible.

## 6. Persistence, publication, and recovery

- **Index format/version.** Persisted index layout, metadata schema, sidecar schema, and embedding config are versioned. A reader validates compatibility before use. Incompatible or corrupt layouts fail with an actionable error or require explicit rebuild; no silent fallback that changes semantics.
- **Atomic publication.** All writes for a generation complete and flush before the manifest/pointer switches. Sidecar state is auxiliary and reconciled to the published generation; a missing/stale sidecar triggers safe rebuild/reconciliation rather than incorrect results.
- **Crash recovery.** On startup/open, the engine distinguishes published state from abandoned staging/temp state, validates locks/leases, and cleans or quarantines only unreferenced partial artifacts. Previous published state remains usable.
- **Freshness.** Persisted file identity/state (path, content hash/size/mtime as implemented) detects changes. Deletions and renames remove stale rows during refresh; watchers and explicit indexing both converge through the same planner.
- **Configuration and authorization.** Config precedence is deterministic. Authorization records are keyed by destination/workspace scope and checked before remote calls; revocation/expiry affects new requests without rewriting unrelated state.
- **Daemon state.** Durable user/workspace files are written atomically with restrictive permissions where secrets are involved. In-memory jobs, runtimes, and watcher state are rebuilt on restart.
- **Native storage.** `zvec-rust` owns the native index protocol and resource lifecycle. Engine code must not assume native handles are `Send`/`Sync` unless the wrapper guarantees it; all native opens/writes/closes follow the storage wrapper's thread-safety and shutdown rules.

## 7. Error handling, cancellation, and lifecycle

Engine operations return typed `EngineError` categories (directly or through stable classification) rather than stringly failures or generic command wrappers. Boundaries map errors to their own protocol/tool/exit contracts without losing the actionable category.

- Invalid arguments, unsupported format/index version, authorization/consent required/denied, model/runtime unavailable, busy/locked workspace, stale/missing state, cancellation, resource limit, and I/O/native failure are distinguishable.
- Partial success (for example, some files failed indexing, some evidence gaps) is represented in the result with per-item reasons, not converted into silent success or total failure.
- Cancellation propagates from transport through engine/scheduler to native/model loops where supported; cleanup runs on cancellation and shutdown.
- Resources (file descriptors, native handles, model runtimes, temp files, locks, child processes) have an explicit owner and release path on success, error, cancel, and panic-safe drop where feasible.
- Shutdown stops accepting work, cancels/joins owned jobs within bounded time, flushes durable state, releases writer leases/runtimes, and reports forced termination only as a last resort.

## 8. Security and native boundaries

- Treat all filesystem, daemon, MCP, HTTP, model, and native inputs as untrusted until validated at their boundary (path roots, symlinks, sizes, encodings, schema versions, ranges, auth tokens).
- Remote-capable model/embedding operations require explicit authorization policy and never leak credentials into logs, errors, persisted query records, or command lines where avoidable.
- Daemon HTTP/MCP endpoints use loopback binding, token/origin protections, and request limits appropriate to the local trust model; MCP stdio inherits caller process privileges but still applies engine workspace/auth policy.
- Native FFI is isolated behind safe wrappers. Unsafe blocks document their safety contract, validate lengths/pointers/UTF-8 boundaries, and do not cross unwind boundaries. Native SDK patches are tracked with pin/revision/provenance in `native/`; qualification is separate from ordinary Rust tests.
- Logging/observability redacts secrets centrally; diagnostics expose enough context to debug without dumping sensitive content by default.

## 9. Performance and resource invariants

Architecture-level invariants (details in [`ENGINEERING.md`](ENGINEERING.md)):

- Direct lexical path avoids index/model/daemon startup.
- One mutable index writer per workspace; reads are snapshot-isolated.
- Model/runtime artifacts are verified once, cached, and reused; runtimes are lazy and bounded.
- Indexing/retrieval stream or batch with explicit budgets; no unbounded file/content/candidate collection in normal execution.
- Native/FFI boundary calls batch where supported and avoid per-item lock/FFI overhead in hot paths.
- Performance-sensitive changes require evidence at the affected boundary (startup/cold search, refresh throughput, memory/retained state, native call counts), not only unit-test PASS.

## 10. Current deviations (TO-BE reconciliation)

The architecture above is normative. The current checkpoint still contains known coupling/debt to resolve without changing public contracts; each item has concrete scope, rationale, and verification in [`docs/specifications/alignment-plan.md`](docs/specifications/alignment-plan.md). Examples include:

- `zg-transport-mcp → zg-cli` dependency for shared setup/toolset values;
- engine module dependency cycles and misplaced ownership in API/query/indexing/model/authorization paths;
- duplicated writer/session ownership between indexing and indexed search;
- extraction dispatcher coupling and misplaced text/config/workspace helpers;
- CLI/installer/daemon module cycles and overly broad `Workspace`/field exposure;
- documentation/authority conflicts resolved by this specification set.

No deviation permits a second retrieval implementation, persisted-format changes, ranking changes, or relaxed recovery/security semantics.
