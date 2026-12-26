# Subsystem: CLI, MCP, Daemon, and Installer Surfaces

Sources of truth: [`PRODUCT.md`](../../../PRODUCT.md), [`ARCHITECTURE.md`](../../../ARCHITECTURE.md), [`ENGINEERING.md`](../../../ENGINEERING.md). Current implementation: `zg`, `zg-cli`, `zg-daemon`, `zg-daemon-protocol`, `zg-transport-mcp`, `zg-observability`, and installer/setup modules.

## Purpose

Expose the engine's typed operations through user and agent interfaces while centralizing resident process state, background jobs, watchers, and MCP lifecycle without duplicating retrieval/index logic.

## Responsibilities

### CLI (`zg-cli` + thin `zg` binary)
- Parse arguments/environment into typed requests; select direct engine execution vs resident daemon mode.
- Render human or JSON/machine output using shared evidence/result shapes; preserve exit-code and stream contracts.
- Provide installer/setup and MCP client configuration migration as explicitly initiated commands; report checks/results without silently starting daemon or loading models.
- Keep terminal prompts/elicitation interactions at the surface; pass explicit decision metadata to engine/daemon.

### MCP transport (`zg-transport-mcp`)
- Define stable MCP tool schemas and map calls to typed engine or daemon-protocol requests.
- Host stdio and streamable HTTP session plumbing, progress notifications, cancellation propagation, elicitation/consent interactions, and toolset filtering according to configuration.
- Preserve workspace/evidence/error semantics from the engine; no shell-out to `zg` CLI commands or direct filesystem/index access.

### Daemon (`zg-daemon` + `zg-daemon-protocol`)
- Serve authenticated loopback HTTP/MCP endpoints and protocol requests; negotiate protocol compatibility and reject unsupported clients cleanly.
- Own the workspace runtime registry: per-workspace runtime handles, dirty/indexed revision tracking, watcher registration/debounce state, idle eviction, and shutdown coordination.
- Own job scheduler/queue: serialize or deduplicate indexing work per workspace, expose queued/running/terminal state and phase/progress, propagate cancellation, and bound queue/workers.
- Bridge MCP sessions to engine/daemon operations; preserve client progress/cancel/elicitation interactions without storing persistent index state in the transport layer.
- Manage daemon single-instance ownership, startup/upgrade handshake, health/status, shutdown, and state files.

### Installer/boundary utilities
- Install/update local launchers/packages and configure supported agent MCP clients using idempotent, inspectable operations with documented opt-outs.
- Detect/avoid ambiguous or unsafe user contexts instead of guessing; automatic migrations are bounded and failures preserve the already-installed package/runtime.

## Non-responsibilities

- Does not implement retrieval ranking, indexing, extraction, model selection, or storage format.
- Does not own workspace index mutation; daemon jobs and CLI/MCP refresh requests call engine writer-session operations.
- Does not make authorization policy decisions beyond collecting/passing explicit user consent; engine evaluates and records authorization.
- Does not expose engine internals or open storage directly from renderers/transports.
- Does not introduce a generic DTO/registry/command-bus framework to connect in-process operations.

## Dependencies and ownership

- Allowed dependencies follow [`ARCHITECTURE.md`](../../../ARCHITECTURE.md): CLI → engine/protocol/observability; daemon → engine/protocol/MCP/host-native/observability; MCP → engine/protocol/observability. MCP never depends on CLI; shared path display, managed-rg parsing, FTS-only policy and canonical context/search result formatting are engine-owned (`api::paths`, `api::context::rg_args`, `api::context::use_fts_only`, `presentation`), while interface parsing, help/errors and terminal color/lifecycle stay with each surface.
- Owned state: CLI request-local resources; daemon runtime registry/scheduler/watcher/connection state; MCP connection/session state; installer package/client config outputs. Persistent workspace data remains engine-owned.
- Protocol crate owns wire framing/types/serialization and compatibility checks; it may use public engine request/result types but not daemon internals. MCP schemas belong to MCP crate; daemon protocol remains independent of MCP schema evolution.

## Data flow and algorithms

### Direct and server CLI requests
1. Parse CLI args/env/config root; resolve workspace/auth/config through engine helpers where needed.
2. Direct mode constructs engine `ZvecGrep` and invokes typed method; output renders result/error.
3. Server mode discovers/connects to daemon (starting or upgrading only per documented user-visible mode), sends typed protocol request, streams progress/events if applicable, maps reply/error to output. Cancellation closes/cancels the corresponding job.

### Daemon runtime/job flow
1. Listener authenticates/origin-checks request and validates protocol version/body.
2. Resolve workspace root/config; get or create runtime entry under registry lock (bounded, with idle TTL).
3. Watch events mark dirty revision and schedule/debounce refresh; manual/explicit indexing resolves scheduler policy (manual priority, per-workspace serialization, dedupe).
4. Scheduler starts engine indexing/query operation with cancellation token; updates job phase/progress atomically; publishes terminal state/result/error.
5. Idle/evicted runtime cancels/joins owned tasks, releases engines/watchers/model leases/index sessions, and removes registry state; shutdown drains within bounded time and persists only durable files.

### MCP flow
1. Session negotiates protocol/toolset and maps tool arguments to engine/daemon request types.
2. Engine/daemon executes and returns typed result; transport converts to tool content/structured result preserving paths/ranges/freshness/gaps/errors.
3. Progress/cancellation/consent tokens are forwarded through the call scope; disconnect cancels or detaches per contract with cleanup.

### Installer/setup flow
1. Probe environment/package/client targets; plan idempotent actions.
2. Apply only explicit/documented changes; back up/replace launcher/config atomically with restrictive permissions where required.
3. Run optional bounded migration with timeout; on failure retain functioning package install and emit actionable log (no half-upgraded launch state). Resolve MCP config conflicts predictably and report manual steps.

## Invariants

- **Single semantics:** CLI/MCP/daemon results/errors preserve engine contracts; no transport-specific ranking/index behavior.
- **No cyclic ownership:** MCP must not depend on CLI; daemon does not call CLI; CLI direct path does not require daemon; engine never imports surfaces.
- **Resident safety:** one active daemon instance per user state location; per-workspace index mutation serialized; reads safe during refresh; idle eviction/shutdown releases resources deterministically.
- **Bounded resident state:** watcher debounce/queue, job queue/progress history, sessions, and runtimes have explicit limits/cleanup; unrelated workspaces do not block each other on long I/O.
- **Transport isolation:** wire/schema changes are versioned/compatible within policy; malformed/unauthorized requests fail before workspace/model work.
- **Installer non-interference:** installation/migration does not start model downloads, index builds, or daemon processes beyond explicitly requested behavior; user config changes are idempotent/inspectable; ambiguous environments are skipped/reported.
- **Observability:** daemon/CLI/MCP errors keep typed category; logs redact secrets and avoid dumping source content by default.

## Failure semantics

- Bad CLI args / malformed protocol / invalid MCP tool input → typed invalid-input response or documented exit code before opening storage/models.
- Daemon unavailable/version mismatch → actionable client error/upgrade path; no silent fallback to a different workspace or stale daemon protocol.
- Workspace busy/job conflict → typed busy/queued/cancelled state per contract; no concurrent mutation.
- Job failure/cancellation → terminal job state with error/cancel reason. A failed full build/rebuild before publication keeps the previous generation; an interrupted incremental pass may leave partial native/WAL state and has no rollback guarantee. Recovery failures remain errors/status, and a later successful refresh converges incremental state; runtime remains usable unless poisoned.
- Client disconnect/shutdown → cancel unowned work, release session/runtime resources, keep persisted state consistent.
- Installer migration failure → leave existing package/runtime usable, report details; never delete unrelated agent configuration.

## Design constraints and preserved simplifications

- Engine writer admission remains cross-process source of truth; daemon scheduler lanes/dedupe/watcher coalescing reduce duplicate work but do not replace workspace locks or create a second writer authority. One active daemon instance per user state location coordinates daemon processes; direct CLI/MCP still compete through engine locks.
- Preserve scheduler/execution-model placement constraints rather than moving blocking work/spawning based on intuition; project knowledge [`docs/execution-model-20261210.md`](../../../docs/execution-model-20261210.md) and [`docs/daemon-job-state-20261210.md`](../../../docs/daemon-job-state-20261210.md). Terminal job state/progress/result must be published consistently, never derived from stale transition fields.
- Do not merge distinct job/runtime/workspace/model locks or remove watcher decision/event coalescing/borrow sessions unless equivalence is proven. MCP/daemon/CLI remain adapters; shared query/path/config rules and canonical plain-text search-result format live in engine ownership instead of new DTO/common layers, while surface-only parsing, help/errors, terminal lifecycle and color resolution remain in their adapter.
- Keep installer/setup migrations bounded/idempotent and independent from daemon/model/index startup; preserve user config on failure/opt-out and avoid destructive launcher rewrites.

## Verification requirements

- CLI parsing/output/exit-code tests for direct/server parity, machine-readable schemas, cancellation/progress, and error mappings.
- Protocol compatibility/framing/error tests and daemon integration tests for startup/single-instance/version negotiation, concurrent workspaces, job dedupe/cancel, watcher debounce/convergence, idle eviction, clean shutdown/restart.
- MCP schema/call path tests for stdio/HTTP sessions, progress/cancel/elicitation, workspace/error parity, toolset filtering, and no CLI dependency in production code/dependency graph.
- Installer/setup tests for idempotent launcher/config writes, opt-outs, ambiguous homes/skip conditions, timeout/failure rollback preserving package install, and client config conflict reporting.
- Security tests for origin/token checks, path/scope validation, secret redaction in logs/errors, and unauthorized request rejection.
- Performance/resource checks for daemon startup/idle footprint/runtime reuse/queue behavior when affected.
