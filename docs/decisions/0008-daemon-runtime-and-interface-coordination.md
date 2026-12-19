# ADR 0008: Daemon resident state, cross-process writer admission, and bounded execution

- Status: Accepted (2026-12-19; refined after owner review)
- Scope: CLI, MCP, daemon, protocol, installer, job execution/lifecycle

## Context

Agent workflows benefit from resident watchers/runtimes/index sessions, background jobs, and MCP streams, while direct CLI/MCP must not require a daemon. Interfaces accumulated cycles (MCP→CLI) and policy duplication; daemon scheduling and job state must not be confused with engine cross-process index admission or with all resource locks.

## Decision

- Daemon owns resident runtime registry (workspace watcher/dirty/indexed revisions), scheduler/job state, idle eviction/shutdown, loopback endpoints, MCP session hosting, and single-instance/upgrade lifecycle. Engine owns workspace writer/read admission, index/model/storage state and retrieval semantics; daemon job active state is not a substitute for engine workspace locks.
- Scheduler lanes bound manual/watch concurrency; jobs coalesce/dedupe and publish progress/terminal state consistently (single consistent terminal snapshot; no stale transition derivation). Watcher events are hints reconciled against workspace state/freshness; engine locks remain truth across daemon/direct processes.
- CLI is direct-or-daemon client + renderer/installer surface; MCP is schema/session adapter to engine/daemon operations. MCP does not depend on CLI; shared query/path/schema-independent values move to owning engine/domain contracts (not duplicate DTO/common layer).
- `zg-daemon-protocol` owns wire envelopes/version compatibility with public boundary types; MCP schemas are separately owned. Installer/setup/migration is explicit/idempotent/bounded, does not start index/model/daemon implicitly, and preserves functioning install/user config on failure/skip.
- Preserve execution-model/lock placement and bounded job/runtime state from project knowledge (`docs/execution-model-20261210.md`, `docs/daemon-job-state-20261210.md`, `docs/observability-20261125.md`); do not change blocking/spawn strategy or merge resource locks speculatively.

## Alternatives considered

- Require daemon for all operations: rejected—unnecessary startup/state for direct lexical/indexed calls.
- Let daemon job state act as cross-process writer lock: rejected—direct CLI/other daemon processes bypass it.
- MCP shells out to CLI or depends on CLI helpers: rejected—fragile lifecycle/parsing and hidden coupling.
- Merge daemon job/runtime/read/model locks into engine writer state: rejected—distinct scopes/lifetimes.

## Consequences / verification

Specification in `docs/specifications/subsystems/interfaces-daemon.md`. Tests cover direct/server parity, protocol version/framing, job dedupe/coalescing/cancel/terminal consistency, watcher convergence, runtime idle/shutdown/restart, MCP stdio/HTTP progress/consent, installer idempotence/failure recovery, and cross-process daemon/direct writer contention.
