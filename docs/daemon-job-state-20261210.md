# Daemon job state: the transition table

**Scope:** `zg-daemon/src/job_scheduler.rs`, `ScheduledJob` (F8 of the refactor
audit). This is the table the plan requires before any representation change.

## States

| state | terminal | result present | `finished` | `blocked_by` | notes |
|---|---|---|---|---|---|
| `Queued` | no | – | – | maybe | waiting for a lane, or for a superseding watch job to coalesce |
| `Running` | no | – | – | cleared | executor owns the workspace lock |
| `Succeeded` | yes | **yes** | yes | – | `IndexResult` is the completion value |
| `Failed` | yes | no | yes | – | `error: Some(JobError)` |
| `Cancelled` | yes | no | yes | – | `error: Some(JobError)` with `EngineError::CANCELLED` |

`blocked_by` legitimately holds while queued and `result` legitimately holds after
success, so this table does **not** become one enum: those fields are concurrently
true with different states, not alternative representations of one.

## Transitions

| # | event | from | to | writes | observer may conclude |
|---|---|---|---|---|---|
| 1 | `submit` | – | `Queued` | `snapshot` | nothing is promised |
| 2 | `submit` finds a queued job for the root | `Queued` | `Queued` | merges `options`, `pending_changes` | nothing is promised |
| 3 | lane admits | `Queued` | `Running` | `started_at` | still nothing |
| 4 | executor returns `Ok` | `Running` | `Succeeded` | **`result` and `state` together** | the result is present |
| 5 | executor returns `Err` (not cancelled) | `Running` | `Failed` | `state`, `error` | `error` is present, no result |
| 6 | executor returns `Err(cancelled)` | `Running` | `Cancelled` | `state`, `error` | `error` is present, no result |
| 7 | cancel while queued | `Queued` | `Cancelled` | `state`, `error` | no result is promised |
| 8 | watch supersede | `Queued` | `Cancelled` | `state`, `error` | no result is promised |
| 9 | job finishes | any terminal | – | `finished = true`, `completed.notify` | completion is published |

## The invariant

> A terminal `state` that promises a value is never observed without it.

Before this change `result` lived under its own mutex and `state` under the
snapshot's, so transition 4 was two critical sections and a status query could
observe `Succeeded` with `result == None`. `JobView` now holds both, transition 4
is a single critical section, and `mark_finished` debug-asserts the pair.

`finished` stays a separate `AtomicBool` with `Release`/`Acquire` because it is
the handoff to `Notify`, and because reaching a terminal state and publishing
completion are deliberately ordered: the reader waits on `finished` and then reads
one consistent cell.

## Encoded as tests

- `the_transition_table_holds_for_every_published_state` walks rows 1–8 against
  the same cell the writer publishes, asserting that a terminal state carries
  exactly the value its row promises, and that no terminal state is used as a
  source.
- `a_torn_publication_is_rejected` asserts the invariant refuses the exact pair
  the old two-mutex layout could produce.
