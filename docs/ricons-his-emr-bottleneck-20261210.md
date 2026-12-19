# Where the time goes now: Ricons and HIS_EMR

**Date:** 2026-12-10 · **Receipts:** `~/.cache/zvec-grep/co-resident-20261210/`
**Harness:** `rust/crates/zg-engine/tests/runtime_starvation.rs` (`--ignored`, env-gated)

Two questions, both measured rather than inferred: where an index pass spends its
time, and what a query costs while one runs.

> **Status update 2026-12-11:** superseded in part by later measurements — FTS tokenizer is now `code` (not jieba) and the extraction walk threads frame context (ancestor climbs eliminated). Current Ricons e2e: pass 360s, ast_walk 38s, commit 148s, entities unchanged. See `investigation-20261210-embedding-parser-fts-scalar-commit.md` sections 13-15 and `refactor-checkpoint-20261209-night.md` sections 11-12. Numbers below are the Dec-10 receipt record.

## Setup

| | Ricons | HIS_EMR |
|---|---|---|
| source | 8.4 GB | 16.6 GB |
| files | 26,170 | 49,999 |
| indexed files | 26,170 | 13,912 |
| entities | 1,140,020 | 384,433 |
| index | 4.8 GB | 2.4 GB |

HIS_EMR is mostly not source: 13,706 `.dll` (3.4 GB), 3,393 `.dcm` (1.7 GB),
2,541 `.png`, plus 4,582 `.cs`. Only the text is indexed; the rest costs a read
and a skip.

## An index pass, measured alone

HIS_EMR, release build, `--embedding-concurrency 2`, page cache warm, no queries:

| stage | wall | share of the 345 s pass |
|---|---|---|
| `index_commit` | **252.5 s** | **73%** |
| `index_embedding` | 230.5 s | aggregate over 2 workers |
| `index_prepare` | 51.3 s | of which extraction 37.2 s |
| `index_optimize` | 28.4 s | one rotation |
| `index_forced_seal_fragments` | 27.2 s | one seal |
| `index_prepare_read_source` | 7.4 s | **275 s when the page cache is cold** |

Commits: 1,473 native batches for 384,433 rows, i.e. **171 ms per batch of ~9
files / ~261 rows**. `index_commit` runs on the pipeline worker, so it is the
critical path, not something overlapping the embedding workers.

**The write path's bottleneck is the synchronous native commit**, and it is F17's
subject with numbers attached: preparing 37 s and sealing 27 s are small next to
252 s of native batch writes that cannot overlap preparation.

The `read_source` spread (7.4 s warm, 275 s cold ≈ 61 MB/s) is the other half of
the story: the first pass over a tree is I/O-bound on this encrypted volume, and a
re-run is not.

## A query, measured alone

Ricons (4.8 GB, 1.14M entities), warm, idle process, 30 s of repeated identical
queries:

| configuration | queries in 30 s | p50 | p99 |
|---|---|---|---|
| default (`auto_update: true`) | 15 | **1.82 s** | 3.27 s |
| `refresh: Off`, `auto_update: false` | **305** | **39.7 ms** | 54.3 ms |
| default, read-session cache off (plain API/CLI) | 9 | 3.28 s | 5.66 s |

Steady-state search itself is **40 ms**. The first call costs 2.19 s because it
loads the model and warms the segment mappings.

So the read path's bottleneck is **the per-query disk freshness check: ~1.78 s per
query, 45× the search it precedes**. Second is the read-session cache, which only
the daemon enables: turning it off adds another 1.5 s per query.

## Both at once

One index pass of HIS_EMR while one Ricons query loop ran in the same 20-worker
runtime:

| | solo | co-resident | factor |
|---|---|---|---|
| pass | 345.2 s | 715.7 s | 2.07× |
| `read_source` | 7.4 s | 275.3 s | 37× |
| query p50 | 1.82 s | 4.54 s | 2.5× |
| query max | 3.27 s | 15.11 s | 4.6× |
| runtime wake-up lateness p99 | 1.34 ms | 1.34 ms | 1.0× |

Read this carefully: **the tokio runtime is not starved** — wake-up lateness is
1.3 ms in both cases, and the single-worker control shows what starvation would
look like (p99 96 ms, max 4.36 s). The slowdowns are per-operation cost, not
scheduling: queries pay their freshness check while the pass holds the CPU and the
disk, and `read_source` in the co-resident run is the cold-cache figure because the
queries evicted the page cache the warm run had built up.

## What to fix, in order of measured cost

1. **The query path's freshness check (1.78 s/query).** It re-derives freshness by
   touching the source tree on every query. The `Freshness` evidence the indexing
   path now uses (`manifest`, `source`, `storage`, `pending`) exists precisely to
   answer this without a scan; a query needs at most the manifest and a bounded
   mtime probe, not a 26,170-file walk.
2. **Native commit throughput (252 s of 345 s).** Two levers, both already
   plumbed: the batch decision is one function (`flush_batch`, `queue_full` /
   `queue_bound`), and `CommitSink::flush` is one call site, so overlapping or
   enlarging it is a local change. `queue_bound` fired 242 of 1,473 times, so the
   byte axis is not what limits batch size — the row axis is.
3. **Read-session cache off by default (1.5 s/query).** The daemon enables it,
   nothing else does. That is a policy decision, not a defect, but it should be
   deliberate rather than incidental: an API caller that issues more than one query
   pays 1.5 s each time.
4. **Cold-read throughput (61 MB/s).** First-pass cost on a large tree. Not a
   defect in this process; worth knowing before blaming a slow pass.

## Reproducing

```
ZG_MEASURE_INDEX_ROOT=/home/masis/itc/HIS_EMR \
ZG_MEASURE_QUERY_ROOT=/home/masis/itc/Ricons \
ZG_MEASURE_QUERY='pdf export controller' \
ZG_MEASURE_MODEL_CACHE=/home/masis/.cache/zvec-grep/rag-cli-smoke-20261203/model-cache \
ZG_MEASURE_SKIP_QUERY=1   # index only
ZG_MEASURE_SKIP_INDEX=1 ZG_MEASURE_SECONDS=30 ZG_MEASURE_READ_CACHE=1 \
ZG_MEASURE_NO_REFRESH=1   # query only, cache on, freshness off
  cargo test --release -p zg-engine --test runtime_starvation \
    real_workspaces_co_resident -- --ignored --nocapture
```

Single run per configuration; the stage shares are stable because they are CPU and
native work, but the pass's absolute wall time moves with page-cache state as the
table above shows.
