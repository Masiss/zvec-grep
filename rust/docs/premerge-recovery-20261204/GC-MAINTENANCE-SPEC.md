# GC maintenance spec (decisions 2026-12-05)

Agreed direction:

1. **A** — native read-only plan API; the engine decides.
2. **Dynamic `N_target`** per collection.
3. **Flush every write pass** for every collection that is *actually* dirty.
4. **One maintenance action globally** at a time.

This file is the implementation contract. It replaces the empty
`optimize.pending` marker and the separate `gc.cursor`.

## 1. Model

Per collection (fragments, entities, files, directories):

- `writing_docs`: docs in the current writing segment.
- `segments[]`: persisted segments with `phys_docs`, `live_docs`,
  `vector_indexed`, `fts_indexed`.
- `total_live`, `total_phys`.
- `g_i = 1 - live_i / phys_i`.
- `eff_i = g_i / ((1 - g_i) * (1 + f))`, `f = 0.30`.

## 2. Action selection

Flush is not an "action" in the exclusive sense: it runs per collection,
every write pass, before the one exclusive action.

```
for each dirty collection: flush()

action = none
if writing_docs >= cap:                  action = SEAL
elif any segment has no vector index:    action = BUILD_INDEXES
elif exists eligible segment:            action = EVACUATE(best eff, budget)
elif segment_count > target:             action = CONSOLIDATE(smallest, budget)
```

Eligible = `g >= 0.40 && eff >= 0.50`. At most one `action` per pass,
globally. `SEAL` is chosen in fixed order (fragments first) and outranks
everything; the other actions rotate through the persisted cursor so a busy
collection cannot starve the rest. Priority for logging: `SEAL` > `BUILD_INDEXES`
> `EVACUATE` > `CONSOLIDATE`.

`BUILD_INDEXES` runs `optimize` with `build_indexes_only_`: it must **not**
seal the writing segment, otherwise every CLI pass (open/write/close) adds a
segment. This was the observed failure mode of the first implementation.

## 3. Dynamic target

```
base   = max(1, ceil(total_live / cap))
target = base + max(2, ceil(base / 4))
target = clamp(target, 2, 64)
```

Rationale: never plan fewer segments than the data needs at cap; 25 % slack
(min 2) absorbs writes; hard cap 64 prevents pathological fan-out. Recomputed
on every plan, so it follows growth and shrinkage.

## 4. Dirty tracking

No more `DIRTY_ALL` on every edit. Bits are set by what the operation touched:

| Operation | Bits |
|---|---|
| file content change | `FILES | ENTITIES | FRAGMENTS` |
| file add / remove | `FILES | ENTITIES | FRAGMENTS | DIRECTORIES` |
| directory add / remove | `DIRECTORIES` |

`maintain()` flushes exactly the bits set; it does not flush clean
collections.

## 5. Write pass flow

```
index pass:
  scan + diff + embed + commit rows          (existing)
  for each dirty collection: flush()          (cheap, no seal)
  if try_acquire(global maintenance lease):
      plans = plan(dirty collections)         (read-only native)
      action = select(plans)                  (section 2)
      if action: apply(action)                (gate write)
      update marker; release
  else:
      leave marker (another process/workspace is maintaining)
```

The lease is `try_lock`: a busy lease never blocks the index pass.

## 6. Native API

```c
typedef struct {
  uint64_t segment_id;
  uint64_t phys_docs;
  uint64_t live_docs;
  int      vector_indexed;
  int      fts_indexed;
} zvec_maint_segment;

typedef struct {
  uint64_t writing_docs;
  uint64_t total_live;
  uint64_t total_phys;
  size_t   segment_count;
  zvec_maint_segment *segments;
} zvec_maint_plan;

int  zvec_collection_maintenance_plan(zvec_collection_t *c,
                                      zvec_maint_plan *out);   // read-only
void zvec_maint_plan_free(zvec_maint_plan *plan);

typedef enum { ZVEC_MAINT_SEAL, ZVEC_MAINT_EVACUATE,
               ZVEC_MAINT_CONSOLIDATE } zvec_maint_action;

int zvec_collection_maintenance_apply(zvec_collection_t *c,
                                      zvec_maint_action action,
                                      const uint64_t *segment_ids,
                                      size_t segment_id_count,
                                      uint64_t budget_docs);
```

`plan` must not seal, merge, or mutate the manifest. It reads the same
segment metadata the GC planner already uses.

## 7. Marker

`index/maintenance.json` (atomic write, temp + rename):

```json
{ "version": 1, "cursor": 2, "last_flush": "...", "last_action": "..." }
```

Advisory only: the truth is native WAL + segment metadata. A missing, stale,
or corrupt marker only costs one recomputation, never data.

Migration: read `optimize.pending` / `gc.cursor` if present, then ignore them;
delete only after the first successful plan.

## 8. Concurrency and guards

- Native action: concurrency 1, nice 10, budget 65 536 docs.
- Global lease: in-process `Mutex` + cross-process `flock` on
  `${XDG_CACHE_HOME}/zvec-grep/maintenance.lock` (try_lock, defer on busy).
- Gate: native action holds the maintenance write gate; `list_*` wait,
  searches and writes proceed (native phase 2).
- Guard: available RAM < 1 GB or disk < 6 GB → defer, keep marker.

## 9. Acceptance tests

1. 20 passes, one-file edits: `segment_count` constant, no `SEAL`.
2. Writing segment at cap: exactly one `SEAL`, count +1.
3. Garbage ≥ 40 %: one `EVACUATE`, reclaim > 0, target unchanged.
4. Clean fan-out above target: one `CONSOLIDATE`, count → target.
5. Crash after action before marker: reopen recomputes, no lost debt.
6. Two workspaces: at most one maintenance action in the log at any time.
7. Queries: search succeeds during the action; `list_*` waits only for the
   native call.

## 10. Native WAL regression found during phase 3 (resolved)

The rebuilt research library makes the three `read_session::tests::wal_recovery`
tests fail: an interrupted incremental write no longer leaves a pending WAL.
The **pre-plan engine** (`aaaf3581`, built in a separate worktree) fails the
same test with the new library, while the old `lib/zvec-081` passed; the
engine changes are therefore not the cause. The research tree has pre-existing
uncommitted changes in `memory_forward_store`, `segment_helper`, `rocksdb_context`
and `wal_file.h`; one of them consumes the WAL earlier. This is tracked
separately from the maintenance planner.

Resolved on 2026-12-05 by porting the v0.8.1 WAL recovery changes
(`SegmentImpl::recover`, `WalOptions.read_only`, `LocalWalFile` read-only mode);
see `receipts/wal-recovery-native-port-20261205.txt`.

## 11. Phases

1. Plan API + Rust binding + engine logging (no behavior change).
2. Precise dirty bits + flush-all-dirty + global lease.
3. `SEAL` / `EVACUATE` / `CONSOLIDATE` apply paths + dynamic target.
4. Tests and one Ricons measurement with a full 65 k segment.

## 14. Daemon lane (implemented 2026-12-05)

Idle workspaces that stop receiving passes never settle their debt. The daemon
now closes that gap without a user-facing `--maintain` flag:

- The resident `WorkspaceRuntimeManager` lifecycle loop already ticks every
  minute; each tick also calls `settle_idle_maintenance()`.
- For every resident workspace it skips roots with an active index job
  (`scheduler.has_active_root`). A workspace whose
  `.zvec-grep/index/optimize.pending` marker is at least **10 minutes** old is
  settled.
- Settlement calls `ZvecGrep::maintain(root)` →
  `WorkspaceIndexService::maintain`: acquire the workspace lock (2 s wait),
  open the index read-write with the stored schema's embeddings,
  `finalize_writes()` (flush all dirty collections plus at most one global
  action), then `close()` (verify + trust record). No scan, model load or
  embedding.
- Failure is logged at debug level and retried on the next tick; the global
  lease in the engine still guarantees one action at a time.

Coverage: the marker-age unit test (old marker settles, fresh/missing does
not); workspace runtime suite **57 passed** (includes the new test). The
end-to-end daemon→settle path is not yet exercised by an integration test.


## 15. Configuration and Ricons evidence (2026-12-05)

Thresholds are read from the environment (defaults in parentheses):
`ZVEC_GREP_GC_MIN_GARBAGE` (0.40), `ZVEC_GREP_GC_MIN_EFFICIENCY` (0.50),
`ZVEC_GREP_GC_BUDGET_DOCS` (segment cap), and the daemon quiet period
`ZVEC_GREP_DAEMON_MAINTENANCE_QUIET_SECS` (600). Invalid values fall back.

One real cycle on the Ricons index (5.4 GB) selected seg 24 at
g=0.517/efficiency 1.07, compacted 30,408 live docs, and finished in 9.92 s
with 244 % CPU and 1.78 GB peak RSS (5.4 -> 5.3 GB).

Merge caveat: the code calls four new native symbols absent from the official
0.8.1 library (`nm -D` count 0). Merging into `main` requires upstreaming the
native patch and bumping `zvec-rust`, or making the bindings runtime-optional.
