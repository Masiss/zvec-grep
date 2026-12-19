# Execution model: measurement and decision (Phase 8, F17)

**Question from the audit:** CPU-bound preparation and synchronous native IO run
on tokio worker threads. Does that starve co-resident work, and is it worth
changing?

**Decision: not on this evidence, and not yet.** Below is what the measurement
does and does not show, the one experiment that would settle it, and the change
that would follow if it does.

## What the runtime looks like

- `zg/src/main.rs:151` builds `Builder::new_multi_thread().enable_all()`, i.e. one
  worker per core (8 here), no explicit worker count.
- Inside one index pass, exactly one `spawn_blocking` exists:
  `classify_files` (`pipeline.rs:3092`). Everything else — decode, tree-sitter
  extraction, chunking, SHA-256 fingerprints, entity binding — runs inline in the
  `async fn`, and every `IndexStorage` call (`bulk_ingest_files`, `replace_file`,
  `finalize_writes_detailed`, the seals and index builds) is a synchronous native
  call made directly from that task.

## Measured on Ricons (`ricons-measurement-20261210`)

| stage | wall | note |
|---|---|---|
| `index_prepare` | 178 s | 26,170 files → 6.8 ms/file, all inline on a worker |
| ├ `index_prepare_extract` | 143 s | of which code parse 63 s and AST walk 68 s |
| ├ `index_prepare_fingerprint` | 5.6 s | 1,265,889 SHA-256 fingerprints |
| `index_embedding` | 594 s | aggregate across 2 workers, 1,265,889 requests |
| `index_commit` | 489 s | aggregate, synchronous native micro-batches |
| `index_forced_seal_fragments` | 61.5 s | single-threaded native, blocks its worker |
| `index_optimize` | 65 s | rotation, when a pass owes it |

Whole-pass CPU was **275%** of one core on an 8-core host, with
`--embedding-concurrency 2`.

## What that means

1. **A single index pass is embedding-bound, not worker-starved.** The pass uses
   2.75 cores of 8. Preparation and native commits overlap the embedding workers
   and do not lengthen the pass; the pipeline's own accounting shows ingest is
   ~600 s while embedding work alone is 594 s aggregate over two workers (~297 s
   each).
2. **The risk is therefore not throughput, it is latency for co-resident work.**
   Inside the daemon, `SchedulerConfig::concurrency` can run two index jobs while
   MCP queries are served. Two jobs holding two workers in 6.8 ms prepare slices
   and 60 s native seal calls is the case where a query waits.
3. **One pass already proves the mechanism has no effect at concurrency 1.** So
   changing the execution strategy cannot be justified from the Ricons numbers,
   and the audit was right to require measurement first.

## The experiment that would decide it

Start the daemon, submit two index jobs for two separate workspaces, and while
both run, issue MCP queries against a third indexed workspace, recording p50/p99
latency and whether any query exceeds one second. Compare against the same
queries with no index job running.

- If p99 stays flat, the execution model is fine and F17 closes as "no defect".
- If p99 jumps, the fix is narrow and ordered by cost: wrap
  `fragments.seal_all()` / `build_indexes()` and `finalize_writes_detailed` in
  `spawn_blocking` first (60 s and 65 s single-threaded spans, `Arc` data, no
  shared mutable state), then `prepare_candidate`, which needs `&mut RunState` and
  is the expensive one to move.

This experiment was **not** run in this slice: it needs a daemon lifecycle, three
indexed workspaces and a query client driving it, which is a session of its own.
Recording it here, with the thresholds above, is the resumption point.

## What is already true and stays true

- `CommitSink` decides the write path once, so any wrap of the native call has one
  place to land (`pipeline.rs`, `CommitSink::flush`).
- `Budget` bounds the resident payload, so `spawn_blocking`'s own clone/move
  copies are accounted against a known ceiling rather than guessed.
