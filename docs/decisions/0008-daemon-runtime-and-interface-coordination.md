# ADR 0008: Daemon owns resident state; interfaces adapt without duplicating semantics

- Status: Accepted (2026-12-19)
- Scope: CLI, MCP, daemon, protocol, installer

## Context

Codex and CLI/agent workflows benefit from persistent watchers, reused runtimes/index sessions, background indexing, and MCP streams. Yet direct CLI/MCP use must not require a daemon, and transports must not reimplement retrieval/indexing. Interfaces accumulated cycles (MCP→CLI) and duplicate state concerns.

## Decision

- The daemon owns resident process state: workspace runtime registry, watchers/dirty revisions, job scheduler/progress/cancellation, idle eviction/shutdown, loopback endpoints, and single-instance/upgrade/lifecycle. Workspace/index mutation and retrieval semantics remain engine-owned.
- CLI is a direct-or-daemon client plus presentation/installer surface; MCP is a schema/session adapter to engine/daemon operations; neither owns workspace index logic. MCP does not depend on CLI implementation.
- `zg-daemon-protocol` defines wire framing/version/error envelopes using public engine types only; MCP schemas are owned independently. Both preserve engine result/authorization/freshness semantics.
- Installer/setup/migration is explicit, idempotent, inspectable, and bounded; it must not implicitly build indexes/load models/start daemons beyond requested behavior, and failures preserve installed functionality.

## Alternatives considered

- Require daemon for all operations: rejected, unnecessary startup state for one-off lexical/indexed calls.
- MCP shells out to CLI: rejected, fragile parsing, duplicate launches, unstructured lifecycle/security.
- Put workspace/job policy in protocol/transport layers: rejected, duplicates engine/daemon ownership and blocks direct path.

## Consequences / verification

Integration tests cover direct/server parity, daemon single-instance/version/restart/idle/job concurrency/cancel, watcher convergence, MCP stdio/HTTP progress/cancel/consent, and installer idempotency/failure recovery. Crate direction forbids MCP→CLI and daemon→CLI; protocol/schema compatibility is version-checked.
