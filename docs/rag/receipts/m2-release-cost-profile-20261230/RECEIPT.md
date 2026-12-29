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

## Resource limits and conclusions

- Per-request physical reads were zero in all six measured adaptive samples, consistent with warm page cache. `source_bytes_read` is evidence-service accounting, not physical disk I/O.
- Process RSS after requests was about 109 MiB; process high-water RSS was 160,196 KiB across the test process. These are process-wide values, not per-request allocations.
- Linux process CPU counters use 100 ticks/second and are coarse at this duration: p50 was 12 user / 0 system ticks for Rust and 1 / 0 for Markdown. They do not support stage-level CPU attribution. The combined setup/index phase recorded 32.1 MB physical reads and 33.0 MB physical writes; these are not retrieval-request I/O.
- With timers off in the same release binary, adaptive wall p50 was 132.463 ms for Rust and 10.908 ms for Markdown. The timer-on deltas were within the observed three-sample variation; no positive timer overhead was measurable at this resolution.
- Context selection/build, rendering and EvidenceReader are all small cost centers here. Further work on them is unlikely to recover much runtime in these workloads. Core route calls dominate; the next useful measurement is to classify additional dispatches by contribution across more independent tasks before changing policy.

All code changes for this profile are test-only instrumentation and the ignored profile test. This harness is optimized but has `cfg(test)` instrumentation and is not the installed production executable. No production policy or public contract changed.
