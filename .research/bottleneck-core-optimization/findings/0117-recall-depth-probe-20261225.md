# 0117 — Cached vector-search fan-out and recall-depth parity

Date: 2026-12-25

## Distinct sub-index work

Round39 cache-on trace has 20 `vector_index_open` events total (one initial
open per path) and 720 `vector_index_search` events over 36 queries: every
path is searched exactly once per query. Paths cover segment directories
`0`–`10` under `fragments_bf8b`; most have distinct `embedding.index.3.proxima`
and `embedding.index.5.proxima` files, while two have only `.3`. That is 20
distinct Proxima sub-index files across 11 native segments, not repeated opens
of one file.

`CombinedVectorColumnIndexer::search` iterates its `indexers_` once, translates
each block-local doc id using its distinct `block_offsets_`, and merges the
results. The block ranges are separate inputs to the segment-level top-k; no
safe search skip was identified. In the cached trace, inner index-search spans
sum to 4.878 s (135.5 ms/query); outer vector-recall spans sum to 4.946 s
(137.4 ms/query); their 68 ms aggregate difference is about 1.9 ms/query of
non-inner work. These are nested/overlapping event spans, not wall time. The
post-global-top-k scalar fetch is 108 ms total (3.0 ms/query). This puts the
remaining recurring cost in Proxima index search, not the native result merge.

## Recall-depth experiment

The pipeline's committed initial recall depth is 200 (`pipeline.rs`), while the
candidate target is at least 50. A temporary, uncommitted runtime override was
used to test initial depths 50, 100, and 150 against the unchanged 200-depth
Round39 cache-on query (`pdf export controller`). It was built from the same
0116 engine/native SDK and run with refresh off, cache on, and vector tracing.
The first-result JSON was intentionally not retained by the harness; only its
SHA-256 was compared. All conditions returned 10 hits and left the captured
canonical metadata snapshots unchanged.

| Initial depth | p50 (single run) | Native traced top-k | First-result SHA-256 | Exact parity |
| ---: | ---: | ---: | --- | :---: |
| 200 reference | 51.403 ms | 200 | `f45455b370e196109f77ea5ce68d427a371fb0c9a6b5fa8f1c197742ef50b9ec` | yes |
| 50 | 25.304 ms | 50 | `e46e13ae7605e7f5586fc4cd493e75b100c940a620d3970d1d0c294a71cafa68` | no |
| 100 | 32.424 ms | 100 | `f133adcf55171decb34d26bb38138059bcb8cef7f3219baceb1abe0a5ef24a8a` | no |
| 150 | 37.591 ms | 150 | `ac3ee5dca269ffa0700cb50bb0df4b36ccd5fbbbdafcba8e99adafc1a9f29759` | no |

Lower depths reduce measured p50 but change the exact canonical result, so
those latency values are not acceptable behavior-preserving wins. This proves
that this query needs candidates beyond depth 150 under the current ranking and
recall contract; it does not prove that every query needs depth 200. No further
parameter sweep or production change is justified without a different
semantics-preserving algorithm. The one-run p50s are descriptive only (the
persistent `zg` server used about 107% CPU, and host load varied).

The temporary source override and build log are preserved under
`receipts/0117-recall-depth-probe-20261225/`; source was restored, the original
release test binary SHA (`1b9feafc…f5faff`) was restored, and the branch is
clean. No cache was evicted, no index-content snapshot/copy or write was made, and
no production/runtime setting changed.

## Next

Do not tune recall depth below 200 based on latency alone. Continue with
Proxima search internals and the still-unisolated cold IPC/read path; prioritize
structural removal of work, not concurrency or cache changes. Any candidate
must preserve exact query results and be measured against the same selected
workload.
