# 0115 — Vector open/search/fetch attribution (2026-12-25)

## Scope and verification

This is a diagnostic-only native trace; it does not change query behavior when
`ZVEC_NATIVE_VECTOR_TRACE_FILE` is unset. Round38 was built against the 0112–
0115 patch stack (Docker retry exit 0; SDK SHA-256 is recorded in the receipt).
`native/verify.sh` passed. The focused canonical query used the verified Round38
SDK, refresh and indexing were off, and the canonical index/cache were not
modified. Nine of nine queries returned positive hits (max 10); first-result
SHA-256 matched the established parity value
`f45455b370e196109f77ea5ce68d427a371fb0c9a6b5fa8f1c197742ef50b9ec`.

Receipt: `receipts/0115-vector-open-search-timing-20261225/`, especially
`round38-vector-only-cache-off-cache-off/`.

## Observations

The vector-only native trace contains 20 distinct Proxima index files. Every
file was opened and searched once in each of the nine measured query calls
(180 opens and 180 searches). Their aggregate file size is 403.8 MiB; this is a
mapping footprint, not a physical-read or resident-byte measurement.

For the eight repeated (non-first) calls:

| Event | Per-event p50 / p90 | Concurrent event span, median (range) |
|---|---:|---:|
| `vector_index_open` (20 per call) | 64.1 / 117.8 ms | 159.4 ms (139.9–185.5 ms) |
| `vector_index_search` (20 per call) | 5.5 / 15.2 ms | 129.7 ms (102.2–160.7 ms) |
| `vector_recall_fetch` (11 per call) | 17.3 / 38.0 ms | 130.1 ms (94.7–165.9 ms) |

The event spans overlap across segment workers; do not add them as if they were
serial stages. End-to-end repeated query latency was 270.5–294.6 ms (median
280.6 ms) in this single trace run. The first query took 1.392 s and includes
cold-start effects. These numbers are attribution evidence, not a controlled
latency comparison.

Each of the 11 per-segment recall nodes searched with `topk=200`, then fetched
200 rows across five selected columns. That is 2,200 row materializations per
native query before the collection-level `order_by(score)` and `fetch(topn=200)`
reduce the combined output to 200. The outer context returned at most 10 items,
but the native candidate depth is intentionally 200; this finding does not
recommend reducing that recall depth.

## Source-backed interpretation

`VectorColumnIndexer::open` creates the Proxima index and calls `index->open`.
For IVF indexes, `IVFIndex::open` opens `MMapFileReadStorage` and then loads the
streamer/reformer. The storage defaults have `memory_warmup=false` and
`checksum_validation=false`, so the event does not prove a full-file eager read.
The current trace does not split factory setup, mmap/storage open, and streamer
initialization; do not attribute its measured duration to physical I/O alone.

The read-session cache owns an `IndexStore` across calls. A prior cache-on
receipt recorded 20 vector opens across 15 calls, versus 180 opens across nine
calls here. This is lifecycle evidence, not a matched timing experiment, and
changing or enlarging the cache is not selected as the fix.

The clearer cache-independent opportunity is earlier scalar-row materialization:
per-segment candidate scores can be merged globally before fetching the selected
output columns. The native plan already applies global `order_by` and
`fetch(topn=200)` after `SegmentNode`; current `VectorRecallNode::collect_batch`
fetches those columns before that merge.

## Next bounded hypothesis

Prototype late materialization for the plain vector path only: carry local row
identity plus score (and segment identity) through the global top-200 merge,
then batch-fetch requested scalar output fields for those 200 winners. Preserve
the current eager path for grouped queries, vector-output requests, and query
forms whose filters/order-by need fetched fields. Keep candidate depth 200
unchanged. First add multi-segment parity tests for requested fields, ordering,
ties, and empty segments; then use the existing trace to verify total fetched
rows falls from 2,200 to 200 per query. Do not run a timing comparison while the
unrelated CPU-heavy test is active.
