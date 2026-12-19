# ADR 0004: Workspace writer ownership, distinct resources, and path-specific persistence

- Status: Accepted (2026-12-19; refined after owner review)
- Scope: workspace mutation admission, lock/resource ownership, persistence/recovery per path

## Context

Indexing can be triggered by explicit commands, watchers/refresh, daemon jobs, CLI, and MCP. Concurrent mutation/partial visibility must be prevented, but full rebuild and incremental refresh use different publication mechanisms. Multiple distinct resources/locks/leases also exist (workspace layout, write intent/read-cache locks, native handles, read-session cache, model runtime leases, daemon jobs). Merging everything would damage lifetime/visibility/perf guarantees.

## Decision

- One engine-mediated **writer policy owner** coordinates workspace mutation across processes/surfaces via workspace write-intent/workspace/read-cache locks and `WriterSession` registration/borrowing. Indexed-search refresh may borrow the active writer session; retirement waits for borrowers before close/publication. This is serialization/ownership of mutation intent, not merging all resources.
- Preserve distinct owners where scopes differ: workspace identity/layout; writer intent/workspace/read-cache locks; store-state locks; native handles; per-query/generation resident read-session cache leases; model runtime manager/leases/caches; artifact cache locks; config/auth lock/store; daemon runtime/jobs; durable maintenance markers. Only remove/merge state/locks/leases with proven equivalent scope/failure/visibility semantics.
- **Full build/rebuild:** stage under `temp/` with durable build record/staged manifest (rebuild retains active index; P2 staging may admit readers of verified old published generation while holding exclusive writer intent), then reacquire exclusive barrier, swap active→backup/staged→active, atomically replace manifest to commit. Failure before publication discards owned staging and preserves prior active index; crash recovery uses record/manifest/backup checks and fails closed on ambiguity.
- **Incremental refresh:** holds exclusive admission and mutates active native storage in place in bounded batches; closes/flushes before manifest update. It is not a staged copy-on-write generation and provides no full rollback on partial failure; native WAL recovery and later freshness refresh converge state.
- **Maintenance:** exclusive workspace admission without scan/model work; fragment optimize outside store-state lock, scalar/directory/entity/file finalization in implemented lock scope, durable `optimize.pending`/generation guards; blocked outside-lock scalar M3-B path not re-enabled.
- Readers observe a validated published generation while admitted; cache handles close before residency lock release; writer barriers drain readers/cache before incompatible mutation/swap. Locks are persistent OS advisory paths; no age-based stale lock deletion.

## Alternatives considered

- Multiple writers/merge/partial visibility: rejected—corruption/race complexity.
- Treat incremental mutation as copy-on-write generation/rollback: rejected—not implemented semantics; adds cost/state without owner decision.
- Merge all locks/leases into one writer object for simplicity: rejected—confuses workspace admission with reader/model/artifact/job/diagnostic lifetimes and risks deadlocks/lifecycle bugs.

## Consequences / verification

Contracts are in `ARCHITECTURE.md` sections 4–6 and `docs/specifications/subsystems/indexing-storage.md`. Tests cover build/publication/recovery cases, incremental partial state + WAL/convergence, reader visibility/cache retirement/P2 staging, maintenance markers/locks, concurrency/cross-process contention, and resource behavior. Any later consolidation must retain these path-specific guarantees.
