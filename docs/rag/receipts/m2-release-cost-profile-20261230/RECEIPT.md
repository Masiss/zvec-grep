# Release runtime cost profile — Rust and Markdown (2026-12-30)

## Scope and method

This is a diagnostic cost profile, not a qualification run. It measures the current retrieval path on two workloads outside the earlier ten-source pilot: resident lifecycle investigation over Rust sources and release-artifact investigation over Markdown. The three-file snapshot is pinned to `1cf061cf`; the measurement uses FTS routes, three warm repetitions per case, and an isolated local index. The grader checks required source-marker groups in the actual rendered response; it is not an independent semantic grader.

The run used an optimized Linux x86_64 **unit-test harness** with test-only timers. Candidate-pool capture was off. A same-binary timer-off control was run afterwards. The local embedding fixture was used only to create the disposable test index; no model call was made for retrieval. No installed runtime or active index was touched.

```sh
env TMPDIR="$PWD/.tmp" \
  CARGO_TARGET_DIR="$PWD/.tmp/cargo-target" \
  ZVEC_LIB_DIR="$PWD/.tmp/native-sdk/linux-x86_64" \
  LD_LIBRARY_PATH="$PWD/.tmp/native-sdk/linux-x86_64" \
  ZG_RAG_PROFILE_STAGES=1 \
  cargo test --release -j 1 -p zg-engine --lib \
  independent_rust_markdown_release_cost_profile -- \
  --ignored --nocapture --test-threads=1
```

The release rebuild took 7m53s; this is build setup and is excluded from request latency. The test itself completed in 1.64s, including disposable index creation and all repetitions. Workload identity: `b2f50bb6a232a0823cb31a340f576fcee99b1acdab36cd8738f925870d3d45f7`.

| Pinned input | Bytes | SHA-256 |
|---|---:|---|
| `crates/zg-daemon/src/workspace_runtime/lifecycle.rs` | 5,397 | `db4e8f43b8e607c17c4087f54f3cd9b7b5789aad5a14249ccf4b810d830ac6aa` |
| `crates/zg-daemon/src/workspace_runtime/tests/lifecycle.rs` | 16,803 | `42ad8875c5518391738b267564d713254ea3566aef8d395ae45017b73b7a4cd2` |
| `CONTRIBUTING.md` | 21,472 | `5f472b494535a46165833d89159625f2009c8957bc711db65f9888e89a7852b1` |

## Runtime attribution

P50 across three repetitions, milliseconds:

| Stage | Rust lifecycle | Markdown release | Attribution boundary |
|---|---:|---:|---|
| Core route requests, summed across dispatches | 95.091 (74.0%) | 8.475 (85.3%) | Includes route and service plumbing; not isolated FTS CPU. |
| EvidenceReader read and verification | 0.538 (0.4%) | 0.068 (0.7%) | Request-local reads, hash and range checks. |
| Query candidate processing | 19.916 (15.5%) | 0.524 (5.3%) | Dispatch elapsed minus the two stages above. |
| Context build | 0.738 (0.6%) | 0.320 (3.2%) | Actual final build; selector is a subset. |
| Context selector, included above | 0.100 (0.1%) | <0.001 | The Markdown value is below the integer-microsecond timer resolution. |
| Other engine work outside dispatch and context build | 12.279 (9.6%) | 0.586 (5.9%) | Interpretation, scheduling, loop bookkeeping and remaining request work. |
| Full adaptive engine elapsed | 128.542 | 9.939 | P50 of engine accounting; stage medians are independently summarized. |
| Caller text rendering | 0.015 | 0.003 | Outside engine elapsed. |

End-to-end wall p50 was 128.550 ms adaptive / 10.431 ms one-query discovery-only control / 9.811 ms Core for Rust. Markdown was 9.945 / 9.851 / 8.852 ms respectively.

## Work and delivery

| Case | Adaptive work p50 | Discovery-only control p50 | Required groups delivered |
|---|---|---|---|
| Rust lifecycle | 11 queries, 13 evidence requests, 22,200 source bytes accounted, 7,094 retained bytes, 14,897 output bytes | 1 query, 8 evidence requests, 43,672 source bytes accounted, 3,108 retained bytes, 4,314 output bytes | 2/3 vs 1/3 |
| Markdown release | 1 query, 1 evidence request, 21,472 source bytes accounted, 6,955 retained bytes, 8,110 output bytes | 1 query, 8 evidence requests, 43,672 source bytes accounted, 6,955 retained bytes, 8,111 output bytes | 3/4 vs 3/4 |

The Rust adaptive path spent about 118 ms more wall time than its control and delivered one additional marker group; it still missed one group. The ten additional dispatches are the main observed cost center, but this measurement cannot say how many were avoidable because the delivered gain may depend on the intermediate path. Markdown added no query or marker group over the control; it did reduce evidence requests and accounted source bytes. These results do not establish semantic utility or generalization.

## Rust 11-dispatch trace

Query strings and candidate deltas were captured in a debug harness on the same pinned snapshot because the release receipt kept only aggregate dispatch data. The detailed trace was stable across its three repetitions; per-dispatch evidence-request counts match all three release repetitions. The route times below are per-dispatch p50s from the optimized release run. Candidate-key “changed” means role/direct/provenance metadata changed, not new source bytes.

| # | Query / entry | Core route ms | Hits → eligible | Candidate keys + / changed | Evidence req / cached reuse | Observed contribution |
|---:|---|---:|---:|---:|---:|---|
| 1 | Original need / focal | 9.32 | 8 → 1 | 1 / 0 | 1 / 0 | Delivered `settle_idle_maintenance` as P1; 7 Core hits did not pass admission. |
| 2 | `settle_idle_maintenance` / E1 Qualification | 7.77 | 4 → 4 | 2 / 0 | 3 / 2 | Added `start_maintenance` and the idle-sweep test; test passage P7 was delivered. |
| 3 | `start_maintenance` / E2 RelatedSupport | 7.52 | 2 → 2 | 0 / 1 | 0 / 0 | Reused the checked E1 range and added E2 lineage; that range became P3. |
| 4 | `retire_idle` / E2 RelatedSupport | 8.14 | 6 → 6 | 4 / 1 | 4 / 4 | Added retirement code and three test candidates; their branches supply P2, P4, P5 and P6. |
| 5 | `has_active_root` / E1 Qualification | 7.73 | 3 → 3 | 0 / 1 | 0 / 0 | Added provenance to the already acquired retirement range; no new source candidate. |
| 6 | `WorkspaceRuntimeManager` / E2 RelatedSupport | 10.43 | 4 → 4 | 2 / 1 | 2 / 2 | Added a test helper and a small lifecycle range; the helper passage P8 was delivered. |
| 7 | `WorkspaceChangeBatch` / E2 RelatedSupport | 8.75 | 3 → 3 | 2 / 1 | 2 / 2 | Added two overlapping test candidates; neither appears in final context. |
| 8 | `WorkspaceWatchSessionPort` / E2 RelatedSupport | 9.25 | 2 → 2 | 1 / 1 | 1 / 1 | Descended from Q7 and added a test range; it was not delivered. |
| 9 | `running_and_queued_jobs_survive_idle_expiry_then_retire_without_another_ttl` / E2 | 8.29 | 1 → 1 | 0 / 1 | 0 / 0 | Reused Q4’s test candidate; delivered only its 88-byte function-name line as P2. |
| 10 | `background_activity_blocks_retirement_without_renewing_idle_deadline` / E2 | 7.27 | 1 → 1 | 0 / 1 | 0 / 0 | Reused Q4’s candidate and delivered its test body as P4. |
| 11 | `foreground_activity_protects_subdirectory_queries_and_renews_idle_deadline` / E2 | 7.27 | 1 → 1 | 0 / 1 | 0 / 0 | Reused Q4’s candidate and delivered its test body as P5. |

Observed lineage is `Q1 → Q2 → Q3 → Q4 → Q9/Q10/Q11`; Q2 also opens `Q6 → Q7 → Q8`, while Q5 comes from Q1’s focal source. Q7/Q8 are the clearest dead branch in this workload: they cost about 18.0 ms in Core routes plus 6.1 ms in dispatch processing/verification, and neither produces a selected passage. Q3, Q5 and Q9–Q11 also add no candidate key, but their provenance changes affect classification or delivery, so they are not proven redundant.

The missing first marker group is an acquisition gap: P1 contains the call `debt_marker_is_quiet`, but no checked or delivered lifecycle range contains `MAINTENANCE_QUIET` (source byte 396). The trace never dispatches that constant or helper definition. The passed third group is weak evidence: P2 contains only the test function name, not its body. These marker results should not be read as a complete semantic answer.

## Reuse, batching and conditional floor

Request-local source reuse already works: all 22,200 accounted source bytes were read in Q1/Q2, followed by 11 cached source reuses. Q3, Q5 and Q9–Q11 each made another Core call while adding no candidate key; an exact-query cache would not help because these queries differ. Reuse of already checked candidate content could potentially replace some of these lookups while preserving their lineage and compact forms, but that equivalence is untested.

The clearest batch candidate is Q9–Q11 after Q4: they are sibling lookups over three already acquired test units. Core accepts a vector of distinct supplemental `ContextRoute`s and retains per-query group matches, but the RAG adapter currently dispatches one proposal per `service.context` call. A batch would still execute the three FTS searches; only shared service/setup work is available to amortize. It must retain each query’s entry, origin, evidence allowance and route-to-hit mapping. Q7→Q8 is dependent and cannot be batched before Q7 returns.

Conditional floors from this trace, before any optimization:

- Keeping all 11 searches leaves the measured floor near **129 ms**; changing only EvidenceReader or context packing cannot recover much.
- If replay proves Q7/Q8 can be removed without losing useful context, their measured work suggests roughly **104 ms** remains (about 24 ms or 19% lower). This is a task-specific candidate, not a production target yet.
- Replacing the five zero-new-key lookups Q3/Q5/Q9–Q11 locally could theoretically avoid another ~44 ms of route plus dispatch cost, but these calls currently assign lineage and support delivered passages. Including Q7/Q8 pruning gives an aggressive arithmetic bound near **61 ms**. It is not a realistic forecast until equal-pool replay preserves evidence identity, role, references and delivered context.

Most Core route time is per-query search, around 7–10 ms each. Batching is therefore unlikely to eliminate the 95 ms route total; its benefit is limited to shared call overhead unless Core can execute routes more efficiently. No such reduction was measured here.

## Resource limits and conclusions

- Per-request physical reads were zero in all six measured adaptive samples, consistent with warm page cache. `source_bytes_read` is evidence-service accounting, not physical disk I/O.
- Process RSS after requests was about 109 MiB; process high-water RSS was 160,196 KiB across the test process. These are process-wide values, not per-request allocations.
- Linux process CPU counters use 100 ticks/second and are coarse at this duration: p50 was 12 user / 0 system ticks for Rust and 1 / 0 for Markdown. They do not support stage-level CPU attribution. The combined setup/index phase recorded 32.1 MB physical reads and 33.0 MB physical writes; these are not retrieval-request I/O.
- With timers off in the same release binary, adaptive wall p50 was 132.463 ms for Rust and 10.908 ms for Markdown. The timer-on deltas were within the observed three-sample variation; no positive timer overhead was measurable at this resolution.
- Context selection/build, rendering and EvidenceReader are all small cost centers here. Further work on them is unlikely to recover much runtime in these workloads. Core route calls dominate; the next useful measurement is to classify additional dispatches by contribution across more independent tasks before changing policy.

All code changes for this profile are test-only instrumentation and the ignored profile test. This harness is optimized but has `cfg(test)` instrumentation and is not the installed production executable. No production policy or public contract changed.
