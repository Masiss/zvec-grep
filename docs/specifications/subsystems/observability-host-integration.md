# Subsystem: Observability and Host Integration

Sources of truth: [`PRODUCT.md`](../../../PRODUCT.md), [`ARCHITECTURE.md`](../../../ARCHITECTURE.md), [`ENGINEERING.md`](../../../ENGINEERING.md). Current implementation: `zg-observability` and `zg-host-native` leaf crates, consumed by engine/daemon/surfaces.

## Purpose

Provide shared secret-safe logging/sanitization primitives and host-native filesystem/process integration primitives that other components can use without depending on engine policy or duplicating unsafe/formatting logic.

## Responsibilities

- `zg-observability`: redact/sanitize secrets and sensitive fields, format shared log records/targets consistently, and expose safe primitives for diagnostics without embedding product policy.
- `zg-host-native`: host filesystem scanning/watching and process/native integration primitives needed by indexing/daemon/watchers, with explicit resource lifetime and error mapping.
- Provide foundational behavior reused by engine, daemon, CLI, and MCP so redaction, path handling, and host event primitives do not fragment across surfaces.

## Non-responsibilities

- Does not own workspace discovery/config/authorization policy, index state/publication, search/ranking, model selection, daemon scheduling, or job state.
- Does not define transport schemas or CLI rendering decisions; callers choose messages/fields using these primitives.
- Does not perform unbounded background work on behalf of callers; owners pass lifecycle/cancellation/limits.
- Must not depend on `zg-engine` or any surface crate (leaf dependency direction).

## Dependencies and ownership

- Leaf crates depend only on OS/runtime support libraries (e.g., Tokio/utilities), never on engine or CLI/daemon/MCP.
- Engine/daemon own when/how watcher primitives are instantiated, debounced, cancelled, and joined; `zg-host-native` owns low-level event/process mechanics.
- Logging consumers own log destinations/severity config; `zg-observability` owns redaction/sanitization and shared formatting primitives.

## Data flow and algorithms

- **Redaction/log emission:** callers pass structured/text fields through shared sanitization before writing logs/errors; redaction patterns cover configured tokens/credentials/authorization values without leaking raw values on error.
- **Host scan/watch:** caller supplies root/limits/cancellation; host-native translates platform events or filesystem state into bounded observations; daemon watcher/engine indexing coalesces events and reconciles actual workspace state (events are hints, not truth).
- **Process/native host helpers:** caller retains child/process ownership and shutdown policy; primitives report spawn/wait/termination errors and release handles.

## Invariants

- Dependency direction remains leaf-only: no cycles or engine policy imports.
- Secret redaction is centralized and fail-safe: error/log paths do not print raw API keys/tokens/credential-bearing URLs even when sanitization/processing fails.
- Host watcher/file primitives do not follow symlinks out of scope or read unbounded files unless caller policy explicitly requests; callers validate path scope and limits.
- Watcher/process resources have explicit teardown and cannot outlive their owner without deliberate daemon residency.
- Event loss/coalescing never determines correctness; indexing/daemon reconcile against workspace manifest/file state.

## Failure semantics

- Logging/sink failure never crashes the core operation; report through fallback stderr/standard error path without secrets.
- Watcher registration/overflow/backend failure reports an actionable error or degrades to explicit rescan/freshness path; no silent claim of up-to-date state when events were lost.
- Filesystem/process permission/I/O errors preserve cause and map to caller's typed error; partial observations are bounded/cleaned.
- Shutdown/cancel closes watch descriptors/process handles without hanging; failures to join/reap are reported and do not leak indefinitely.

## Verification requirements

- Redaction tests with representative secret formats/tokens/headers/URLs in logs, errors, and nested structures; verify no raw leak on error paths.
- Host watcher/scanner tests for create/modify/delete/rename bursts, overflow/error handling, symlink/boundary rules, cancellation/teardown, and state reconciliation after missed events.
- Process helper tests for spawn/wait/terminate/error cleanup and no orphaned children where supported.
- Concurrency/resource checks for descriptor/thread cleanup and shared logging under contention; callers verify integration behavior with real temporary workspaces.
