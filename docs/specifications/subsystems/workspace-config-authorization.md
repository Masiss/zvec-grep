# Subsystem: Workspace, Configuration, Authorization

Sources of truth: [`PRODUCT.md`](../../../PRODUCT.md), [`ARCHITECTURE.md`](../../../ARCHITECTURE.md), [`ENGINEERING.md`](../../../ENGINEERING.md). Current implementation: `zg-engine` workspace/domain/config/authorization modules, with workspace root resolution also consumed by CLI/daemon/MCP callers.

## Purpose

Identify the correct workspace and user environment, resolve effective configuration, and enforce explicit authorization before workspace mutation or remote-capable model/embedding operations.

## Responsibilities

- Resolve explicit roots and discover workspaces by nearest ancestor containing workspace state (manifest/pending build record), normalizing/canonicalizing paths for identity and display without leaking host-specific assumptions into persisted identity.
- Define the workspace state layout under `.zvec-grep` (published index, staging/temp, manifest, sidecar, locks/leases) and user-level locations (configuration, daemon state, authorization grants, model cache, logs).
- Merge configuration defaults, user/workspace configuration, environment overrides, and request options under deterministic precedence; validate values and report actionable errors.
- Determine effective scan rules, ignore/include/exclude behavior, model/embedding configuration, resource limits, and server/client settings for an operation.
- Manage remote embedding/provider authorization: resolve local vs remote capability, check/record/revoke grants scoped to destination/workspace, and keep credential handling separate from query content.
- Classify stale/corrupt/missing workspace state as typed conditions; expose metadata needed by CLI/daemon/MCP (workspace root, index state, compatibility).

## Non-responsibilities

- Does not execute index writes, retrieval, extraction, or model inference; consumes/produces configuration and authorization decisions for those owners.
- Does not own daemon lifetime/job scheduling or MCP schemas.
- Does not embed terminal rendering, HTTP routing, or CLI argument parsing.
- Does not automatically grant remote access or infer permission from an index/search call.

## Dependencies and ownership

- Upstream: filesystem, environment variables, process working directory, user home resolution, platform path conventions.
- Downstream consumers: indexing/query/model services and interface surfaces.
- Owns: effective-config resolution and authorization decision logic; workspace identity/root helper contracts; state-location ownership agreements.
- Must not depend on CLI/daemon/MCP modules. Interface crates may call public resolution/authorization helpers before constructing `ZvecGrep`, but policy evaluation stays in engine-owned code.

## Data flow and algorithms

1. Resolve starting root (explicit option, request root, or current working directory). Discover nearest workspace boundary; distinguish explicit non-workspace directories where the operation requires a workspace.
2. Load defaults, user config, workspace config, and request overrides in precedence order. Validate types/ranges/unknown keys according to the config schema. Resolve derived values (effective scan rules, model reference, logging level) once per operation.
3. Determine capability requirements (local-only, semantic model kind, remote embedding). Check persistent grants + request consent metadata + credential availability. Authorization decisions return typed allowed/denied/needs-interaction results without performing the remote call.
4. Acquire workspace/state paths for the operation; coordinate mutations through the indexing/storage writer-session contract.
5. On grant/revoke, update authorization store atomically under its own lock and return a stable decision view for subsequent requests.

## Invariants

- Precedence is deterministic and documented; an absent optional value falls back according to the schema, not because a caller silently omits validation.
- Workspace identity is rooted in the canonical workspace path plus persisted metadata; unrelated workspaces with the same directory name never collide under user state.
- Persisted state/layout changes are versioned or rejected; missing/corrupt metadata never silently masquerades as a different workspace.
- Secret values are never logged, included in error strings, persisted in URLs, or copied into index/query records. Authorization checks happen before network/model work begins.
- Config resolution and authorization checks are side-effect free except for explicit grant/revoke/migration operations.
- Moving a workspace requires moving source plus `.zvec-grep`; relocation of only `.zvec-grep` is unsupported and must not be "repaired" by guessing.

## Failure semantics

- Invalid option/config value → typed invalid-argument/configuration error with path/key context; no partial mutation.
- Missing workspace where required → actionable workspace-not-found; direct lexical mode may use an explicit file/directory scope without claiming indexed workspace state.
- Unsupported/incompatible persisted metadata → typed stale/unsupported-format condition with rebuild/recovery guidance where applicable.
- Permission/IO error → preserve cause; do not silently treat unreadable config/state as empty.
- Authorization denied/expired/missing credential/provider capability → typed authorization/capability error before remote work; grant store write failures leave prior state intact.

## Verification requirements

- Unit tests for precedence, missing/invalid fields, defaults, env overrides, path/root selection, and secret redaction.
- Integration tests with temporary workspace trees and user-state roots: workspace discovery, relocation semantics, grant/revoke persistence, cross-process locking, concurrent readers/writers of config/auth state.
- Permission/IO failure tests (unreadable file, malformed JSON/TOML, stale lock) and migration/compatibility tests for persisted schemas.
- Interface tests confirming CLI/MCP/daemon all resolve the same workspace/config/authorization decision for equivalent inputs.
