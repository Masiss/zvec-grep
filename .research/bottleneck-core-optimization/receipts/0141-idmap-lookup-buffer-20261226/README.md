# Receipt 0141 — reuse the pending-IDMap lookup buffer

Status: **retain 0124 as a narrow experimental candidate**. The native change is semantics-preserving by inspection, passes the focused C API and exact-SDK engine tests, and lowers the remaining fresh-IDMap preflight component in two reversed-order pairs. Whole-operation latency remains unqualified; this is not promotion or mission completion.

## Root cause and patch

After 0123 removes RocksDB probes for a known-empty fresh IDMap, every row still checks the pending overlay for duplicates. `IDMap::multi_get` did `pending_.find(std::string(keys[i]))` for each key. Rust `EntityId` encodes to 32 ASCII bytes (8 hex file ID + 24 hash hex); native fragment IDs are 40 bytes. Both exceed this toolchain's `std::string` SSO capacity, so each pending lookup creates and frees a heap-backed temporary even though only the transient lookup needs a string.

`native/patches/0124-reuse-idmap-pending-lookup-buffer.patch` creates one `std::string` lookup buffer per `multi_get` batch, reserves the first key size, assigns each subsequent key into that buffer, and passes it to the existing `unordered_map::find`. Pending-map locking, key ordering, duplicate resolution, output, and RocksDB behavior are unchanged. The string still owns the probe bytes during each `find`; only repeated allocation/free is avoided.

On the paired fresh builds, native profiles recorded 412 IDMap/preflight batch calls and 90,340 IDMap rows in each arm. Source-based allocation estimate: baseline performs 90,340 temporary key-string constructions (one per probed row); 0124 performs about one reusable buffer allocation per fixed-width batch (412), or **~99.54% fewer lookup-buffer allocations**. This count is inferred from code and profile rows; no allocator-interposition counter was used. See `allocation-estimate.json`.

## Exact candidate and correctness

- Baseline: round70 0123 SDK, SHA-256 `4404788131a018ed302c8c431366ac77b81e8020a95661006bd1dd28f80c5fc9`.
- Candidate: round71 0124 SDK, SHA-256 `49c382f09a81b04300569d7f1d33c9b4e98bccdc47a9ac19325cebdd4e24d7fd`; stamp `linux-x86_64-280a57f0faad63f184fef808a5f2030913392090f665b1b7ae77005384a2d780`. `native/build.sh --check` passes. The SDK was built by recompiling only the changed IDMap translation unit with pinned CMake flags and relinking the pinned archive; the first attempt lacked the source-local include directory and was corrected. Both logs are retained.
- Focused native `test_fresh_staging_publish_gate`: **1 passed, 0 failed**, loader maps round71.
- Direct serial `zg-engine` suite: **914 passed, 0 failed, 33 ignored**, loader resolves round71. The test log includes fresh-staging crash rollover, process-kill writer recovery, tombstone filtering, and finalization/reopen tests. Logs and before/after host snapshots are in `verification/`; exact unfiltered `LD_DEBUG` stderr is preserved as `.raw.log.gz`, with the resolved SDK path extracted into text summaries.
- Pair 2 restart/add: both SDKs added exactly one generated file (4,307 unchanged, zero failures), then each passed the FTS query canary for `incremental-diagnostic-0141.md`; loader maps match the corresponding SDK. Incremental writes had zero preflight calls, so 0124 affects the fresh-build path only.

## Matched component result

Two pairs used the same generated source manifest and production-default Potion Code 16M v2 / Model2Vec / CPU workload. Order was reversed; each arm had the same 412 calls / 90,340 rows.

| Pair order | 0123 baseline wall | 0124 candidate wall | Saving | Baseline thread CPU | Candidate thread CPU |
|---|---:|---:|---:|---:|---:|
| Candidate first | 36.798 ms | 28.281 ms | 8.517 ms (23.1%) | 36.594 ms | 28.161 ms |
| Baseline first | 31.650 ms | 28.619 ms | 3.031 ms (9.6%) | 31.326 ms | 28.487 ms |
| Mean | 34.224 ms | 28.450 ms | **5.774 ms (16.9%)** | 33.960 ms | 28.324 ms |

Candidate preflight stayed within 0.34 ms across order; baseline varied 5.15 ms. Both pairs favor 0124, supporting a small causal component improvement. This saves roughly 5.8 ms on this 4,307-file fresh build, not hundreds of milliseconds.

## Whole-operation and resource caveats

Fresh-index MCP wall times were 6.488 s baseline vs 5.500 s candidate in pair 1, and 5.673 s vs 5.008 s in pair 2. Candidate happened to be faster in both, but the changed preflight saves only 3–9 ms. `index_commit`, `index_streaming`, and forced fragment/scalar seal timings differ by hundreds of milliseconds between arms; `index_streaming` and `index_commit` are nested/overlapping wall spans, not additive exclusive shares. Do not attribute the apparent 0.67–0.99 s whole-operation differences to 0124 or claim clean E2E acceptance.

PSS/RSS snapshots are mixed but show higher candidate high-water values in both pairs. At initial `storage_opened`, PSS was effectively equal (99.3 vs 99.3 MiB; 99.7 vs 98.9 MiB). At `storage_close_start`, candidate/baseline PSS was 514.5/507.5 MiB and 509.0/498.6 MiB; `VmHWM` was 538.2/527.6 MiB and 533.3/518.1 MiB. After heap trim, PSS was 263.1/257.8 MiB and 269.7/269.4 MiB. The buffer itself is at most a few dozen bytes per concurrent batch, so these multi-MiB deltas are not explained by its size, but they remain a real observed resource difference requiring caution rather than a claim of memory neutrality.

Disk layout after restart/add was stable: all arms had 221 `.zvec-grep` files; 216 under `index/`; 79 fragment-store files. Pair 1 total bytes baseline/candidate 133,166,172/133,166,174; pair 2 133,166,172/133,166,173. Fragment bytes differed by 1 byte in pair 1 and matched in pair 2. No extra file/fragment accumulation is visible in this short exercise; long-run maintenance remains unqualified.

## Mission status

The explicit 180-second watcher is stopped; PSI is telemetry only. Clean E2E qualification 0138 remains pending and is not blocking other work. 0124 is retained for its low-complexity, repeatable component saving. Continue checking other attributable commit/finalize/collection costs; the whole write-path achievable floor and 80%-of-avoidable-work convergence target remain open.
