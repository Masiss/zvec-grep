# Store maintenance state: the transition table

**Scope:** `zg-engine/src/storage/store/mod.rs`, `finalize_writes_detailed` (F9 of
the refactor audit). Table first, representation second, as the plan requires.

## The five facts

| fact | meaning | why it cannot be folded into an enum |
|---|---|---|
| `dirty: u8` | which collections have writes not yet folded into their indexes | genuinely per-collection: options, directories, entities and files are independently dirty |
| `needs_optimize: bool` | the durable `optimize.pending` marker exists | mirrors a file, so it is true *while* a run is in flight |
| `forced_maintenance: bool` | the next run seals everything (fresh build) | true at the same time as `dirty != 0` |
| `optimizing: bool` | a maintenance run holds the exclusive lock | true at the same time as all of the above |
| `write_generation: u64` | bumped by every write | detects writes that arrived during a run |

So the representation change is not "one enum". What *is* decision-shaped is what
a run leaves behind, and that is now `maintenance::settle`.

## Transitions

| # | event | precondition | result |
|---|---|---|---|
| 1 | a write lands | – | its collection's bit set, `write_generation` bumped |
| 2 | a caller requests a forced pass | – | `forced_maintenance = true` |
| 3 | `finalize_writes_detailed` | `optimizing` | nothing: a run is in flight |
| 4 | `finalize_writes_detailed` | `!optimizing` and nothing owed | nothing: no marker, no run |
| 5 | `finalize_writes_detailed` | `!optimizing` and something owed | `needs_optimize = true`, `optimizing = true`, marker written, run starts |
| 6 | run fails | – | `optimizing = false`; the debt is unchanged, the marker stays |
| 7 | run ends | generation unchanged | clear the acted bits, re-OR deferred bits, drop the forced flag unless something was deferred |
| 8 | run ends | generation changed | keep every bit and the forced flag: the run's view is stale |
| 9 | run ends, nothing left owed | – | marker removed, `needs_optimize = false` |
| 10 | run ends, something left owed | – | marker kept, `needs_optimize = true` |

## Invariants

1. `optimizing` is true only between rows 5 and 6/7–10, and only under the
   maintenance write lock.
2. Outside a run, `needs_optimize` and the marker agree: rows 9 and 10 write both
   in the same critical section as the file operation.
3. A run leaves no bit set that it neither acted on nor deferred.
4. `forced_maintenance` survives a run exactly when the run could not settle
   everything (rows 8 and 10) — a fresh build must not be considered complete
   half-way.

## Encoded as tests

`storage::store::maintenance::tests::the_settle_table` walks rows 7–10 plus the
generation-change case, and asserts for every row that `owes_work` equals the debt
that remains, which is what the durable marker mirrors. Two further tests cover
the extremes: a deferred run always owes work, a settled run never does.

Row 6 stays untested at this level because it is an I/O failure path that also
requires the marker file; it is covered by the store's existing corruption tests.
