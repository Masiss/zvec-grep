# ZVEC-GREP Architecture Specification

Status: **canonical architecture specification**; source map reviewed on 2026-12-27.
Authority: this document defines ownership, architecture and binding invariants for the Rust-native product. [`PRODUCT.md`](PRODUCT.md) defines product commitments; [`DESIGN.md`](DESIGN.md) describes user-visible behavior; [`ENGINEERING.md`](ENGINEERING.md) defines change/verification obligations; [`PERFORMANCE.md`](PERFORMANCE.md) bounds performance evidence. Detailed subsystem contracts are in [`docs/specifications/`](docs/specifications/README.md); provenance is in [`docs/README.md`](docs/README.md).

## 1. Scope and interpretation

ZVEC-GREP is an engine-centered **modular monolith**. One engine library owns retrieval semantics, indexing orchestration, ownership coordination, persistence policy, models, authorization, and recovery. CLI, daemon, MCP, and host integration adapt inputs/outputs; they do not implement competing retrieval or storage engines.

This document distinguishes:

- **AS-IS**: current source/tests at the 2026-12-19 implementation alignment checkpoint.
- **Target invariants**: rules the architecture and future changes must preserve.
- **Alignment ledger**: implementation slices and retained structural findings are tracked in [`docs/specifications/alignment-plan.md`](docs/specifications/alignment-plan.md). Retained findings are not permission to change contracts or to reshape code for a static-analysis score.
- **Project knowledge**: our accumulated design rationale, research, benchmarks, decisions, and technical evidence (see [`docs/README.md`](docs/README.md)). Canonical specifications inherit and cite it; it is not discarded merely because it predates the 2026-12 specification reset.
- **Upstream documentation**: material inherited from upstream ZVEC-GREP or dependencies. It describes upstream context/dependencies, not authority over this product, except dependency behavior that our code actually integrates and has not changed.

## 2. Architecture stance

1. **Engine-centered ownership.** `ZvecGrep` is the typed application boundary. Indexing, retrieval, context results, verified evidence, configuration, authorization, embedding-model management, ownership/admission, and lifecycle services live behind it. Task orchestration, semantic judgment and answer generation stay with callers. The RAG target extends engine-owned retrieval orchestration within a bounded request.
2. **Two distinct retrieval paths.** Direct lexical search and indexed retrieval remain separate mechanisms with distinct cost/availability properties. They may share pure primitives (file matching, path/range normalization, evidence formatting), not execution pipelines.
3. **Real boundaries only.** Keep boundaries that carry actual value: native FFI, on-disk formats, daemon wire protocol, MCP schemas, CLI rendering, host integration. Do not add generic in-process adapter layers, duplicate DTOs, conversion layers, wrappers/getters, or common/shared modules merely to satisfy dependency or static-analysis graphs.
4. **State follows its owner.** Workspace identity/layout, writer admission, native handles, reader leases, model runtime leases, artifact caches, configuration/authorization state, and daemon jobs are distinct resources with explicit owners and lifetimes. One unified writer *owner* coordinates workspace mutation; it does not collapse all locks, leases, or sessions into one object.
5. **Dependency direction is about architecture, not just imports.** Distinguish crate dependencies, architectural dependencies, and internal module coupling (section 3.3). Prevent reverse architectural dependencies, orchestration/policy/ownership cycles, and leaked internals. Do not treat every internal data-type cycle or static-analysis metric as an architectural defect.
6. **Storage is an implementation detail.** Retrieval/indexing speak engine domain/service contracts. Native calls, sidecar rows, row encoding, locks, and FP16 vector layout stay behind storage/model adapters.
7. **Silence is not a guarantee.** Define persistence/publication/recovery guarantees per execution path. Full rebuild publication and in-place incremental mutation have different mechanics and failure behavior.
8. **No speculative abstraction or optimization.** Prefer moving logic to its real owner, deleting redundant state/work, and reusing proven paths over adding layers. Preserve implementation design constraints and removed unnecessary work recorded in section 9 and [`alignment-plan.md`](docs/specifications/alignment-plan.md).

## 3. System decomposition

### 3.1 Runtime topology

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

Resident mode uses one local loopback daemon to share workspace runtimes, watchers, jobs, and model/index residency. Direct CLI/MCP runs use the engine directly where resident state is not needed. Both execute the same engine operations and workspace admission rules.

### Read and write control flows

The diagrams show ownership and direction, not every internal helper. The engine remains the owner of query/index semantics; adapters translate and present requests.

```mermaid
flowchart LR
    User[User / agent host] --> CLI[zg + zg-cli]
    User --> MCP[MCP client]
    MCP --> Transport[zg-transport-mcp]
    CLI -->|direct request| API[zg-engine typed API]
    CLI -->|resident request| Daemon[zg-daemon + protocol]
    Transport -->|direct request| API
    Transport -->|resident request| Daemon
    Daemon --> API
    App[Rust embedding app] --> API
    API --> Direct[path_search: direct lexical]
    API --> Indexed[indexed_search]
    Indexed --> Admit[workspace admission + freshness]
    Admit --> Store[storage sessions]
    Store --> Native[native vector / FTS / RocksDB]
    Indexed --> Model[model runtime, when selected]
    Indexed --> Context[context ordering]
    Context --> Caller[caller / external agent]
    App -->|separate Rust evidence request| Evidence[verified evidence assembly]
    Evidence --> Caller
```

```mermaid
flowchart LR
    Request[CLI / daemon / MCP / Rust API] --> IndexSvc[indexing service]
    IndexSvc --> Select[file selection + scan/diff]
    Select --> Extract[extraction + structural metadata]
    Extract --> Embed[embedding, only when required]
    Embed --> Queue[bounded commit preparation / queue]
    Queue --> Sink[commit sink]
    Sink --> Store[Store + native collection]
    Store --> Finalize[commit / finalize / seal / optimize]
    Finalize --> Publish[manifest, health/trust and publication state]
    Publish --> Read[queries and restart recovery]
```

Full rebuild publication, incremental mutation, freshness settlement and recovery are intentionally distinct paths; see section 5 and [`indexing-storage.md`](docs/specifications/subsystems/indexing-storage.md).

### 3.2 Crate and module ownership

| Owner | Responsibility | Must not own |
|---|---|---|
| `zg` | Binary entry, mode selection, process wiring, signal/shutdown glue | retrieval/index logic or rendering details |
| `zg-cli` | Argument parsing, direct/server dispatch, terminal formatting/diagnostics/help, installer/MCP setup commands, prompts; consumes engine canonical result presentation | index storage, retrieval algorithms, canonical search-result format, model execution, daemon policy |
| `zg-daemon` | Loopback server, workspace runtime registry, watcher/job scheduler, MCP stream hosting, authorization UI endpoints, daemon lifecycle | duplicate retrieval/index/config semantics |
| `zg-daemon-protocol` | Daemon request/reply/event wire types, framing/version negotiation | server lifecycle or retrieval behavior |
| `zg-transport-mcp` | MCP tool schemas, stdio/HTTP session plumbing, translation to engine/daemon operations, progress/consent bridges | CLI command execution or direct filesystem/index access |
| `zg-engine` | `ZvecGrep` API, domain/config/auth, indexing coordination, extraction, retrieval/context results, verified evidence, embedding models, storage/session recovery, shared path/rg-option policy and canonical plain-text context/search result presentation | CLI argument parsing/help/terminal diagnostics, HTTP transport, MCP schemas, answer generation and agent orchestration |
| `zg-observability` | Shared redaction/sanitization and logging primitives | engine policy/lifecycle ownership |
| `zg-host-native` | Host filesystem/process native primitives | retrieval semantics |
| `zvec-rust` (vendored, outside workspace members) | Native zvec binding/storage protocol mapping | workspace policy or engine types |
| `zg-zvec-fp16` | FP16 vector representation/conversion | model lifecycle |
| `zg-llama-native` | Optional llama.cpp native bridge | model selection or ranking |
| `code-outline` (external production crate) | Language frontend returning declarations/outline facts | indexing, chunking, storage, retrieval |
| `zg-testkit` / `zg-engine-macros` | Test support and internal compile-time helpers | production policy |

`models`, `authorization`, `config`, `storage`, `extraction`, `pipelines/indexing`, and `pipelines/indexed_search` are private engine modules. `api` exposes typed boundary data; orchestration remains in `ZvecGrep` services.

### 3.3 Dependency kinds and direction rules

**Crate compile-time dependency** (Cargo manifests/public exports):

- Allowed directions follow the topology: `zg` → `zg-cli`/`zg-daemon`/`zg-daemon-protocol`/`zg-engine`/`zg-observability`; `zg-cli` → `zg-engine` public API + protocol/observability; `zg-daemon` → engine/protocol/MCP/host-native/observability; `zg-transport-mcp` → engine/protocol/observability (never `zg-cli`); `zg-daemon-protocol` → public engine boundary types only.
- `zg-engine` → storage/model/native/observability dependencies; leaf crates (`zg-observability`, `zg-host-native`, `zg-zvec-fp16`, `zg-llama-native`, `zvec-rust`) never depend on engine or surfaces.
- Eliminating crate edges must not create duplicate DTOs, mirror layers, or a generic "common" crate. If MCP and CLI both need a query/path/config rule, it belongs to the engine/domain owner that defines the semantics; rendering stays with the surface.

**Architectural dependency** (who calls whom, who may read/mutate state, which policy/I/O/side effects flow):

- Direction is from boundary consumers toward engine services, and from orchestration/policy toward domain primitives, storage, models, and native adapters. Lower layers must not depend upward on API orchestration, CLI/MCP schemas, daemon jobs, or policy owned above them.
- No reverse dependency of storage/models/extraction on indexing orchestration or transports; no transport implementing policy/locks/retrieval; no policy cycle between config/authorization/models/indexing/query. One owner owns each policy decision and state transition.
- Cross-subsystem calls should pass the owning domain/service contract directly. Do not introduce parallel internal request/response DTO/conversion layers between in-process engine modules when they can share the owning typed contract. Wire/schema DTOs exist only where serialization/versioning across a process/protocol boundary requires them.

**Internal module/subsystem coupling** (imports/function calls inside `zg-engine`):

- Not every module cycle is forbidden. Two modules may reference a shared domain/evidence/options type, or mutually recursive pure data/parser helpers may be organized around one owner. Shared data should live in the owning domain module rather than being duplicated.
- A cycle is an architectural defect when it inverts policy/ownership/orchestration, hides mutation/locks/admission, makes cleanup/lifecycle ambiguous, forces exports solely to break imports, or couples an orchestration service to a lower layer's callback. Resolve those by relocating the policy/state or moving shared data to the owner.
- API modules are boundary contracts, not an orchestration hub; orchestration services should not become a dependency of domain/storage logic, and API types must not be imported merely to reuse an unrelated domain type.

These rules prioritize ownership and one-way policy flow over graph purity. Genuine shared data coupling and transport/API boundaries are documented rather than "fixed" with duplicate wrappers.

## 4. Execution paths and data flow

### 4.1 Direct lexical search

Options → workspace/file scope resolution → direct source search using embedded lexical primitives → normalized match/evidence records (path, range/line, preview, truncation) → renderer. No index writer/admission lock, no model init, no daemon requirement, no embedding.

Shared pure helpers cover file selection/types, path/range normalization, and evidence display fields. Direct search never calls indexed retrieval or mutates workspace state.

### 4.2 Indexing paths

All mutation resolves the workspace, obtains engine writer admission under the path-specific lock mode, and checks manifest/index format compatibility before any recovery or storage mutation. The workspace write-intent lock and workspace/read-cache reservation exclude conflicting processes/readers according to path:

1. **Fresh/full build and rebuild (`rebuild`/no usable prior state):**
   - Validate compatibility/options and rebuild free-space preflight where a prior active index exists (current floor: one active-index copy; conservative same-size target `2 × active + 4 GiB`; warning band between floor/target; failed build retains prior active index).
   - Create a durable build record (`indexVersion`, generation, previous manifest hash, `hadIndex`, `publishing=false`) and stage the new index/manifest under `.zvec-grep/temp/` (`staged-index`). Fresh build streams through the store micro-batch writer; rebuild streams to staged storage without dropping the active index.
   - For rebuild with a valid prior published index, P2 staging releases the workspace/read-cache *reservation barrier* after preparing the durable build record/staged directory, while keeping exclusive writer intent. Readers of the verified published generation remain admitted while the new staged index is built; new writers/builds are excluded. Any doubt about record/manifest/index validity fails closed (readers wait/error rather than reading staging).
   - Before publication re-acquire the exclusive workspace/read-cache barrier so active readers/cached handles drain. Mark build record `publishing` with staged manifest; move active index → backup, staged → active, then atomically replace `manifest.json` with staged manifest. Only this manifest commit makes the new generation visible; committed record allows backup cleanup.
   - Cancellation/error before publication discards only this build's staging when ownership is proven (generation/record match), preserving the previously published index. Recovery after crash/publication interruption is defined in section 6.
2. **Incremental refresh (existing compatible active index):**
   - Acquire exclusive writer admission and hold the workspace/read-cache barrier for the whole pass. Existing readers finish/drain before mutation; new readers wait/error according to lock policy.
   - Open the active index in incremental mode, extract/embed as needed, and apply insert/update/delete changes through bounded commit batches/bulk native paths. The active index is mutated **in place**; there is no full copy-on-write generation swap.
   - Flush/close storage before updating the manifest. Failures/cancellation before publication may leave partially applied native rows/WAL state; they do not provide prior-generation rollback. Recovery runs under workspace admission before a reader or later writer reuses storage. If recovery cannot establish usable native state, return a typed error or documented recovery/freshness status. Safe recovery can leave partial but usable mutation results; a subsequent successful refresh converges them to workspace state, and a failed pass never claims success.
3. **Maintenance (`maintain`):**
   - Idle maintenance acquires exclusive workspace admission, opens the active index read/write without scan/model/embedding, flushes dirty collections, settles deferred maintenance, and runs at most one global maintenance action per invocation.
   - Fragment optimize runs outside the store state lock; directory/entity/file/scalar collection optimization stays under the store state lock. Workspace writer exclusion remains separate from the store state lock. Durable `optimize.pending` and writer-generation guards prevent stale finalization; daemon quiet/active-job gates preserve deferral policy (see `crates/AGENTS.md` and `native/README.md`).

Freshness sidecar is optional and settled by bracketing metadata captures; whole-tree passes reuse plan discovery instead of a second full walk where source supports it. No sidecar is treated as canonical index state.

### 4.3 Indexed retrieval

1. Validate request/workspace/config; require or perform refresh through the shared engine indexing/writer path when freshness policy demands it.
2. Normal reader admission holds the workspace shared read lock and checks recovery/valid published manifest before opening a read session. Resident read-handle caching is keyed by storage home + generation; a query leases an existing/new `IndexStore` read session. Eligible `Off`/`Background` indexed context calls can borrow the active writer session instead. Native handles must close before cache residency lock release, and writer admission drains cached normal-reader handles before in-place mutation or publication.
3. Query planning selects lexical/FTS, semantic/vector (when configured/available), structural/symbol, and filters. Missing optional capability is explicit; no silent model substitution.
4. Routes execute over the read session with bounded candidate depth. Ranking/fusion scores the whole recalled candidate entity pool before limit selection using shared deterministic rule-ranking policy (normalized RRF + bounded documented symbol/path/file-diversity adjustments); trace details are built only when requested. Structural queries read persisted metadata rather than scanning source.
5. Evidence results carry paths/ranges/scores/rank/freshness/gaps/truncation and remain addressable to source. Path/dedup/context windows happen after ranking without mutating scores implicitly.

Normal read sessions do not observe storage during an incompatible in-place writer pass because workspace admission excludes them; eligible context queries can borrow the active writer and receive an `updating` read-view label. Writer borrowing protects handle lifetime but does not promise an immutable multi-stage query snapshot. Normal readers may read the prior verified generation during rebuild staging P2 because that generation remains active/published until swap. This is admission + publication ordering, not universal MVCC semantics.

### 4.4 Context results and verified evidence

Context returns per-group results plus one deduplicated global ordering. Primary-group coverage gets priority among the first six rows; remaining candidates are appended. The response is not globally byte/token bounded, and both views contain `ContextItem` content for compatibility. The separate verified-evidence API checks source hash and range and applies item, snippet-byte, request-count, source-count and source-byte limits. The core does not compose or generate answers.

### 4.5 Extraction and model execution

Extraction dispatches by format/category under configured scan/size limits. Markdown produces heading/scoped fragments; supported code uses production `code-outline` for declarations/outline metadata while retaining source-addressable chunks; plain/other text uses bounded chunks. Unsupported/binary/oversized/undecodable inputs produce skip/failure reasons. Parsing failure is contained per file with deterministic plain-text fallback where permitted. Extraction does not depend on storage/CLI/models.

Models own catalog/artifact verification/cache and runtime lifecycle behind engine services. A `ModelRuntimeManager` owned by an engine instance shares lazy backends by key (reference/config/credential fingerprint/endpoint/cache/device/concurrency limit), leases counted handles, bounds idle/cache capacity, reuses scratch/batch admission, and releases on idle/shutdown/cancellation. Artifact cache locks are separate from workspace and runtime locks. Callers request embedding operations rather than constructing model paths/native handles.

### 4.6 Daemon, jobs, MCP, and CLI

Daemon workspace runtime registry owns per-workspace watcher state, dirty/indexed revision, scheduler jobs, and idle eviction. Scheduler lanes bound manual/watch concurrency, deduplicate/coalesce jobs, and expose queued/running/terminal progress/cancel state; daemon job state does not replace engine writer admission—direct CLI/processes and the daemon still coordinate through engine workspace locks/sessions. A daemon job can finish/fail independently of a cancellation; terminal state is published through one consistent snapshot contract.

Watcher events are hints; daemon/engine reconcile workspace state/freshness rather than trusting event completeness. CLI renders direct/server outcomes; MCP maps schemas/sessions/progress/consent to the same engine/daemon operations. Installer/setup commands are explicit, idempotent, and do not implicitly start indexing/model downloads/daemons.

## 5. Resource ownership and concurrency

One writer *owner* means workspace mutation has a single engine-mediated admission/coordination path. It does **not** mean every lock, lease, cache, session, or state object becomes one object or is removed.

| Resource/state | Owner and representation (AS-IS) | Lifetime / isolation | Relationship and do-not-conflate rule |
|---|---|---|---|
| Workspace identity/layout | Domain `WorkspaceLayout`/`Workspace` snapshot from manifest/config | Per operation/value (manifest refreshed on open) | Pure identity/paths/config/generation; grants no write authority by itself |
| Writer admission/registration | Engine indexing service locks (`LockWait`/`LockGuard`) + `WriterContexts` registry + `WriterSession` | One mutating pass per workspace; `WriterRegistration` ends/retires session, active `WriterLease` borrowers drain before retire | `WriterSession` holds storage handle(s), model leases, workspace snapshot, private `_home_lock`; indexed-search refresh may lease active session. Keep this shared session ownership; do not duplicate or collapse locks without proving scope equivalence |
| Workspace/write-intent/read-cache locks | `workspace/lock.rs` OS advisory file locks under `.zvec-grep/locks/` | Released by OS when file handles close/process dies; lock file paths remain stable | Write intent (shared normally/exclusive rebuild), workspace shared/exclusive barrier, read-cache residency lock protect different transitions. Do not "clean stale locks" by deleting in-use lock files |
| Native storage handles (`IndexStore`) | Storage wrapper opened in writer session or via read-session cache; raw native handles inside | Per opened writer/read session; closed before residency lock release/publish/shutdown | Native handle safety/threading belongs to wrapper; store object-state lock (protects in-process collection state during optimize etc.) is separate from workspace admission and must not be held across avoidable I/O |
| Reader leases/resident cache | `ReadSessionCache` (per workspace home/instance) with `ReadSessionLease` per normal query; cached handle guarded by generation + workspace read guard + cache residency lock | Query lease, idle timeout/reap thread; invalidated/drained before incompatible writes | Reuses open read handles; not an MVCC snapshot or a source of writer authority. Eligible `Off`/`Background` queries may instead borrow `WriterSession`; their result reports `updating` and carries no query-wide immutable-state guarantee |
| Model runtime leases | `ModelRuntimeManager` (engine-instance scope) with `ModelRuntimeLease`/entry keyed by model config/endpoint/credential fingerprint/device/limit | Lazy create, counted lease, idle timeout/capacity eviction, active-embedding/batch admission; drop releases lease | Lease may be held by `WriterSession`/queries; idle eviction must respect active leases. Do not equate runtime cache with workspace writer/read sessions |
| Artifact cache/download locks | Model artifact manager per-entry lock + verified cache files | Durable cache under configured model cache root, separate from workspace | Atomic verify/install/locking per artifact; never protected by workspace index lock |
| Config/authorization state | Config/auth modules + separate authorization lock/store | Resolved snapshot per request; explicit grant/revoke writes | Not part of index lock; credentials/secrets separated from query/index records |
| Daemon runtime registry | `WorkspaceRuntimeManager` per-workspace runtime entries (watcher, revisions, scheduler) | Daemon lifetime, idle TTL, clean shutdown | Scheduling/admission UI only; engine locks remain source of cross-process writer truth |
| Daemon jobs | `JobScheduler` job entries/queue/lane execution state | Queued→running→terminal or cancelled/evicted; bounded concurrency | Job active state is not an engine lock or durable index generation; cancellation must not delete another owner's state |
| Maintenance pending/generation debt | Persisted `optimize.pending`/manifest generation guard, storage/daemon maintenance policy | Durable until successful generation-unchanged finalization | Separate from reader/writer session caches; never clear based on wall-clock age or failed pass |
| Observability/redaction | Leaf observability primitives; process/daemon log sinks | Per process/sink | No ownership over engine state |

Concurrency invariants:

- Do not hold synchronous locks across `.await`, filesystem I/O, network/model calls, or user interaction unless the lock is explicitly an admission/file-lock protocol with documented whole-pass scope. Release state locks before expensive native/I/O work where the implementation already does so.
- Writer whole-pass workspace locks and store-state locks have different scopes; fragment optimize releases store-state lock while native/workspace writer exclusion remains.
- CPU/blocking work runs on worker/blocking contexts without starving async transport tasks; cancellation is cooperative at stage/batch boundaries.
- Normal reader admission/cache retirement is part of the publication protocol. Writer borrowing is a separate availability path protected by `WriterLease` lifetime and session retirement; it does not claim a stable logical snapshot. Removing a cache, generation check, lock barrier, or writer-session borrow requires evidence that its specific lifetime/visibility contract remains.

## 6. Persistence, publication, and recovery contracts (AS-IS)

These are current, path-specific guarantees to preserve during structural work; no TO-BE persistence change (for example atomic copy-on-write incremental generations) is approved here. A future change to these contracts requires an explicit architectural decision and compatibility/qualification evidence; do not infer such a guarantee from generic "atomic index" wording.

### 6.1 State locations and relocation

Workspace state lives in source-root `.zvec-grep/`:

```text
.zvec-grep/
  manifest.json
  index/        active published index (plus optional reconciliation/ and optimize.pending state)
  temp/         staged index/manifest and durable build record during build/rebuild/publication
  locks/        OS file locks for write intent/workspace/read-cache/authorization coordination
  credentials.key          optional key for saved encrypted API credentials
  authorization.json       optional remote-service consent records
```

User-level configuration/daemon/authorization/model cache/log locations are separate from workspace state (see config/user-state code paths). Moving/copying a workspace requires moving/copying the source directory together with `.zvec-grep`; moving/rearranging only `.zvec-grep` or its contents is unsupported. Manifest `sourceRoot`/version/generation are validated on open; relocation is not an excuse to reinterpret incompatible state or migrate in place. Do not treat a renamed unrelated directory with copied metadata as a separate workspace.

### 6.2 Format/version/recovery order

- Read/open validates manifest header, `sourceRoot`, schema/index/GC layout version and graph/storage compatibility **before** recovery or mutation. Unsupported index manifests return typed rebuild-required/upgrade errors; explicit rebuild may use readable settings but does not migrate incompatible index data in place. An index directory without manifest triggers rebuild-required unless a valid build record proves a fresh/pending build.
- Format/index version changes require explicit compatibility/rebuild policy and tests, never silent reinterpretation.

### 6.3 Full build/rebuild publication and recovery

- Staging/publication use `.zvec-grep/temp/` build record + staged manifest/index, flushed and directory-synced before publication. First build has no prior active index; rebuild retains active index through staging.
- `previousManifest` hash + generation ownership prevent stale completions from discarding a newer attempt or committed publication. P2 rebuild reader admission requires valid record, unchanged compatible manifest, readable published index, and presence of active index; any doubt fails closed.
- Publication moves active→backup, staged→active, then atomically replaces `manifest.json`; committed detection is manifest `storageGeneration == record.generation`.
- Crash/error during publication is detected before serving readers (`needs_recovery`): backup exists without valid record → fail closed; record `publishing` and manifest not committed and equals `previousManifest` → restore backup (or delete active if `!hadIndex`) then clean staging/record/backup; if manifest changed unexpectedly → fail closed. Invalid record during **explicit rebuild** may discard staging only when no backup exists. After commit, cleanup removes backup/staging/record; cleanup failure leaves committed record so next writer finishes. Failed build before publication preserves prior active index where path supports it; no broad guarantee beyond these checks.

### 6.4 Incremental in-place mutation

- Incremental refresh holds exclusive workspace/read-cache admission; it does not stage a replacement generation. It opens the existing native storage incrementally, applies bounded changes, flushes/retires writers, closes storage, then writes/updates manifest state on completion.
- A native write/embedding/process error before manifest update leaves the active index potentially partially mutated; the previous manifest does not restore old rows. The persisted native WAL/collection state is recovered/flushed on the next storage open/query/status/refresh under workspace admission. If native recovery fails or structural trust cannot be established, callers receive a typed error or documented recovery/freshness status. Safe recovery may expose a structurally usable partial state under the requested freshness contract; a later successful refresh repairs it to current workspace state. This path offers neither atomic whole-generation publication nor rollback to prior bytes.
- Deleting/changing only metadata without matching active collections is invalid; sidecar/optimize markers never substitute for native rows.

### 6.5 Maintenance/optimize and deferred state

- Maintenance/finalization outcome is guarded by persisted `optimize.pending` retry intent and writer-generation stamps; marker removal happens only after a successful generation-unchanged finalization.
- Fragment optimize releases the store state lock; scalar collection optimize and directory/entity/file finalize operations remain under it as implemented. Patched native SDK may reject other native readers/writers during optimize; workspace writer/read admission still serializes product callers. Do not generalize fragment/outside-lock behavior to scalar maintenance.
- The previously researched M3-B handle-based outside-lock scalar maintenance path is blocked on pinned/patched zvec 0.8.1 and must not be re-enabled without a separately qualified native decision. Daemon deferred-maintenance quiet/active-job gates remain policy-sensitive (`crates/AGENTS.md`).

### 6.6 Reader visibility and cached handles

- A normal reader holds workspace shared admission, runs recovery checks, then opens/leases an `IndexStore` read session against the validated published manifest/generation. The read-session cache may reuse native handles for the same workspace home/generation up to idle timeout; generation mismatch opens a fresh session and cache eviction closes native handles before releasing residency lock.
- Indexed context queries with `Off`/`Background` may borrow the registered writer session before normal read admission. The `WriterLease` keeps the handle alive through query completion; retirement drains borrowers before close/publication. Each query operation can still overlap writer commits, so this is not a query-wide snapshot. `Wait` refreshes first and uses normal reader admission.
- Incremental/maintenance writers drain normal cached handles before mutation. Rebuild staging P2 permits normal readers of the verified old published index; publication reacquires the exclusive barrier so active leases drain and no normal reader sees a partial directory swap. This is lock/admission-based visibility, not MVCC.
- `ContextWorkspaceIndex.observation` captures the selected manifest generation and labels the read view (`published`, `updating`, or `refreshed`) at the retrieval boundary. A generation does not identify each incremental in-place state; item source hashes and ranges identify content evidence.

### 6.7 Crash/process lock semantics

- Workspace locks are OS advisory file locks on persistent paths; process death closes fds and releases locks. There is no safe lock-file age heuristic; do not delete/replace lock files to recover "stale" locks or reuse their paths while handles exist.
- Native incremental WAL recovery is performed under workspace admission before reads/writes where implemented; failure returns storage errors rather than pretending success. Sidecar reconciliation/cache is optional/additive; missing/corrupt/oversized/incompatible/symlinked sidecars are non-fatal and never prerequisites for canonical queries.

### 6.8 Daemon state

Daemon jobs/watch registrations/resident runtimes are in-memory and reconstructed after restart; only explicitly persisted files are durable. Workspace index persistence remains engine-owned. Shutdown drains/cancels bounded work and releases locks/runtimes/native handles; forced termination leaves durable workspace recovery to the engine paths above.

## 7. Error handling, cancellation, and lifecycle

- Engine returns typed `EngineError` categories (invalid argument, unsupported format, authorization/consent, unavailable model/runtime, busy/conflict, cancelled, resource limit, I/O/storage/native/recovery) rather than generic envelopes. Boundaries map to exit/tool/protocol errors without losing actionable category.
- Partial success reports per-file skip/failure/gaps/truncation. Cancellation/error cleanup preserves state owned by that operation only: full build/rebuild discards staged state and preserves prior published index; incremental may leave partial native rows/WAL for recovery/convergence; daemon cancels/retires job-owned work.
- Cancellation flows through admission waits, scan/extract/embed/write/finalize loops and model batches where supported; `WriterLease` borrowers retain session resources (storage/model leases/home lock) if indexing aborts until they drop. `WriterRegistration::retire` waits for active borrowers, then retirement closes storage/publishes; dropping registration unpublishes without letting another process bypass admission.
- Shutdown stops intake, cancels/drains owned jobs/borrowers within bounded time, flushes durable state, releases runtimes/read caches/locks, reports forced termination honestly.

## 8. Security and native boundaries

- Validate filesystem paths/symlinks/roots, request schemas/limits, encodings/ranges, model artifacts, credentials, and native lengths/pointers at boundaries. Do not follow symlinks out of workspace or read unbounded content by default.
- Remote-capable model/artifact/network use requires explicit authorization/config before network; credentials redacted and never persisted in URL/index/error records. Local capability unavailability yields typed errors rather than insecure/incorrect fallback.
- Native FFI lives behind safe wrappers (`zvec-rust`, `zg-zvec-fp16`, `zg-llama-native`, model bridges) with documented safety contracts, no unwinding across FFI, explicit handle close/drop, and pinned SDK/patch provenance. Native mutations follow engine persistence/publication boundaries; wrapper thread-safety assumptions must be explicit.
- Native qualification is separate from ordinary workspace tests; patched native behavior must not be inferred from crates.io/unpatched SDK or static analysis.

## 9. Implementation design constraints and preserved simplifications

This section preserves selected hard-won rationale so structural refactoring does not reintroduce removed work. Detailed history/evidence remains project knowledge linked in [`docs/README.md`](docs/README.md); do not copy research campaigns into production specs.

### 9.1 Extraction and code-outline
- One production structural frontend (`code-outline` crate) feeds declaration/outline metadata for supported languages; experimental parser decomposition remains rejected research, not a second production parser path.
- Extraction is bounded/source-addressable, contains parse failures per file, and uses deterministic plain-text fallback rather than fabricating metadata. Symbols/bodies: declaration bodies are opaque to outline; metadata is persisted once and reused for symbol retrieval, not re-parsed per query.
- Preserve single extraction/scanning ownership and streaming/bounded buffers; do not add duplicate parsers/extractors per surface or materialize whole files/corpora unnecessarily. Streaming token-density detection (whole-input UTF-16 semantics preserved across windows) is the kind of removed full-buffer work not to revert without measurement.

### 9.2 Indexing, storage, and embeddings
- Fresh builds stream source → extraction/embedding → native micro-batches instead of retaining all corpus rows in memory; incremental passes mutate active collections and reuse existing/vector data through verified M2 reconciliation (identity + content-addressed reuse), not unconditional re-embedding.
- Reuse FP16 scratch buffers/row projections rather than allocate per row; same-pass embedding dedup is not persisted reuse authority. Reconcile reuse only with verified fragment identity/fingerprint; content-addressed reuse under a new fragment ID is a write, not read-only reuse.
- Indexed ranking fetches serialized entity payloads to validate rank fields and fragment ownership, then keeps compact rank views and hydrates selected full entities. The `rank_payload_bytes_returned` counter measures canonical payload bytes transferred by the storage API, not physical disk I/O. No persisted projection/schema change is approved without equivalent-ranking and write-cost evidence.
- Bound model batches/concurrency and prepare per-model-kind routes lazily and reuse them; keep cache/reuse under explicit model lease identity (endpoint/credential fingerprint/device/limit) rather than sharing incompatible runtimes.
- Do not add a second staging/copy-on-write path to incremental mutation; only full build/rebuild stages generations. Preserve native bulk-streaming, generation guards, and cleanup/stale-completion protection rather than rewriting them as generic atomic snapshots.
- Read-handle caching and writer-session borrowing are intentional performance/lifetime mechanisms (avoid repeated storage open/close and allow query refresh to share an active writer pass). Do not remove/merge them as "duplicate locks" without proving the cache/admission/lifetime invariant is preserved.
- Preserve the settled-sidecar pre/post capture discipline and whole-tree plan reuse; do not add redundant full-tree scans or make optional sidecar repair mandatory.

### 9.3 Native zvec, FTS, ANN, and maintenance
- Pinned zvec 0.8.1 + ordered patch stack implement maintenance/WAL/integrity guards, fresh-staging bulk ingestion, rollover/IDMap/Arrow/FTS/scalar preparation/recovery, FTS sorted-run/grouped metadata/spill/buffer reuse, HNSW bulk/prune/query/lock fixes, and test-skip controls (`native/README.md`, `native/patches/`).
- Preserve patch categories/invariants: native transactional ordering/tombstone/failure propagation, bounded bulk memory, safe stale-staging/recovery guards, FTS representation/posting reuse, and HNSW bulk/prune bounded lock behavior. Do not reintroduce a duplicate FTS representation/copy path or per-row commit scheme merely to simplify code.
- Optimize/maintenance lock split is deliberate: fragment optimize outside store state lock; scalar/directory/entity finalization and collection maintenance under their implemented locks; M3-B outside-lock scalar maintenance remains blocked. Preserve durable pending markers/generation debt and daemon quiet/active-job gates.
- Flat is the default for new vector collections (ADR 0010); HNSW remains optional/readable and graph remains optional/experimental. Existing persisted schemas are not silently migrated or rebuilt. Reopening native algorithm research requires separate authorization/qualification, not a refactor side effect.

### 9.4 Retrieval, ranking, context/RAG
- One entity-level indexed path fuses route ranks and applies the shared deterministic rule ranker. Discovery JSON rows are materialized only when the trace path is set and its sink opens. No `ZVEC_RAG_*` environment variable changes production ranking, rank limit or context selection.
- Adaptive recall can repeat saturated routes at increasing depths because storage exposes top-k, not continuation cursors. Its constructed route plan now also supplies the RRF normalization, avoiding a second route/filter construction. An underfilled route is not skipped on later rounds: writer-borrowed reads can observe concurrent in-place commits, and the API does not establish a stable snapshot that would make exhaustion permanent.
- Context ordering deduplicates entity candidates, prioritizes up to six primary-group coverage rows, then appends the remaining global order. It does not apply a global item/byte/token cutoff. Per-group and global `ContextItem` content remain duplicated in the public response for compatibility.
- Verified evidence assembly has separate content/item output budgets and fixed request/source acquisition caps. It verifies source hash and coordinates, returning gaps for stale or capped items. A future globally budgeted context response or reference-only group schema requires an explicit API/transport version decision.
- Historical parser/ranking/selector research under `docs/rag/` remains evidence. The removed runtime variants are not kept as duplicate production implementations.

### 9.5 Daemon execution model and observability
- Scheduler/lane coalescing, watch debounce bounds, and job dedupe reduce duplicate work, but engine workspace locks remain cross-process writer truth. Do not alter execution model/spawn/blocking placement speculatively without measurements (`docs/execution-model-20261210.md`).
- Terminal job state/progress/results use a single consistent publication snapshot; never derive terminal values from stale transition cells (`docs/daemon-job-state-20261210.md`).
- Shared redaction/sanitization is centralized; do not duplicate ad-hoc masking in surfaces or emit raw secrets on error paths.

## 10. Common change map and current status sources

| Change | Primary source boundary | Contract / verification entry point |
|---|---|---|
| Product promise or user-visible behavior | `PRODUCT.md`, `DESIGN.md`, then the owning engine/adapter | Product acceptance tests; `docs/specifications/contracts.md` |
| CLI flags, output, progress or setup | `crates/zg-cli/`, `crates/zg/` | `crates/zg/tests/`, CLI/interface specs; keep result semantics in the engine |
| MCP schema, daemon protocol or lifecycle | `crates/zg-transport-mcp/`, `crates/zg-daemon-protocol/`, `crates/zg-daemon/` | protocol/parity/lifecycle tests and `interfaces-daemon.md` |
| Query route, ranking, context or freshness | `crates/zg-engine/src/api/`, `pipelines/indexed_search/`, `pipelines/path_search/`, workspace admission | retrieval/context specs; query, ranking, freshness and concurrency tests |
| Indexing, commit, publication or recovery | `crates/zg-engine/src/pipelines/indexing/`, `storage/`, `workspace/` | indexing/storage spec; staging, WAL, crash/reopen, tombstone and subsequent-write tests |
| Model/artifact/authorization behavior | `crates/zg-engine/src/models/`, `authorization/`, config/workspace modules | model and workspace/config/authorization specs; real-model and grant/revoke tests |
| Native SDK/FFI/build/package | `native/`, `crates/zvec-rust/`, engine storage wrappers | `docs/specifications/native.md`, native pin/patch checks, exact loaded-library identity and recovery tests |
| Performance claim or resource behavior | owning implementation only after measurement | [`PERFORMANCE.md`](PERFORMANCE.md), frozen workload and raw receipt; distinguish component from whole-path evidence |

Current AS-IS/TO-BE reconciliation remains in [`docs/specifications/alignment-plan.md`](docs/specifications/alignment-plan.md); the 2026-12-19/20 reset history remains in [`docs/architecture-reset-20261219.md`](docs/architecture-reset-20261219.md). Neither historical alignment status nor a component test result is a release qualification. The native write campaign is summarized in [`PERFORMANCE.md`](PERFORMANCE.md): component-level convergence, global E2E pending, no proven global cost floor, not production-qualified.
