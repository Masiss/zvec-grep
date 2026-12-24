# 0118 — Move uniquely owned native query/fetch results (2026-12-25)

## Change and correctness

`native/patches/0118-c-api-move-unique-doc-results.patch` adds one ownership-aware conversion helper for native `Doc::Ptr` results. When the result container is the sole strong owner, conversion moves the `Doc` payload into the C wrapper instead of deep-copying its fields; shared documents keep the previous copy behavior. The fetch result map is also moved into its local conversion owner rather than copied.

The patch built in Docker and passed `native/verify.sh`; SDK SHA-256 is
`32e9a1cb0cee47b5db5ed1cf65d747b4f7eef51fce67b00072df74a008fdda98`.
Round40 used that SDK against the unchanged canonical Ricons index: 35/35
queries returned positive hits (max 10), and SHA-256 of the serialized first
`result.items` matched the established full-result parity value
`f45455b370e196109f77ea5ce68d427a371fb0c9a6b5fa8f1c197742ef50b9ec`.
The focused `real_workspaces_co_resident` Rust integration test passed.

This is proven work elimination on the unique-owner path, not a measured
end-to-end speedup. Round40 p50/p99 were 53.582/389.267 ms; Round39’s 51.403 ms
cache-on p50 is not a matched control, so the difference is not attributable
and no latency claim is made. The candidate query preserved returned item data,
ordering, and scores via the full serialized result hash.

## Proxima search attribution and remaining work

Round40’s warm-cache vector trace contains 20 `vector_index_open` events total
(one for each distinct file across 35 queries), 700 index-search events (20 per
query), 385 per-segment recall events, and 350 post-top-k fetch events. Thus
warm queries do not repeatedly open/remap these 20 files; per-index Flat search
remains the recurring native work.

The active engine schema uses `IndexParams::flat(metric)` in
`crates/zg-engine/src/storage/fragments/helpers.rs`. The Proxima Flat search
path scores every vector in each feature segment before retaining its local
`topk` (`flat_searcher_context.h::search_column_nofilter`), so exhaustive
scoring is required by the current exact-Flat semantics; lowering the recall
depth or substituting an approximate index is not proposed. Search contexts are
thread-local and rebound when a different FlatSearcher is used; mmap segment
clone shares the underlying mapping. This rebind is a smaller allocation/setup
candidate, but it has not been timed independently and is not yet justified as
a change.

## Next

Measure Flat context-rebind cost against the scan body before changing context
ownership. In parallel, resume the still-unisolated cold IPC/read path with
synthetic files only; do not copy or mutate the canonical index.
