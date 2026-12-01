# Cross-encoder reranker — offline test (2026-12-01)

Simulated selection over real candidate windows; not an engine run. Model `ms-marco-MiniLM-L-6-v2`
int8 (23 MB), `max_length 256`, CPU, single process, 60 candidates per case (top-60 by RRF rank from
the `--limit 200` dumps). Cases: the 17 pilot cases that were incomplete under the shipped pipeline,
plus 5 complete cases as controls.

## Throughput and memory (measured)

| | value |
|---|---|
| latency, single process | **13,5 ms/pair** (the earlier 255 ms/pair was 4 competing processes) |
| 60 candidates per query | **~0,8 s** added latency |
| peak RSS, model + tokenizer + runtime | **116 MiB** (118 668 kB) |

Memory fits the 800 MB query budget easily. Latency does not fit an interactive query without a
parallelism strategy, and it buys nothing (below).

## Result

| ordering over the same 60 candidates | cases reaching 100 % | gold bytes covered |
|---|---:|---:|
| RRF (the engine's own order) | **6 / 22** | **96 358** |
| cross-encoder | **6 / 22** | 94 407 |
| shuffled cross-encoder scores (placebo) | 3 / 22 | — |

The cross-encoder does **not** beat the engine's ordering: same number of completed cases, 2 KB less
gold coverage. The placebo is clearly worse, so the scores carry signal — they just do not beat RRF on
this material.

Widening the candidate pool to 200 is what completes cases: 6 of the 17 incomplete cases reach 100 %
under plain RRF order, without any model.

## Reading

Cross-encoder reranking is **dropped**: no gain over RRF at 60 candidates, ~0,8 s/query, and the band it
could attack (selector) is already the one where the oracle ceiling is 86,7 %. Recall width, not
reranking, is the lever — consistent with the recall-band decomposition (4 828 B appear at
`--limit 200`; 8 546 B are absent even there and need representation work, not ranking).
