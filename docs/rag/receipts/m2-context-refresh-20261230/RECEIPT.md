# M2 context refresh reuse — receipt

**Date:** 2026-12-30
**Decision:** keep the private request-local cache. It removes every repeated refresh on an unchanged state in the tested Rust lifecycle workload, with identical visible payload hashes and stable work attribution. This is a local mechanism result, not an M2 product qualification claim.

## Scope and workload

The accepted design and stop policy were unchanged. The implementation memoizes only the result of context-state refresh for the same interpreted entries and current request state. Candidate additions/merges, newly seen query strings, and newly seen evidence keys invalidate it. The cache stores a bounded entry list and one stop decision; it retains no source text and does not cross requests.

The release unit-test harness ran cache-off and cache-on arms in the same binary on the same three-source snapshot, same FTS route, limits, local embedding fixture, and three warm repetitions per task. The cache bypass and payload digest are compiled only under cfg(test). The disposable index used local source revision 1cf061cf; combined source snapshot SHA-256: b2f50bb6a232a0823cb31a340f576fcee99b1acdab36cd8738f925870d3d45f7.

| Pinned source | Bytes | SHA-256 |
|---|---:|---|
| crates/zg-daemon/src/workspace_runtime/lifecycle.rs | 5,397 | db4e8f43b8e607c17c4087f54f3cd9b7b5789aad5a14249ccf4b810d830ac6aa |
| crates/zg-daemon/src/workspace_runtime/tests/lifecycle.rs | 16,803 | 42ad8875c5518391738b267564d713254ea3566aef8d395ae45017b73b7a4cd2 |
| CONTRIBUTING.md | 21,472 | 5f472b494535a46165833d89159625f2009c8957bc711db65f9888e89a7852b1 |

This is outside the earlier ten-source M1 pilot, but it covers two tasks and one Rust lifecycle family plus one Markdown task. It remains diagnostic.

## Paired measurements

P50 per arm, milliseconds except refresh counts. Same-binary cache-off → cache-on:

| Workload | Refresh count off→on | Cache hits | Refresh p50 off→on (ms) | Adaptive wall p50 off→on (ms) | Stable work/output parity | Canonical payload SHA-256 |
|---|---:|---:|---:|---:|---|---|
| rust_resident_lifecycle | 31→22 | 9 | 38.146→25.884 | 149.719→130.796 | yes | bab6bfce3308fa4f3a430002db0114e1aaecee08ab35dc683d55682ffcef536f |
| markdown_release_artifacts | 1→1 | 0 | 0.762→0.719 | 15.098→12.351 | yes | cca4ee1df93c324d8f331c06f0bea34ebc591c8d583f0bdbb4460a881d20553b |

For Rust lifecycle, the cache removed 9 repeated refreshes from 31, reducing the context-refresh stage by 12.262 ms (32.1%). Adaptive wall p50 moved by -18.923 ms (-12.6%) in this three-repetition diagnostic. Wall timing remains host- and order-sensitive; no SLA or competitive claim follows.

For Markdown, there was one refresh and no cache hit. Its small timing change is not attributable to this mechanism. The separate instrumented pre-cache run measured 31 Rust refreshes at 32.075 ms p50 and one Markdown refresh at 0.566 ms p50; run-to-run variation makes the same-binary paired arm the primary estimate.

The off/on checks matched, for every repetition, canonical payload SHA-256; status and stop; positive witness outcomes; passage IDs, paths, ranges, roles and byte counts; query and evidence counts; candidate additions/changes; origin edges; source bytes; reuse counts; and all non-timing usage fields. Rust delivered 2/3 diagnostic marker groups at 11 queries, 13 evidence requests, 22,200 accounted source bytes, 7,094 retained bytes and 14,897 rendered bytes in both arms. Markdown delivered 3/4 at 1 query, 1 evidence request, 21,472 accounted source bytes, 6,955 retained bytes and 8,110 rendered bytes in both arms. Marker outcomes are not semantic grades.

## Correctness and engineering verification

- Preregistration: PREREG.md. Frozen-protocol corrections: PREREG-ERRATA-v1.md and PREREG-ERRATA-v2.md.
- The first cache prototype missed seen-query and seen-evidence invalidation; the first retrieval filter reported 57 passed, 2 failed and 2 ignored. Both failures were preserved and fixed. The final filter passed 59, failed 0 and ignored 2; opaque multi-hop and pending enclosing-read cases remain enabled.
- Full release zg-engine library suite: 988 passed, 0 failed, 35 ignored.
- Clippy on zg-engine, zg-transport-mcp and zg-daemon release all-targets completed successfully with existing repository warnings. No warning pointed to the cache/invalidation code.
- Formatting and diff checks passed after the final source formatting.

## Cost decision and remaining gaps

This recovers all measured repeated-state refreshes in the Rust lifecycle task; those repeated computations were the only work this cache was authorized to skip. It does not remove the remaining per-candidate refreshes because they can change which evidence is deliverable or whether a structural read is still pending. A broader incremental selector or an acquisition early-stop change needs an independently reviewed support-set replay first. Q7→Q8 and zero-new-candidate dispatches remain unpruned because their literal-marker trace does not establish semantic irrelevance and some calls alter role/provenance.

M2 remains open. Current diagnostics do not include an authorized representative C# snapshot, independently reviewed complete support sets, native rg-plus-reads and composed current-ZG controls, a fresh source-family holdout, end-to-end human/agent time and token telemetry, or a frozen host/concurrency/resource and statistical acceptance plan. See M2-QUALIFICATION-READINESS.md. Windows replacement-race parity also remains unqualified before public deployment.
