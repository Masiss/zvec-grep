# Rust architecture

## Public application boundary

[`ZvecGrep`](crates/zg-engine/src/lib.rs) is the reusable engine entry point.
Its main asynchronous methods accept concrete options and return typed results:

```rust,ignore
ZvecGrep::context(ContextOptions) -> EngineResult<ContextResult>
ZvecGrep::files(FilesOptions) -> EngineResult<FilesResult>
ZvecGrep::paths(PathsOptions) -> EngineResult<PathsResult>
ZvecGrep::lookup_path(PathsOptions) -> EngineResult<PathLookupResult>
ZvecGrep::index(IndexOptions) -> EngineResult<IndexResult>
ZvecGrep::info(InfoOptions) -> EngineResult<InfoResult>
ZvecGrep::index_setup(IndexSetupOptions) -> EngineResult<IndexSetup>
ZvecGrep::drop_index(InfoOptions) -> EngineResult<bool>
```

`EngineResult<T>` is `Result<T, EngineError>`. Types live under the matching
method groups in [`zg_engine::api`](crates/zg-engine/src/api/mod.rs).
`ZvecGrep::new()` creates an instance; `close()` retires its resources.
Resident callers can enable the read-session cache, inspect runtime counts,
watch workspaces, and call `context_after_refresh` after coordinating a refresh.

Workspace roots are request state, so one long-lived instance can serve many
roots. Optional roots resolve from the current working directory according to
the operation. Multiple instances remain useful for tests and isolated callers;
there is no global engine singleton.

Public methods call private services directly. Transport command envelopes and
MCP tool routing live outside the engine; an in-process call returns the typed
result it requested. Authorization preflight and configuration are explicit
public modules, with their boundaries described in
[the contributor guide](CONTRIBUTING.md#engine-changes).

## Where to start

| Question | Start here | Then follow |
| --- | --- | --- |
| Which process handles a request? | [`zg/src/exec/`](crates/zg/src/exec/) | CLI arguments/rendering in `zg-cli`; resident execution in [`zg-daemon`](crates/zg-daemon/src/); MCP input and result presentation in [`zg-transport-mcp`](crates/zg-transport-mcp/src/). |
| Which search path is taken? | [`EngineService::context_with_refresh`](crates/zg-engine/src/service.rs#L63) | `pipelines/direct_search/` and `lexical/` for embedded grep; `pipelines/indexed_search/` and `storage/read_session/` for indexed retrieval. |
| Who decides when to refresh or publish? | [`workspace_runtime/`](crates/zg-daemon/src/workspace_runtime/) for daemon jobs and watcher evidence; [`indexing/service.rs`](crates/zg-engine/src/pipelines/indexing/service.rs) for an engine pass | [`indexing/pipeline.rs`](crates/zg-engine/src/pipelines/indexing/pipeline.rs) coordinates the pass; [`workspace/lock.rs`](crates/zg-engine/src/workspace/lock.rs) owns admission and [`workspace/index.rs`](crates/zg-engine/src/workspace/index.rs) owns staged publication/recovery. |
| Where do storage calls cross FFI? | [`storage/zvec.rs`](crates/zg-engine/src/storage/zvec.rs) and the engine store | [`zvec-rust`](crates/zvec-rust/) / [`zg-zvec-fp16`](crates/zg-zvec-fp16/) → `zvec-rust-sys` → zvec C API (`src/binding/c/`) → C++ DB (`src/db/`). The C/C++ paths are relative to the SDK source reconstructed from the [native pin](native/zvec-pin.txt) and [patches](native/patches/), both outside the Cargo workspace source tree. Verify the loaded SDK separately from the Git checkout. |

Module names are orientation, not guarantees. For example, `domain/` mostly
holds internal types, but `domain/workspace.rs` currently also reads an
environment override when creating maintenance configuration. Keep these
boundaries and move policy only when it improves ownership in a focused change.
For the reset scope, phase status and open follow-ups, see [PLAN.md](PLAN.md).

## Retrieval and indexing

There are two independent choices: `--mode direct|server` selects the execution
location for commands that can use the daemon; `ContextOptions::rg` selects the
embedded lexical path rather than indexed retrieval. The internal folder
`direct_search/` describes the retrieval path, not the CLI mode.

```text
CLI / MCP -> ZvecGrep::context -> indexed retrieval (FTS / vector / hybrid)
                             -> embedded grep when rg is enabled
```

The private lexical service owns admission, grep matcher/searcher construction,
ignore-aware traversal, filtering, and deterministic ordering. Blocking search
runs outside Tokio's async workers; no external ripgrep executable is required.
`files` enumerates current files, while `paths` and `lookup_path` handle current
file-name lookup and its literal-source fallback without creating an index.

Indexing coordinates the native scanner, source extraction, model runtimes,
and zvec storage. Scan rules belong to the persisted workspace; query filters
narrow retrieval without rewriting those rules. Text and code share one
embedding model per workspace; images are currently skipped.

The workspace layer owns manifests, portable paths, credentials, locks,
and recoverable index publication under `.zvec-grep/`. See the
[engine guide](crates/zg-engine/README.md) and
[workspace internals](crates/zg-engine/src/workspace/README.md) for storage,
relocation, and authorization behavior.

Index storage keeps a per-collection mutation-debt mask. Native fragment
maintenance runs after the store state lock is released; directory, entity, and
file maintenance still runs under that lock because the native library does not
permit readers or writers during `optimize()`. A durable `optimize.pending`
marker and a writer-generation check make finalization retry-safe. Modified-file
embedding reuse is an optional additive `reconciliation/` sidecar bound to the
stored FP16 vector; it never changes canonical rows or query semantics. See
[`M3B-HANDLE-MAINTENANCE-FEASIBILITY.md`](docs/release/M3B-HANDLE-MAINTENANCE-FEASIBILITY.md)
for the native concurrency limit.

## Resource ownership

The engine owns a private model runtime manager. Matching model configuration
and concurrency settings reuse cached runtimes and their loaded resources.
Leases keep active runtimes alive; closing the engine rejects new operations
and retires idle resources while active leases finish.

Embedding lifecycle events become `IndexProgress::embedding`. In-process
callers attach an `IndexProgressReporter` to `IndexOptions`; daemon streams carry
serializable progress events without the runtime-only callback.

The resident daemon owns workspace coordination, background jobs, watchers,
and one process-level `Arc<ZvecGrep>`. It enables cached index read sessions and
reuses engine resources across requests and roots. Direct CLI execution retains
resources for the command's lifetime. Mode differences are recorded in
[`compat/mode-differences.toml`](compat/mode-differences.toml).

## Repository layout

The production Cargo workspace is at the repository root (`Cargo.toml`,
`crates/`, `native/` tooling and `scripts/`). `native/` holds the pinned
upstream commit, ordered patch stack, SDK build/verification scripts and
portability notes; SDK binaries and build caches stay outside version control.
`compat/` contains machine-readable compatibility fixtures; `benchmarks/` and
`research/` preserve evaluation inputs and results. Canonical project docs live
at the root (`README.md`, `ARCHITECTURE.md`, `CONTRIBUTING.md`, `AGENTS.md`,
`PLAN.md`); historical reports and the retired TypeScript implementation live
under `docs/archive/`, and discovery/decision evidence lives under
`docs/refactor/`. The TypeScript tree is preserved only as history and is not an
active build or package dependency.

## Crate boundaries

- `zg-engine`: typed engine API and private retrieval, indexing, extraction,
  model, storage, and workspace services.
- `zg-cli` and `zg`: argument parsing, terminal rendering, and binary lifecycle.
- `zg-host-native`: native scanner and watcher implementations used by the engine.
- `zg-llama-native`: native llama/ggml backend loading boundary.
- `zg-daemon`: resident process, HTTP endpoints, jobs, and stdio bootstrap.
- `zg-daemon-protocol`: transport-only command, reply, and progress DTOs.
- `zg-transport-mcp`: tool schemas, input validation, result presentation,
  consent, and index setup.
- `zg-testkit`: fixtures and shared test helpers.
- `zg-zvec-fp16`: safe wrappers for patched zvec maintenance and FP16 vectors.
- `zvec-rust`: vendored safe binding to the zvec C ABI, outside the root
  Cargo workspace members.
- `zg-observability`: opt-in bounded local event recording and redaction.

## Dependency rules

- Application code uses the engine's public types and methods.
- Transport DTOs stay outside the engine API. The daemon protocol wraps some
  public engine types directly, so changes to those types can affect the wire
  format. MCP also reuses CLI parsing and rendering; verify affected wire or
  presentation contracts when changing either dependency.
- Native dependency types stay in their owning crate; private engine services
  coordinate them without an adapter registry or generic command bus.
- Shared abstractions require multiple real implementations.
- Concurrency limits stay next to the resources they constrain.
- Cancellation, deterministic output, partial-artifact cleanup, and native
  revision tracking are part of integration review.

See [contributing](CONTRIBUTING.md) for checks and compatibility expectations.
