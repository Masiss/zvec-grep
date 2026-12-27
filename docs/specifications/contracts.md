# Cross-Subsystem Contracts

Status: normative supporting specification under [`ARCHITECTURE.md`](../../ARCHITECTURE.md) and [`ENGINEERING.md`](../../ENGINEERING.md), synchronized with the 2026-12-19 owner review.

## 1. Engine API versus application orchestration

- `ZvecGrep` is the public in-process application boundary for indexing, retrieval, context and verified evidence, status, config/authorization use, and lifecycle operations. It does not expose answer generation or agent orchestration. Public methods accept typed boundary request/options types and return typed results or `EngineError`.
- **API contracts** are the externally consumed request/result/evidence/error types at process, crate, protocol, or transport boundaries. **Orchestration** is the policy/control flow inside `ZvecGrep` and private services (planning, admission, recovery, ranking, context selection, model lifecycle).
- Public modules export only contracts needed by consumers (`zg-cli`, `zg-daemon`, `zg-daemon-protocol`, `zg-transport-mcp`, embedders). Orchestration services remain private. API modules do not become a dependency hub for lower domain/storage code, and in-process services should use the owning domain/service contract directly rather than mirror DTO/conversion layers.
- Protocol/MCP wire types exist where serialization/version compatibility crosses a process or schema boundary. Do not create duplicate DTOs, conversion layers, generic command buses, or shared utility crates to satisfy a dependency graph.
- Authorization preflight and workspace grant management remain an explicit engine helper surface before `ZvecGrep` construction so CLI/daemon/MCP can inspect/grant/revoke consent without opening storage/models/network. Other operations use typed `ZvecGrep` methods.

## 2. Error and result contract

- Callers distinguish at least: invalid input/argument; unsupported format/version/config; workspace/state missing, stale, or incompatible; authorization/consent required or denied; model/artifact/runtime unavailable; busy/locked/conflict; resource/capability limit; cancellation; I/O/native/recovery failure.
- Boundaries preserve actionable classification/cause in exit codes, protocol errors, or tool errors. Do not collapse distinct failures into generic messages.
- Partial operations report per-item failures/skips/gaps/truncation in results. Total failure does not claim publication or success. Recovery failures (ambiguous manifest/publication/corrupt record) fail closed rather than guessing state.
- `ContextWorkspaceIndex.observation` is optional in serialized results for wire compatibility and, when present, captures generation and read view. `EvidenceGapCode` includes additive request/source acquisition budget codes; Rust clients with exhaustive matches must handle them.
- Logs/errors redact credentials and secrets.

## 3. Cancellation, ownership, and resource lifetime

- Cancellation tokens flow from transport/daemon waits through admission, scan, extraction, embedding/model batches, native/storage finalization, and compaction/publication into cooperative checks. Native calls already executing may complete their current non-interruptible step.
- Harvest resources only when their owner releases them. Workspace writer admission coordinates mutation; it does not own every lock. Preserve distinct owners for workspace identity/layout, writer intent/workspace/read-cache locks, store-state lock, native handles, resident reader-cache leases, model runtime/artifact leases, configuration/auth state, and daemon jobs.
- A writer pass registers a `WriterSession` (storage handle(s), model leases, workspace snapshot, home lock). Indexed `Off`/`Background` context queries may borrow it through `WriterLease`; `Wait` does not. Retirement waits for active borrowers to drain before closing storage/publishing. Dropping a registration unpublishes it without bypassing admission. Do not merge or remove these resources without proving identical scope, visibility, and cleanup.
- Normal reader admission holds the workspace shared lock and leases a read session for query lifetime; resident cached handles are valid only for matching storage home/generation and close before cache-residency lock release. Incremental/maintenance mutation drains normal cached readers. Writer-borrowed queries have a safe handle lifetime, but a multi-stage query is not guaranteed to observe one immutable logical state while the writer continues committing.
- `ContextWorkspaceIndex.observation` captures the manifest generation used to select the session and labels the read view as `published`, `updating`, or `refreshed`. The generation does not distinguish individual in-place incremental states; source hash and byte range remain the content identity for evidence.
- Shutdown stops intake → cancels/drains owned work/borrowers → flushes durable state/closes handles → exits within bounds; forced termination is reported and leaves durable recovery to the documented path.

## 4. Persistence and visibility contracts by path

- Workspace state is in `.zvec-grep/` under the source root (`manifest.json`, `index/`, `temp/`, `locks/`, optional credentials/authorization files; optional sidecar/`optimize.pending` under index storage). User config/daemon/authorization/model cache/logs are separate user-level locations.
- Moving/copying a workspace requires moving/copying the source tree together with `.zvec-grep`; moving/rearranging only `.zvec-grep` is unsupported. Manifest source root/version/generation are validated before recovery or mutation.
- **Format compatibility:** manifest/index/GC/sidecar/storage formats are checked before use. Unsupported versions fail with rebuild/upgrade errors or documented compatibility handling; no silent interpretation or in-place migration of incompatible index data. Explicit rebuild does not rewrite old data as current format.
- **Full build/rebuild publication:** stage in `.zvec-grep/temp/` with durable build record + staged index/manifest, flush/sync, then under exclusive workspace/read-cache barrier move active→backup, staged→active, and atomically replace `manifest.json`. Only that manifest replacement commits the generation. P2 rebuild staging may release the workspace/read-cache reservation after preparing its durable build record/staged directory while holding exclusive writer intent, so admitted readers use the previously published verified generation; all doubt fails closed. Failed/cancelled build before publication discards staged state when ownership is proven and preserves the prior published index. Crash recovery is defined in `subsystems/indexing-storage.md`.
- **Incremental refresh:** holds exclusive writer intent and mutation admission and mutates the active index in place through bounded native writes; normal read-cache sessions drain before mutation. Eligible `Off`/`Background` indexed context queries may borrow the writer session, while `Wait` does not. Storage closes before manifest update. This is not a staged/copy-on-write generation publication. Failure/cancellation before manifest update may leave partial native/WAL state; there is no rollback guarantee to prior bytes. Next open/query/status/refresh runs implemented native WAL recovery before reuse. If recovery cannot establish usable state, return a typed error or recovery/freshness status; never return a healthy-looking success. After safe recovery, a later successful refresh converges workspace state.
- **Maintenance:** opens active storage read/write without scan/model work, settles deferred maintenance; fragment optimize outside store state lock, scalar/directory/entity/file finalization under implemented lock scopes; durable `optimize.pending`/generation guards prevent stale finalization and removal requires successful generation-unchanged finalization.
- **Reader visibility:** normal readers observe an admitted published generation while holding workspace shared admission; eligible indexed queries can borrow an active incremental writer and report an `updating` view. The borrow is not an MVCC snapshot guarantee. Rebuild publication reacquires the barrier before swap so admitted readers do not see a partial directory swap.
- **Crash/lock recovery:** workspace locks are OS advisory file locks on persistent paths; process death releases them. Never delete/recreate lock files based on age. Native WAL recovery and build-record/manifest recovery are the implemented mechanisms; ambiguous backup/manifest/record state fails closed. Optional sidecar/cache corruption is non-fatal and never prerequisites for canonical query/index state.

## 5. Crate/architectural dependency contracts

- Crate compile edges and architectural direction are defined in `ARCHITECTURE.md` section 3.3. MCP must not depend on CLI implementation; shared query/path/format semantics move to their engine/domain owner rather than a common crate. Leaf native/observability/model-helper crates do not depend on engine/surfaces.
- Internal module data-sharing edges/cycles are not automatically architectural defects. Reverse policy/orchestration/ownership dependencies are. Move shared data to the layer that owns it; never export internals solely to break an import cycle.

## 6. Daemon protocol and transport contracts

- `zg-daemon-protocol` owns wire framing/request/reply/event envelopes/version-feature negotiation; it uses public engine boundary types only. Unsupported versions reject explicitly; no silent fallback.
- MCP tool schemas/output/error/progress/cancellation/consent behavior is owned by `zg-transport-mcp`. Protocol and MCP carry typed intent/results; they do not duplicate retrieval/config/index semantics.
- Daemon loopback endpoints enforce binding/origin/authentication/input-size/timeout checks before engine work. Daemon runtime/job state is process-resident; scheduler dedupe/lane limits are not a substitute for engine workspace writer admission across processes.
- Direct CLI/MCP paths use engine operations without requiring daemon startup; resident mode uses the same semantics through daemon.

## 7. Workspace, configuration, and authorization

- Discovery selects explicit root or nearest ancestor workspace; configuration precedence is deterministic and shared across surfaces. Effective scan/model/auth settings resolve once per operation.
- Authorization for remote-capable model/embedding operations is explicit, scoped, revocable for subsequent requests, and checked before network/model use. Provider credentials come from documented config/env/credential mechanisms and are never stored in URL/index/query records; fingerprints/separation prevent sharing runtimes across mismatched credentials.
- Grant/revoke persistence uses its own lock/store, separate from workspace writer admission.

## 8. Index schema, embeddings, and ranking

- Persisted index/manifest/sidecar/graph schemas, index version, GC layout, `storageGeneration`, maintenance config, and embedding identity are versioned contracts. Incompatible/unknown newer GC versions fail with actionable upgrade errors; rebuild-required missing versions fail closed except explicit rebuild path.
- FP16 storage uses the project's compact representation; conversion/scratch reuse must preserve verified FP16 semantics/identity. Vectors/query inputs remain `f32` until narrowed at the boundary.
- Model runtime sharing keys include model reference/config, credential fingerprint, endpoint, cache dir, device, and concurrency limit; cache eviction never drops a leased runtime. Artifact verification/cache is separate from workspace admission.
- Ranking/fusion/embedding defaults are engine-owned and identical across surfaces; trace fields are optional. Changes require explicit approval and regression evidence.

## 9. Knowledge provenance and compatibility

- Canonical specs govern current product architecture. **Project knowledge** (our design/research/benchmark/decision evidence under `docs/rag`, `docs/refactor`, `docs/release`, `docs/archive/v1`, `docs/archive/workspace-history`, `research/`, dated reports, project benchmark subtrees) remains valid evidence/rationale by content and established decisions; it is not declared obsolete merely by age. Canonical specs should cite it for implementation rationale/constraints.
- **Upstream documentation** inherited from original repositories/dependencies (`docs/archive/typescript-legacy`, upstream benchmark suites/docs, vendored dependency READMEs, upstream portions of the root README/upstream references) is separated by location/authority. It is not current product authority, but dependency/API facts remain relevant where actually integrated and unchanged.
- Mixed documents preserve provenance and mark applicable/current parts versus inherited/upstream context. Current source/specs decide conflicts; legacy/upstream compatibility fixtures/commands under `compat/` remain machine-readable evidence only where consumed by tests.

## 10. Observability contract

- Shared observability owns redaction/sanitization/logging primitives; surfaces/engine/daemon do not fork masking logic.
- Daemon health/status/job progress/index freshness are inspectable through public protocol/commands without reading internal storage files. Logs avoid secrets and full source dumps by default; bootstrap failures report actionable location/cause.
