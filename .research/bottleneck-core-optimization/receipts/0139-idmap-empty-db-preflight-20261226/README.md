# Receipt 0139 — skip IDMap probes on a known-empty database

Status: **patch 0123 is built and retained as an experimental native-stack candidate**. The focused native regression and the serial `zg-engine` suite pass against the exact candidate SDK. Two reversed-order pairs support a repeatable component-level preflight reduction. This is not a clean end-to-end latency acceptance or promotion.

## Root cause and change

The 0130 native lifecycle profile showed 412 `staging_id_preflight` calls on a fresh bulk build whose RocksDB IDMap was empty below the 262,144-entry pending limit. The pending overlay already supplies duplicate-key semantics, but baseline `has()` / `multi_get()` still queried RocksDB on absent keys.

`native/patches/0123-skip-empty-idmap-preflight.patch` records whether the IDMap path existed at open. A newly created DB remains known-empty until a successful persisted write; existing paths start conservatively as possibly nonempty. Reads still check the buffered pending overlay first, then return misses without RocksDB reads while the DB is known-empty. Successful writes and deletes make the state permanently conservative for that handle. Nonempty/reopened databases retain the original RocksDB lookup path. Flush, commit, and publication semantics are unchanged. The existing collection writer lock serializes fresh-stage preflight and mutations; pending-map access remains mutex protected.

The patch applies after 0122. Patches 0121 and 0122 are unchanged. It changes no on-disk format and does not suppress IDMap writes, flushes, or synchronization.

## Correctness and artifact identity

- Candidate SDK: `.tmp/build/round70-native-0123-sdk`, library SHA-256 `4404788131a018ed302c8c431366ac77b81e8020a95661006bd1dd28f80c5fc9`; patch-stack stamp `linux-x86_64-02bc12efbd2950976df105ddd198a2cf751ebb4f10002ebdfee43da19fd67cac`.
- Baseline SDK: `.tmp/build/round68-native-writer-preserve-clean-sdk`, SHA-256 `950f21ce721b45fc9ff8a9e3823116777018d6755edf98aa44230c9af58c3cc6`.
- Focused native C API regression `test_fresh_staging_publish_gate`: **1 passed, 0 failed**. It covers fresh misses, pending duplicate replacement, close/reopen, duplicate input, staging publication gate, and read-back. Receipt: `verification/fresh-staging-c-api/`.
- Serial `zg-engine` suite, run directly with the candidate SDK explicitly first in `LD_LIBRARY_PATH`; loader evidence shows `round70-native-0123-sdk/libzvec_c_api.so`: **914 passed, 0 failed, 33 ignored**. Logs: `verification/full-suite-exact-0123-direct.log` and `verification/full-suite-exact-0123-direct-loader.log`.
- The suite log includes fresh-staging rollover crash recovery, targeted writer process-kill recovery, tombstone filtering, and replacement/deletion finalization across reopen. The focused native test covers fresh pending duplicate/reopen/publish behavior.
- One earlier Cargo-launched test attempt loaded the stale `.tmp/build/cargo-target/debug/libzvec_c_api.so` instead of round70 and failed two targeted cases. That run is invalid for judging 0123; it was not counted. The direct run above resolves the identity mismatch and passes.
- Stored text logs have only trailing horizontal whitespace and excess blank EOF lines normalized; substantive log content and line order are unchanged.
- In receipt 0140, both SDKs indexed the same 4,307-file generated workspace, gracefully stopped, restarted, added exactly one new file (4,307 unchanged, zero failures), and passed an FTS search canary for that file after restart. No canonical corpus or index was copied.

## Component performance (receipt 0140)

Two paired component runs used the same source manifest and 412 preflight calls per arm; order was reversed between pairs. Potion Code 16M v2 / Model2Vec / CPU was held constant. The profiling stage includes pending-overlay work as well as the DB lookup.

| Pair order | Baseline stage wall | 0123 stage wall | Reduction | Baseline thread CPU | 0123 thread CPU |
|---|---:|---:|---:|---:|---:|
| 0123 first | 73.909 ms | 31.702 ms | 57.1% | 72.719 ms | 31.456 ms |
| baseline first | 84.319 ms | 30.081 ms | 64.3% | 83.920 ms | 29.967 ms |
| Mean | 79.114 ms | 30.891 ms | 61.0% | 78.320 ms | 30.711 ms |

The remaining ~31 ms is the necessary pending-overlay/preflight work, not another avoidable RocksDB read. Source-path evidence shows the fresh-empty branch avoids RocksDB `MultiGet`; the measured delta is 42.2–54.2 ms per pair. This is a strong component signal, not an 80%-of-the-entire-indexing-time claim.

Whole-operation measurements were not an acceptance result: observed candidate times were 5.739 vs 4.844 s and 5.893 vs 5.456 s (candidate slower in both exploratory pairs), while finalize/seal stages varied by hundreds of milliseconds and the I/O PSI differed. The patch only targets fresh-empty IDMap preflight; these runs do not establish an end-to-end latency win or a stable regression. See 0140’s raw stage and host records.

## Lifecycle, disk, and cost-floor audit

- Incremental post-restart operations had zero `staging_id_preflight` calls in both arms; the candidate path is confined to fresh staging. These diagnostics therefore do not demonstrate a repeated-incremental speedup.
- After initial build plus one new file, each index had 221 files. The fragment-store component had 79 files in each arm. Pair 2 totals differed by 1 byte (candidate 133,166,174; baseline 133,166,173); pair 1 differed by 531 bytes. This short run shows no extra segment/file accumulation attributable to 0123, but is not a long-term maintenance-debt test.
- Native finalize performs real flush/seal/index construction. In the 0130 43,013-entity profile, the initial four native collection flushes total ~255 ms and align with the required `index_flush_fragments` / `index_flush_scalars` stages. `IndexStore::close` repeats those flush calls after finalize, but the four native calls are already no-op-sized (~93 μs total). Eliminating that close-time durability path has negligible demonstrated ROI and could weaken close-on-error guarantees; retain it.
- The read-only no-op preflight is distinct from the one writable store open: it decides whether work exists and passes its plan forward. Native fragment handles are lazy on that path. Reusing a read-only handle as a writer or caching writers across workspace operations is not justified by current evidence and would cross lock/lifecycle boundaries.
- No added persistence, recovery, or format debt was observed. Memory and long-run maintenance effects remain unqualified beyond the exact test suite and short paired write/reopen exercise.

## Scope status

The owner explicitly cancelled the 180-second quiet-window watcher/gate. PSI and host contention remain telemetry only; no replacement watcher or threshold is in use. Clean end-to-end qualification (0138) remains pending, but it is not blocking this component investigation. Continue evaluating other measured write-path costs; do not call the overall mission converged from this receipt alone.
