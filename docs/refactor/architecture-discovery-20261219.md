# ZVEC-GREP architecture discovery

**Status:** DONE — read-only source and repository discovery; no implementation refactor.

**Evidence baseline:** `main` at `05ca52797a905092e8f186b86e5477a66624ba94` (2026-12-19). All source claims below refer to that commit unless a worktree or stash is explicitly named. This report is a decision input, not authorization to implement the proposed target.

## 1. Executive summary

The production Rust application has a layered outer shell around a deliberately broad, mostly private engine. `zg` / `zg-cli`, daemon, protocol and MCP crates route requests to `zg-engine`; the engine owns indexing, extraction, model runtimes, retrieval, workspace state and zvec storage. `zg-host-native` isolates filesystem scan/watch behavior; two small crates isolate unsafe FFI surfaces. Search and indexing share an engine instance and model runtime in resident mode, while workspace locks, generation manifests and storage leases protect durable state across processes.

The main architecture risks for a reset are **boundary leakage** and **repository/product ambiguity**, not evidence that the engine must be rewritten. The daemon protocol crate imports engine types, and MCP reuses both CLI and engine types, so presentation, application DTO and engine API contracts are coupled. The engine itself has many domains but the current source intentionally keeps them private; no evidence here justifies crate splitting. There are multiple release-era source trees in the repository: Rust, TypeScript under `src/` with tracked `dist/`, current native SDK integration, standalone M4 research, and explicitly retired V1 archives. These have different maintenance and compatibility status and must not be collapsed indiscriminately.

Two live experiment worktrees contain uncommitted work. The parse branch includes CLI/daemon/runtime/native maintenance edits and recent HNSW/FTS evidence; the code-parser worktree contains a partial parser decomposition into three new crates. Five stashes also remain. Those are outstanding integration/evidence items: preserve and inventory them before any reset that changes paths, branch topology or release ownership.

## 2. Evidence and confidence

- **Verified fact**: directly inspected source, manifests, current Git metadata, or repository guidance at the stated baseline.
- **Hypothesis**: plausible architecture concern from source shape; needs call-site, test, consumer or runtime confirmation before action.
- **Proposed decision**: target direction for owner approval; not a finding about current behavior.

No tests, builds, SDK build, benchmark, stash apply, worktree change, or persistent index update was performed. I attempted the required semantic workspace search for cross-file architecture evidence, but the retrieval call remained pending without returning evidence; the report therefore cites direct source/manifests/Git inspection. Root `AGENTS.md`, `rust/AGENTS.md`, `rust/crates/zg-engine/src/models/AGENTS.md`, and `research/m4-native/AGENTS.md` were read where applicable. The existing `rust/ARCHITECTURE.md`, `PLAN.md`, dated reports and handoffs were used as navigation, then checked against baseline source.

## 3. AS-IS repository and production boundaries

### 3.1 Repository regions

| Region | Verified role | Reset treatment |
| --- | --- | --- |
| `rust/crates/` | Current Rust workspace: executable, library, daemon, transports, engine, native adapters and test helpers. Workspace default member is `zg`; `zvec-rust` is explicitly excluded as a workspace member and path-patched. | Primary production source at this baseline. Preserve storage and wire contracts while deciding boundaries. |
| `src/`, `dist/`, root `package.json` | TypeScript/npm source and generated/published `dist`; npm exports `dist/index.js` and `dist/cli/index.js` and builds with TypeScript. | **Hypothesis:** overlaps user-facing product behavior with Rust. Determine supported package/release consumers before retirement; presence alone does not prove dead code. |
| `native/`, `dist/native/` | Pinned and patched C++ zvec SDK source/build integration, verification scripts and packaged native outputs. Root Cargo bindings link this SDK. | Production dependency, not disposable research. Retain pin/patch/build provenance and target qualification. |
| `research/legacy-rust-v1/`, `research/legacy-native-0.7.2/` | Patch/provenance preservation for retired incompatible runtime/native line. READMEs explicitly say not to apply wholesale or qualify against the recovered runtime. | Retirement/archive candidates only after preservation needs and references are settled. Never merge into current runtime by path similarity. |
| `research/m4-native/` | Standalone C++/Rust-bridge prototype and measurement harness with its own `AGENTS.md`, policy, results and durability invariants. It is explicitly not production zvec/engine/daemon/index integration. | Keep research boundary until an owner decision promotes a specific design with evidence. |
| `benchmarks/`, `docs/rag/`, `rust/docs/` | Frozen benchmark datasets/reports/tools, product RAG research/ADRs, Rust recovery/performance/refactor/handoff evidence. | Consolidate navigation and current-state pointers; retain raw evidence and historical receipts. |
| `dist/`, `node_modules/`, `.cache/`, `.tmp/`, `.work/`, `.build-tmp/`, `.zvec-grep/` | Mix of release artifacts, dependencies, scratch outputs, local SDK/build work, and local search index. These are not all source-of-truth documents. | Do not fold generated/local state into a source reset. Repository has substantial local operational state beyond tracked source. |

Evidence: [root package.json](../../package.json), [Rust workspace manifest](../Cargo.toml), [native README](../../native/README.md), [legacy Rust archive README](../../research/legacy-rust-v1/README.md), [legacy native archive README](../../research/legacy-native-0.7.2/README.md), [M4 guidance](../../research/m4-native/AGENTS.md).

### 3.2 Rust crate dependency graph

The following graph summarizes direct in-workspace dependencies from Cargo manifests. Native and third-party links follow the graph.

```mermaid
flowchart LR
  zg[zg executable] --> cli[zg-cli]
  zg --> daemon[zg-daemon]
  zg --> protocol[zg-daemon-protocol]
  zg --> engine[zg-engine]
  zg --> obs[zg-observability]
  cli --> engine
  cli --> protocol
  daemon --> engine
  daemon --> host[zg-host-native]
  daemon --> obs
  daemon --> protocol
  daemon --> mcp[zg-transport-mcp]
  mcp --> cli
  mcp --> protocol
  mcp --> engine
  mcp --> obs
  engine --> host
  engine --> llama[zg-llama-native optional]
  engine --> fp16[zg-zvec-fp16]
  engine --> zrust[zvec-rust patched binding]
  testkit[zg-testkit] -. dev .-> engine
  zrust --> sys[zvec-rust-sys]
  sys --> sdk[zvec C API / C++ SDK]
```

Important non-Rust dependencies and build identity:

- `zg-engine` depends on `code-outline` Git tag `v0.1.0` for code outlining; model support includes `llama-cpp-2` and `ort` (ONNX Runtime, dynamic-load configuration), plus model2vec/tokenizers and Qwen HTTP support. `ort` API feature is not the downloaded runtime version; the engine build script pins runtime provenance (comment in manifest). CUDA/Vulkan are feature paths, not default features.
- Workspace pins `llama-cpp-2` and `llama-cpp-sys-2` to the same Git revision. `zg-llama-native` is a narrow `libloading`/sys FFI exception to workspace unsafe-code prohibition. `zg-zvec-fp16` is a second narrow unsafe exception because the binding lacks safe FP16 writer/query constructors.
- `zvec-rust = 0.8.1` is path-patched to `rust/crates/zvec-rust`, whose normalized manifest depends on `zvec-rust-sys`; `native/README.md` identifies pinned SDK source `8f6d600…`, local patches and `native/build.sh`. The read-only discovery did not rebuild or verify a locally installed native binary against that source pin.
- `zg-daemon` owns HTTP/stdio bootstrap and MCP hosting, not the search engine. `zg-transport-mcp` depends on `zg-cli`, `zg-engine`, protocol and observability; this is an actual coupling to reuse CLI parsing/rendering, not a neutral transport boundary.

Evidence: [Cargo workspace](../Cargo.toml), [engine manifest](../crates/zg-engine/Cargo.toml), [daemon manifest](../crates/zg-daemon/Cargo.toml), [MCP manifest](../crates/zg-transport-mcp/Cargo.toml), [native pin](../../native/zvec-pin.txt), [Rust architecture guide](../ARCHITECTURE.md#crate-boundaries).

## 4. Execution paths and state ownership

### 4.1 CLI and resident request entry

```mermaid
sequenceDiagram
  participant U as CLI / MCP client
  participant P as zg main + zg-cli plan
  participant D as zg-daemon / workspace runtime
  participant E as ZvecGrep / EngineService
  participant I as indexing or retrieval service
  participant S as scanner / model runtime / zvec store
  U->>P: args, config, request
  alt server mode
    P->>D: daemon HTTP or stdio bootstrap
    D->>D: auth, jobs, watcher and workspace coordination
    D->>E: one process-level Arc<ZvecGrep>
  else direct mode
    P->>E: command execution for command lifetime
  end
  E->>I: typed engine API call
  I->>S: scan, extract/embed/write OR open/read/query
```

`zg/src/main.rs` parses CLI, validates/initializes observability, selects a Tokio runtime, then dispatches the `CliPlan`. The `zg-cli` library owns parsing, validation, request construction and rendering. Direct execution creates engine/request services for the command lifetime. The daemon uses a resident process-level `Arc<ZvecGrep>` and workspace runtime to coordinate background jobs and watcher signals; daemon protocol streams serializable operation/progress DTOs. MCP normalizes/validates tools and renders results through shared CLI facilities.

State owners:

- `ZvecGrep`/`EngineService`: model manager, workspace index service/writer contexts, optional read-session cache, close state. A clone shares service state. No process-global engine singleton is declared.
- Resident daemon workspace runtime: watcher, per-workspace pending changes/jobs, idle lifecycle, refresh/index coordination. It asks the engine to index or query; the engine remains owner of engine and storage operations.
- Workspace directory `.zvec-grep/`: manifest and source/index metadata, lock files, generation/build records, credentials and index storage. Persistent schema and compatibility versions are engine contracts.
- Model runtime manager: cached backend instance and its resources keyed by model/config identity; leases protect active use. A shared CPU compute pool is process-level within the engine model subsystem. Active and idle policy is configurable.
- Native zvec store: collection handles, table state, mutation debt and native maintenance. A process-local weak registry shares a store by path; OS/file lock protects cross-process access and native handle lifetime.

Evidence: [CLI process entry](../crates/zg/src/main.rs), [engine API](../crates/zg-engine/src/lib.rs), [EngineService](../crates/zg-engine/src/service.rs), [daemon entry](../crates/zg-daemon/src/lib.rs), [workspace runtime](../crates/zg-daemon/src/workspace_runtime.rs), [daemon runtime contract](../ARCHITECTURE.md#resource-ownership).

### 4.2 Indexing and publication

1. `ZvecGrep::index` enters `WorkspaceIndexService::index`; it resolves workspace layout, acquires writer intent/workspace lock, reads compatibility metadata, validates scan policy and storage health, handles stale/unusable storage, and decides no-op/clean-scan/rebuild paths.
2. `index_workspace_with_digest` coordinates one or more passes. `plan_pass` reads a storage snapshot, scans through `WorkspaceScannerPort` (`NativeScanner` in production), classifies files, computes file diffs and resolves IDs. It collects freshness evidence for the full-scan pass.
3. Changed sources are read/decoded and routed through extraction. Code goes through the code outline path; markdown and text have separate extractors; image extraction can produce image entities, although the architecture guide says current image files are skipped in indexing policy. Extraction validates entity content against source ranges.
4. Preparation applies input/resource budgets, reusable embedding checks and model preparation. The model runtime is prepared lazily when a real embedding batch is needed. Embedding batches may run concurrently under explicit admission/backpressure; commit sink queues and drains writes, preserving error/cancellation handling.
5. `IndexStorage` batches native row writes into zvec. Store tables represent directories, entities, files and fragments. A workspace generation is staged; manifest publication/swap is the visibility boundary. Failure paths preserve the prior published generation or leave recoverable staged/pending markers for the next operation.
6. Finalization tracks mutation debt and maintenance state. Native fragment optimize may run after releasing the store state mutex while an iterator/maintenance gate protects native handle constraints; scalar/directory/entity/file maintenance remains under the state lock because pinned native zvec rejects reader/writer coexistence with `optimize()`. Durable `optimize.pending`, writer-generation checks and WAL recovery preserve retryability.

Failure semantics are intentionally fail-closed at compatibility, lock, corruption, cancellation, model terminal failure and publication boundaries. Search/index errors become structured `EngineError` with user-facing reports; per-file indexing failures can be accumulated, then selected files can be retried. A partially committed but unpublished generation is detectable by row/index epoch versus manifest and is repaired on a later pass. A failed rebuild retains the old active index until publication succeeds.

Evidence: [index service](../crates/zg-engine/src/pipelines/indexing/service.rs), [index coordinator](../crates/zg-engine/src/pipelines/indexing/entry.rs), [scan/diff and pass pipeline](../crates/zg-engine/src/pipelines/indexing/pipeline.rs), [commit sink](../crates/zg-engine/src/pipelines/indexing/commit_sink.rs), [workspace publication/recovery](../crates/zg-engine/src/workspace/index.rs), [workspace admission](../crates/zg-engine/src/workspace/lock.rs), [store state and maintenance](../crates/zg-engine/src/storage/store/mod.rs), [Rust architecture storage contract](../ARCHITECTURE.md#retrieval-and-indexing).

### 4.3 Content extraction and model execution

The extraction dispatcher is private to `zg-engine`. It classifies by format/category, routes code, markdown, image or plain text, and returns entities plus source ranges, metadata and retrieval fragments. Code outline is an explicit Git dependency. The current output type has an optional graph result, but production code outline currently provides `None` outside the gated graph capability; SQLite graph storage is behind the `graph` feature and is not default-enabled. This is a real dormant/optional branch to classify, not proof that it is removable: confirm API/product support, fixtures and intended promotion before retiring it.

Model responsibilities are split inside `models/`: catalog/reference resolution; artifact download/verification/atomic cache publication; backend factory; backend implementations (model2vec, Qwen, Transformers/ORT, llama.cpp); runtime cache, lease and concurrency admission; CPU compute pool. Pipelines depend on runtime interfaces/leases, not concrete backend classes. Model failures carry structured metadata for retry/fail-fast decisions; secrets should not enter logs or cache identity as raw credentials.

Evidence: [extraction dispatcher](../crates/zg-engine/src/extraction/service.rs), [extraction SPI](../crates/zg-engine/src/extraction/spi.rs), [backend factory](../crates/zg-engine/src/models/backends/factory.rs), [runtime manager](../crates/zg-engine/src/models/runtime/manager.rs), [compute pool](../crates/zg-engine/src/models/runtime/compute.rs), [models guardrails](../crates/zg-engine/src/models/AGENTS.md).

### 4.4 Retrieval, context assembly and direct lexical path

`ContextOptions::rg` is a retrieval choice, separate from `--mode direct|server`. Embedded grep (`LexicalSearchService`) owns ignore-aware filesystem traversal, matcher/searcher creation, filtering, deterministic sorting and lexical context assembly. It does not invoke an external ripgrep process. Current path lookup can optionally enrich lexical matches from source structure.

Indexed search normalizes query/routes into groups; optionally embeds vector routes via a model lease; applies path/file/format filters; queries storage; adaptively increases recall depth; fuses route candidates (RRF and fragment-level signals); ranks, traces and converts results into context items/coverage/diagnostics. `context_from_index` runs query groups and assembles final context using selection/target logic and configured budgets. The indexed service chooses refresh/freshness behavior, workspace read lock, optional writer fast path, manifest generation and a read-only store session.

A resident read-session cache owns native read handles, keyed by workspace path/generation, with leases, idle reaping, and a read-cache residency lock. Writers retire cached reads before changing storage. The engine service can use uncached one-shot read sessions in direct mode. The code has two significant query pipelines by product design (embedded lexical/direct and indexed hybrid); they overlap in result/context DTO construction and filtering semantics, but are not drop-in duplicate executions because they differ in freshness, available fields, ranking and I/O. Consolidation is a hypothesis to test at shared contracts, not a recommendation to force both into one pipeline.

Evidence: [EngineService routing](../crates/zg-engine/src/service.rs), [direct lexical service](../crates/zg-engine/src/pipelines/direct_search/mod.rs), [indexed workspace service](../crates/zg-engine/src/pipelines/indexed_search/service.rs), [search planner/fusion](../crates/zg-engine/src/pipelines/indexed_search/pipeline.rs), [context grouping/assembly](../crates/zg-engine/src/pipelines/indexed_search/context.rs), [read sessions](../crates/zg-engine/src/storage/read_session.rs), [workspace locks](../crates/zg-engine/src/workspace/lock.rs).

## 5. Architecture findings and unnecessary complexity candidates

### 5.1 Verified boundary issues

1. **Protocol depends on the engine API.** `zg-daemon-protocol` has a direct `zg-engine` dependency, and architecture docs state protocol DTOs wrap some public engine types. Therefore engine public types participate in transport schema/serialization evolution. This is a concrete dependency inversion/coupling seam. **Proposed direction:** protocol owns stable transport DTOs, adapters translate to/from engine types. This can alter wire compatibility and needs owner decision plus a versioned migration plan.
2. **MCP depends on CLI and engine directly.** MCP imports `zg-cli`, protocol, engine and observability. Reuse avoids duplicate parser/rendering today but makes CLI presentation utilities and MCP tool contracts co-evolve. **Hypothesis:** a small shared request/presentation module may reduce coupling, but moving it could add a new crate and must be based on actual shared call sites, not pattern preference.
3. **One engine crate owns many cohesive subsystems.** `zg-engine` combines API/config/authorization, domain, extraction, lexical/indexed retrieval, indexing, models, storage and workspace. Most internals are private, enabling cohesive in-process ownership. **Proposed direction:** retain as the default; consider internal modules or crate seams only where compile dependency, independent release, test boundary or ownership evidence demonstrates benefit. Do not infer that number of directories requires crate splitting.
4. **Large coordinators encode ordering contracts.** Index service/pipeline and store finalization hold lock, cancellation, commit-drain, recovery and publication ordering. Splitting by line count can hide behavior. Existing plan already records a closed structural pass threshold and open engineering residuals; it is stale relative to the post-plan merge at baseline and must be reconciled rather than treated as current acceptance.

Evidence: [protocol manifest](../crates/zg-daemon-protocol/Cargo.toml), [transport manifest](../crates/zg-transport-mcp/Cargo.toml), [crate dependency rules](../ARCHITECTURE.md#dependency-rules), [reset-era plan](../../PLAN.md), [store ownership](../crates/zg-engine/src/storage/store/mod.rs).

### 5.2 Complexity / duplicate-state candidates (hypotheses)

- **Workspace freshness has multiple evidence layers:** daemon watcher-delivered change batches; engine source digests/clean-scan cache; manifest/index epochs; pending repair paths; storage health marker. These address different races and failure modes. Audit whether any evidence is derivable or duplicated before a reset; do not remove a layer from names alone.
- **Native and engine persistence each track recovery/maintenance state:** workspace generation/build record and native collection WAL/`optimize.pending`/writer generation. These protect different publication levels. The multiple markers are justified by layered durability unless a cross-layer state table proves duplication.
- **Model runtime has multiple concurrency limits:** process compute-pool threads, model/backend sessions, per-operation embedding permits, and batch scheduling. They cap different resources. Collect actual ownership/call graphs before merging schedulers; avoid a second process-global admission system.
- **Extraction result carries optional graph output alongside entities.** The default graph feature is off; SQLite graph implementation is gated. Confirm whether all current production `ExtractionOutput` callers ignore graph and whether graph work is still planned before simplifying this representation.
- **`zvec-rust` and FFI helper crates are wrappers at the native boundary by design.** Do not classify them as redundant just because they wrap a C API: typed safe calls and isolated unsafe code are meaningful invariants. Review actual symbols and missing upstream safe APIs before replacing them.
- **Direct vs indexed search and CLI vs MCP rendering share some DTOs/utilities.** Standardize cross-path behavior contracts only where user-visible parity is required. Avoid a generic command bus, adapter registry or large abstraction framework; current docs explicitly discourage these without multiple real implementations.

## 6. Legacy retirement candidates and preserved contracts

### 6.1 Candidates

- `research/legacy-rust-v1` patches and `research/legacy-native-0.7.2` patches are explicitly preservation-only inputs for an incompatible retired V1 architecture/runtime. They are candidates for long-term archive relocation or an external immutable artifact store **after** confirming required provenance and references. Keep provenance/hash and README; never apply whole patches to current runtime.
- Root TypeScript `src/` and generated `dist/` are possible overlapping product implementations; `package.json` still publishes them. Candidate retirement depends on package/release/dependent consumer inventory, parity policy, migration window, and current support owner. Do not label them obsolete solely because Rust is primary in this report.
- Legacy daemon/MCP protocol handling and compatibility fields in current Rust code remain intentional interoperability behavior until supported installed versions are bounded. Existing code rejects incompatible daemons rather than replacing them silently; that fail-closed behavior is a contract.
- Optional `graph` storage and graph extraction output are dormant-by-default candidates. Public API expectations and intended feature release are unresolved.
- Code outline parser is current at baseline, but uncommitted code-parser worktree explores a multi-crate replacement. Decide whether to adopt that direction only after review of parser output/range stability, fallback semantics, dependency footprint, and ownership boundaries.

### 6.2 Contracts to preserve through a reset

1. Published workspace manifest/index compatibility versions and no silent in-place migration/downgrade assumption.
2. Atomic staged rebuild: previous published generation survives until replacement is durable/published; crash records recover or fail closed.
3. Workspace writer/read-cache/intent lock order, lock timeout/cancellation behavior and native handle lifetime before lock release.
4. Pinned zvec revision/patch set and native `optimize()` concurrency limitation; do not re-enable reader/writer maintenance overlap without new native proof.
5. WAL recovery, `optimize.pending`, mutation debt and maintenance retry semantics.
6. Search contract: direct lexical mode vs indexed FTS/vector/hybrid selection; result ordering, context/source ranges, route fusion, filter, budget and diagnostics semantics.
7. Embedding identity/dimension compatibility, credential redaction, lazy preparation, cancellation/progress and bounded transient retry behavior.
8. Indexing behavior: scan rules, format decoding, extraction ranges, unchanged-file detection, delete/retry semantics and partial failure reporting.
9. Daemon HTTP/stdio lifecycle, protocol versioning, auth/loopback binding, job coalescing, watcher freshness contract and CLI/MCP presentation compatibility.
10. Research/benchmark evidence is immutable/versioned; never rewrite frozen datasets or receipts as part of structural cleanup.

Evidence: [workspace version checks](../crates/zg-engine/src/workspace/mod.rs), [manifest validation](../crates/zg-engine/src/workspace/manifest.rs), [lock protocol](../crates/zg-engine/src/workspace/lock.rs), [store maintenance state](../crates/zg-engine/src/storage/store/mod.rs), [current native limitation](../AGENTS.md), [context API](../crates/zg-engine/src/api/context/options.rs), [model guardrails](../crates/zg-engine/src/models/AGENTS.md), [daemon compatibility handling](../crates/zg-daemon/src/lib.rs).

## 7. Documentation, research and engineering infrastructure

| Material | Classification | Consolidation opportunity |
| --- | --- | --- |
| `rust/ARCHITECTURE.md`, `rust/crates/zg-engine/README.md`, workspace README | Current orientation/operational guide, but some plan and lineage text predates the 2026-12-19 merge. | Keep one short current entry point; link focused contracts instead of copying details. Reconcile baseline/branch names after owner target decision. |
| `PLAN.md`, `rust/docs/refactor/*`, `rust/docs/branch-recovery-status.md`, continuation/handoff docs | Engineering plan/checkpoint/current-state records, mixed with historical completion claims. | Choose one active roadmap and one recovery state after comparing to main and live branches. Archive superseded handoffs with links; preserve decisions and receipts. |
| `rust/docs/*2026*.md`, `docs/rag/*`, `docs/release/*` | Dated analysis, benchmark results, ADRs, release qualifications and historical receipts. | Build a small index by track/status; do not flatten or rewrite evidence. Mark superseded claims and link their replacement. |
| `benchmarks/*` | Dataset manifests, preregistration, runners, validators, reports and gold audits; some tracks are frozen. | Keep benchmark code/data/evidence together with explicit version and provenance. Do not mix with product implementation modules. |
| `research/m4-native/*` | Separate native prototype, policies, tests, results and receipts. | Maintain clear non-production status and promotion path; do not duplicate its policy into root docs. |
| `research/legacy-*` | Compatibility and source provenance preservation. | Potential cold archive, after dependency and provenance audit. |
| `.agents`, `.codex`, `.serena`, `.cache`, `.tmp`, `.work`, `.build-tmp`, local `.zvec-grep` | Agent config/memory/index, caches, temporary outputs and local state; not a coherent published docs set. | Define what is intentionally versioned vs machine-local; scrub local artifacts only in an authorized cleanup, never during this discovery. |

A repository consolidation should identify a canonical source for each fact (product architecture, release support, native pin, benchmark policy, active task state) and replace duplicated prose with links. It should preserve frozen benchmark manifests/results and historic receipts exactly. Current root `PLAN.md` contains an older artifact brief and closed refactor status followed by residual work; current main is newer, so its open/closed statements require reconciliation before use as the reset plan.

## 8. Outstanding work outside baseline main

### 8.1 Git inventory (verified)

- Main branch/worktree: `main` at baseline `05ca527…`, clean; `origin/main` is `2041825…`, so local main is ahead by 13 commits. No main working-tree changes were made during discovery.
- Worktree `/home/masis/src/zvec-exp-parse`, branch `exp/parse-20261214`, HEAD `49e692fe67d7fa9dfde0fe3af163b09b295d0b12`, ahead 3 of its configured origin. It has broad uncommitted modifications across CLI, daemon, engine indexing/profiling/observability/MCP and untracked HNSW/FTS reports. Its committed branch delta from the named baseline includes the extraction metrics alignment commit; the worktree content remains distinct from main and must be reviewed before reset integration.
- Worktree `/home/masis/src/zvec-grep-code-parser-20261215`, branch `experiment/code-parser-20261215`, HEAD `4502132f86beec720e1acf5f0476b0ac9d8be84b`, clean status was **not** observed: it has uncommitted Cargo manifest/lock changes, engine code extractor edits/deletions, new `code-facts`, `code-frontend`, `code-unified` crates, golden probe and plan. The diff is a partial decomposition of parser responsibilities. No build was run and no result is asserted.
- Five stashes were listed and left untouched (latest 2026-12-19 15:38 +07; oldest 2026-10-14). `stash@{0}` title is “preserve main untracked files after integration”; it contains 18 untracked paths, including a prior detailed `rust/rust-architecture.html`, seven `.archify/explainer-rust-index-pipeline…` render/receipt artifacts, parser helpers and dated native/indexing notes. That architecture artifact is not on baseline main but is available as preserved background; this report records current baseline and Git-state findings without replacing it. `stash@{1}` is “preserve main worktree before approved integration” and has a broad 152-file Rust/source diff (10,208 insertions / 10,184 deletions in its recorded stat); treat it as preserved unintegrated work, then classify semantic vs formatting-only changes before any cherry-pick. `stash@{2}` and `stash@{3}` each record the same 13-path RAG documentation/storage-zvec delta in their stats; they appear related snapshots, but were not applied or normalized. `stash@{4}` records 20 paths of daemon job/lifecycle, model runtime, read-session, store, watcher and CLI changes (535 insertions / 38 deletions), likely a discrete runtime/concurrency candidate. Titles and parent commits are in `git stash list` / `git show -s`; all are recovery inputs, not authorization.

### 8.2 Integration disposition needed

Before a structural reset, create an owner-reviewed inventory linking each worktree/stash change to: intended behavior, relevant issue/decision, source/test evidence already present, overlap with main, whether superseded, and recovery/provenance requirements. Then decide commit/rebase/cherry-pick/archive/drop individually. Do not reset or clean worktrees/stashes as part of architecture approval. Existing root worktree policy says keep at most two local worktrees, but three are currently present; treat this as an observed hygiene discrepancy, not permission to remove one.

## 9. Proposed TO-BE direction (owner decisions required)

### 9.1 Direction

1. **Establish a canonical production/release map first.** Name supported Rust binary/library, npm package, source-of-truth modules, release matrices and native SDK provenance. Resolve whether TypeScript remains supported. This decides whether root layout consolidation is product migration or housekeeping.
2. **Preserve a modular monolith for the engine by default.** Keep typed public engine API and private domain/pipeline/storage/model implementations. Use internal boundaries to make state ownership visible; split crates only for independently useful API, dependency/build isolation, or genuinely independent ownership with measured benefits.
3. **Stabilize the transport seam.** Introduce transport-owned DTO/adapters only after the owner chooses wire compatibility policy. Protocol should not accidentally inherit API type evolution. Keep MCP presentation reuse intentional and narrow; if extraction is worthwhile, first show duplicated behavior and consumers.
4. **Make persistence and lifecycle contracts first-class architecture docs.** One concise state/lock/publication diagram and one decision table should link to implementation/failure tests. Keep code as source of truth for exact behavior; don't duplicate implementation prose across multiple handoffs.
5. **Separate current production, optional capabilities, research and archived evidence in repository navigation.** Preserve M4 and old runtime artifacts in place during reset planning; promotion/retirement needs explicit provenance and consumer decisions.
6. **Use staged cleanup driven by traceable findings.** Start with repository/package ownership map and outstanding-work reconciliation; then resolve transport type coupling; then evaluate small engine responsibility seams and duplicated state candidates. Do not combine code moves with storage format, native optimization or product semantics changes.

### 9.2 Owner decisions

- Is Rust the sole supported product implementation, or does npm TypeScript remain supported through a transition? Which packages and API consumers are contractual?
- What daemon/MCP protocol compatibility window and wire DTO policy should the reset guarantee?
- Are graph extraction/storage capabilities active roadmap, optional release features, or retirement candidates?
- Is the dirty parser decomposition intended for integration? What observable parser output/range parity and dependency policy qualify it?
- Which dirty native HNSW/FTS and runtime changes are still candidates versus superseded evidence? Which benchmark receipts/policies are canonical?
- What is the desired branch/worktree/stash recovery policy for the current 3 worktrees and 5 stashes?
- Should preservation archives remain in this repository, move to immutable external storage, or remain indefinitely? Any move needs provenance/hash checks and explicit location ownership.

## 10. Discovery completion boundary

This report completes the requested discovery at the stated baseline. No implementation, structural move, stash/worktree mutation, SDK build, or benchmark was performed. The next action is owner review of the decisions in §9.2; structural refactor should wait for that target decision.
