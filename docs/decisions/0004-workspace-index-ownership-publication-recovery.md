# ADR 0004: Single writer, atomic publication, recoverable workspace index

- Status: Accepted (2026-12-19)
- Scope: workspace persistence, indexing, concurrent access

## Context

Indexing can be triggered by explicit commands, watchers/refresh, daemon jobs, CLI, and MCP. Concurrent writers or partial publication would corrupt or confuse retrieval; crash/cancel recovery must preserve usable state. Indexed search also checks freshness, so indexing and query refresh must share mutation ownership.

## Decision

- Each workspace has one engine-owned mutable writer lease/session across processes and surfaces. Explicit indexing, daemon jobs, and freshness-triggered refresh use this same path; one writer mutates at a time, readers use published snapshots.
- Index generation data is staged and committed in bounded batches, flushed, then published atomically via manifest/generation state. Partial/staging state is invisible to readers.
- The previous complete published generation remains readable until a replacement is safely published. On failure/cancellation/crash, cleanup/quarantine applies only to unreferenced partial state; stale locks require safe non-ownership recovery.
- Format/embedding identity is validated before reuse; incompatible/corrupt state yields explicit rebuild/error, never silent reinterpretation. Sidecar state is auxiliary and reconciled to the published generation.

## Alternatives considered

- Multiple writers with ad-hoc file locks/merge: rejected, conflict/recovery complexity and unsafe partial visibility.
- Direct in-place updates during scan: rejected, readers could observe partial data and failures would corrupt baseline.
- Rebuild every query to avoid writer coordination: rejected, resource/latency cost; explicit policy refresh uses same writer path.

## Consequences / verification

Workspace persistence/recovery and concurrency tests cover fresh/incremental/rebuild, deletion/rename, writer contention, readers during publication, cancellation/crash boundaries, lock/sidecar recovery, and format rejection. Any structural simplification must preserve these semantics and the single owner (see `alignment-plan.md` section C).
