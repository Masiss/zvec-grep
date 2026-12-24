# 0116 — Defer selected scalar fetch until after global vector top-k

Date: 2026-12-25 04:20 +0700

Patch: `native/patches/0116-late-vector-topk-materialization.patch`

Baseline SDK: Round38 / 0115 (`round38-vector-trace-sdk-retry`)

Candidate SDK: `.tmp/build/round39-late-fetch-sdk`

## Hypothesis and change

Round38 fetched `topk=200` selected scalar fields independently from every
segment, then globally sorted and kept 200 rows. With 11 active segments this
materialized 2,200 rows/query before the global top-k. For the plain vector
query shape (no single-stage filter, group-by, or vector output), the candidate
now carries only segment id, local row id, and score through the global sort and
fetch. `SQLEngineImpl::fill_result` groups the globally selected row ids by
segment and fetches the requested scalar fields only for those rows. Existing
materialization remains the fallback for query forms that need fields before
ranking or require vector/group output.

## Correctness and build

- Expanded native regression: two populated segments plus one empty segment;
  top-4 has score ties crossing segments and two selected rows from each
  populated segment. It verifies global score order, exact primary-key set,
  requested `id/name/age`, and score-to-row correspondence. Trace shows
  `segment_id=0 requested_rows=2`, `segment_id=1 requested_rows=2`, and no fetch
  for empty segment 2.
- `VectorRecallTest.*`: 9 passed, 0 failed. `ForwardRecallTest`: 37 passed;
  `InvertRecallTest`: 32 passed (including existing vector-output/fallback
  cases).
- Rust regression `storage::store::tests::vector_search_preserves_ranked_fields_after_flush`:
  1 passed against the candidate SDK.
- SDK: `native/build.sh --check` and `native/verify.sh` passed;
  `libzvec_c_api.so` SHA-256 is
  `8fd1e25ed42c505636deb9b7341ffe7a875ef80e2e21d6ae7199602ec4b296dc`.
  The final patch revision after SDK compilation changed only the native test
  source; the supported `native/build.sh --write-stamp` mode refreshed its
  patch-stack stamp without rebuilding the production library (`BUILD_TESTING`
  was off). The expanded test was compiled and passed from the final patched
  source tree.
- The separate `sqlengine_test` target did not compile: its existing
  `MockSegment` is abstract because it does not implement several pure virtual
  `Segment` methods. Patch 0116 changes neither `Segment` nor `MockSegment`;
  this is recorded as a pre-existing native-suite limitation, not a patch test
  failure.
- Canonical query first-result SHA remained
  `f45455b370e196109f77ea5ce68d427a371fb0c9a6b5fa8f1c197742ef50b9ec` in both
  candidate cache modes. Manifest SHA stayed
  `6d8a5f2db673139320d4b511041b910119844975cb4f05542f6d71c093bcda22`; canonical
  before/after metadata snapshots were identical.

Receipts: `receipts/0116-late-vector-fetch-20261225/` (native build/test and
`round39-late-vector-fetch/` query conditions).

## Measured work and latency

Same query (`pdf export controller`), same 4-second diagnostic harness, same
runtime test binary SHA (`1b9feafc…f5faff`), same canonical manifest, no index
refresh. Round38 0115 cache-off had 9 queries and 19,800
`vector_recall_fetch` rows: 2,200 rows/query. Round39 0116 cache-off had 11
queries and 2,200 `vector_post_topk_fetch` rows: 200/query. This is an 11x
reduction (90.9%) in scalar row materializations per query. The per-event span
sum fell from 5.803 s/9 queries to 0.209 s/11 queries; segment events can
overlap, so this is not wall-clock time or physical I/O.

End-to-end cache-off p50 was 281.848 ms before and 280.933 ms after—no
measurable median improvement in these single runs. The candidate host had
higher load (roughly 4.8 versus 2.3), so do not claim a latency win. No
`core_grammar_qualification` process appears in the captured top-process lists,
but the persistent `zg` server used about 107% CPU. First queries and p99 are
also too noisy for attribution.

One Round39 read-session-cache-on run completed 36 queries at p50 51.403 ms;
its trace had only 20 `vector_index_open` events total (one initial set), while
still fetching 200 selected rows/query. This condition is descriptive, not a
matched cache-on A/B. It confirms that the repeated 20 opens/query in cache-off
are session-lifetime behavior: the daemon already enables the 60-second
`ReadSessionCache` (`crates/zg-daemon/src/runtime.rs:84`), which retains the
opened `IndexStore`; do not change cache policy or ownership based on this run.

## Next bottleneck

The follow-up attribution is in `0117-recall-depth-probe-20261225.md`: each of
20 distinct Proxima sub-index files is searched once per query, mapped to 11
native segments. The native accumulator's span overhead is small relative to
inner index search. Depths 50/100/150 all changed the exact first result versus
200 for the canonical query, so no depth reduction is accepted. Next inspect
Proxima search internals for structural, semantics-preserving work elimination;
keep physical-I/O claims separate from mmap spans and do not broaden the cache.
