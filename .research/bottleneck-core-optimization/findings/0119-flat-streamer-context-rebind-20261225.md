# 0119 — Attribute FlatStreamer context-rebind cost (2026-12-25)

## Result

The live query path does rebind a thread-local `FlatStreamerContext` frequently, but the reset work is negligible relative to native vector search. Do not add per-index contexts or otherwise change ownership based on this result.

## Correct runtime path

Round49 added a temporary `Index::get_param()` type field to vector-open traces. All 20 opened indexes reported `index_type=1`, which is `IndexType::kFlat` in `src/include/zvec/core/interface/index_param.h`. The actual dispatch is `Index::_execute_dense_search` → `streamer_->search_impl(..., 1, context)` → the `FlatStreamer` override in `flat_streamer.h` → `FlatStreamer::search_bf_impl` in `flat_streamer.cc`. That method checks `FlatStreamerContext::magic()` and calls `reset(this)` on owner mismatch. Its reset clears context state and updates owner/metric metadata; it does not clone the mapped feature segment.

The earlier 0119 probes instrumented `FlatSearcher` (and then HNSW) rather than this live `FlatStreamer` method, so their zero-event counts were not evidence about context-rebind frequency. No implementation change resulted from those probes.

## Round52 measurement

Condition: baseline code HEAD `ce2e9d32`; scratch diagnostic SDK SHA-256 `5ecdddae4f5ea5312c5659d0015435d245ad5c91d03a2adde9b20fce4d4f998f`; cache-on, native trace enabled, stage trace off, 4-second run against the canonical Ricons workspace. No index content was copied or mutated. Receipt: `receipts/0119-flat-context-rebind-20261225/round52-flat-streamer-context-trace-cache-on/`.

| Evidence | Observation |
|---|---:|
| Queries / positive-hit queries | 39 / 39 |
| First serialized-result hash | `f45455b370e196109f77ea5ce68d427a371fb0c9a6b5fa8f1c197742ef50b9ec` (expected match) |
| Canonical manifest | SHA `6d8a5f2d…da22`; before/after snapshots equal |
| FlatStreamer counted-search probes | 780 (20 per query) |
| Context resets | 756; 24 other calls already matched the current owner magic |
| Reset event span | p50 0.673 µs, p90 1.127 µs, max 3.134 µs, sum 0.565 ms |
| `vector_index_search` spans | 780; p50 7.853 ms, sum 5.258 s |
| End-to-end query p50 / p99 | 46.143 / 328.306 ms (diagnostic run; not a matched performance comparison) |

The reset event span starts immediately before `FlatStreamerContext::reset` and is recorded afterward; it also includes trace-detail construction and trace writing. Treat the reported span as an upper bound on reset cost. Even that upper bound is about 0.011% of the summed vector-index search spans. Native events are nested and run concurrently, so their sums are attribution only, not wall-clock savings.

## Result-hash outlier

One earlier baseline run and the first scratch-instrumented run produced hash `a5be…`; the same baseline later returned the established `f454…` hash. Eight short baseline repeats, six 4-second baseline repeats, and an instrumented repeat all returned `f454…`. The discrepancy is not reproducible enough to assign to instrumentation, index mutation, or a ranking race. Round52 itself passed full first-result parity. Keep this as a low-rate variance observation; do not use it to claim a code regression.

## Decision / next work

No context ownership patch is justified. Keep the exact Flat and recall-depth contract. The recurring work is the Flat index scan itself (5.258 s of summed nested search spans over the run), while the remaining cold IPC/physical-read attribution is still unisolated. Next: investigate scan-body work elimination and cold IPC reads using synthetic files only; preserve the canonical index and do not infer wall-time gains from nested spans.
