# 0133 — targeted-writer preservation evaluation

Date: 2026-12-26. **Decision: retain patch 0122 as a scoped native write-path optimization.** This is not a claim that full-index or end-to-end latency gates are met.

## Artifact and workload identity

- Baseline SDK: `.tmp/build/round66-native-writer-preserve-baseline-sdk/libzvec_c_api.so`, SHA-256 `c5f6d8ee2c129d1281b27f31b55974c2d6a0f80f9d6d46707f80928d6f95467f`.
- Candidate SDK: `.tmp/build/round68-native-writer-preserve-clean-sdk/libzvec_c_api.so`, SHA-256 `950f21ce721b45fc9ff8a9e3823116777018d6755edf98aa44230c9af58c3cc6`.
- Patch source `native/patches/0122-preserve-unselected-writer.patch`: SHA-256 `68033698de3f1cc8ef80edacf99e3d6050a9e7d12534fd54a99c5810c75a3229`.
- The same release `zg` binary was used in all lifecycle A/B runs (SHA-256 `2508507d7b6ef3c1f2c5e033252cebfcb52b352ea1341dbbb4bcfad1c795cfca`). Runtime maps resolve the intended SDK for every run. `native/build.sh --check` accepts both stamps, but the stamps match and are **not** artifact identity evidence; the negative-control behavior test distinguishes the two SDKs.
- Model config is `local/potion-code-16m-v2`, CPU. `model-provenance.json` confirms all 10 run copies match the source payload: `model.safetensors` SHA-256 `75cf7a6c2171b230ad19b1e7d8e0b1aee86da5a02af8e7cacedd9921d227623c`; tokenizer artifacts match too. Only the completion sidecar differs in copied ctime metadata. A prior shallow `find -maxdepth 2` generated empty model hashes; those were corrected to full-depth manifests and `SHA256SUMS` refreshed.
- All five measured pair inputs have identical per-operation source-manifest hashes. Baseline and candidate used isolated homes and indexes; no canonical or production index was touched.

## Correctness and recovery

- Candidate `zg-engine` full suite: **914 passed, 0 failed, 33 ignored**, 65.83 s; exact debug test binary and SDK path are recorded in `verification/full-suite-env.txt`. This suite includes the crash-recovery regression.
- The intended preservation test passes on the candidate and fails on the baseline at the expected `writing_docs` assertion (candidate 1, baseline 0). See `verification/candidate-negative-control.log` and `verification/baseline-negative-control.log`. After the suite, the exact crash-recovery test was run once more against the current candidate mapping (1 passed, 0 failed, 0.66 s); `verification/targeted-crash-post-format.log` confirms the resolved SDK. `cargo fmt --all --check` passes. The source/docs `git diff --check` passes; checking the stored unified patch as ordinary text flags its two standard blank-context marker lines (no trailing whitespace is introduced into `collection.cc`).
- `targeted_optimize_recovers_preserved_writer_after_process_kill` kills a child after targeted optimize, before normal close/destructors, then reopens and verifies the active writer row and selected tombstone. This proves process-crash recovery for this path, not machine/power-loss durability.
- All five lifecycle runs pass live and post-restart query canaries: added and modified-new content present; modified-old and deleted content absent. This exercises FTS visibility and tombstone filtering. A later write/reopen path is also covered by the Rust test.

## 0122 mechanism and direct cost evidence

The predicate is limited to WAL-enabled targeted snapshot optimize: forced set is nonempty, active writer is not selected, `output_target > 0`, and writer physical rows are strictly below the target. It flushes instead of switching/sealing. Merge, seal-only, build-only, selected-writer, WAL-disabled, empty, or at/above-target cases retain existing behavior. `flush_impl` keeps its dirty/WAL path and fast-return for an already-clean writer; this does not bypass persistence.

The 0131 native diagnostic logged baseline writer-seal wall spans of 297.109 ms, 360.023 ms, and 206.841 ms (the last writer had 6 physical / 0 live rows). Candidate preserved-writer flush spans were 1.466 μs and 1.212 μs for the two eligible calls observed. A second baseline/candidate diagnostic pair measured baseline targeted seals at 127.732, 191.905, and 251.876 ms; candidate preserved-writer flushes were again 1.466 and 1.212 μs. These are direct native spans on actual 4,300-entity writes, not aggregate sums. They show the specific unselected seal work was removed; the candidate also preserves a tombstone-only writer below the configured physical-row target.

For the isolated avoidable component (sealing an unselected writer), 0122 removes essentially all of the measured seal span, exceeding the 80% target **for that component**. It does not establish an 80% reduction in total indexing or end-to-end time.

## Lifecycle A/B results and host qualification

`run-paired-repeat.sh` ran three counterbalanced pairs; `run-quiet-confirmation.sh` added two more after an initially quiet preflight. The table shows the per-operation `index_optimize_files` stage and end-to-MCP wall time (baseline → candidate):

| Pair | Host note | Modify files-opt (ms) | Delete files-opt (ms) | Modify E2E (ms) | Delete E2E (ms) |
|---|---|---:|---:|---:|---:|
| 1 | Candidate-side I/O PSI rose during run | 222.5 → 458.4 | 234.3 → 436.4 | 1575 → 2066 | 644 → 1563 |
| 2 | Unrelated `code-outline` rustc began during baseline | 299.8 → 112.3 | 564.3 → 105.6 | 1630 → 1574 | 4676 → 584 |
| 3 | Baseline overlapped unrelated rustc at up to ~760% CPU | 822.4 → 118.7 | 746.8 → 111.6 | 2065 → 1578 | 1559 → 683 |
| 4 | Baseline overlapped unrelated rustc during run | 596.6 → 117.7 | 474.1 → 108.1 | 3030 → 802 | 1800 → 612 |
| 5 | Baseline overlapped unrelated rustc near run end | 225.4 → 145.6 | 261.3 → 138.8 | 1582 → 1580 | 776 → 738 |

Add has no `index_optimize_files` span in these runs and end-to-MCP add time is about 1.55–1.98 s. The candidate usually has a lower modify/delete optimize span, consistent with the direct native mechanism. However, **none of these five pairs is a clean end-to-end comparison**: pair 1 saw rising I/O pressure on candidate; pairs 2–5 had unrelated compilation on at least one baseline side. Do not use their medians as a causal latency claim. Host snapshots before/after each run are preserved. The host had another `code-outline` build active again during the attempted repeat, so no further run was started.

The harness thread sampler reported a non-fatal `/proc/<pid>/task` disappearance race as the daemon exited in the repeat pass. Operation timings, process `/proc` counters, artifact maps, and query results were retained; per-thread samples from that pass are excluded.

## Disk, memory, and maintenance debt

- Per-operation `wchar` stayed at 1.60 MB add / 2.39 MB modify / 1.97 MB delete across the matched runs (one contended baseline delete outlier was 2.99 MB). Process `write_bytes` was similar across candidate/control for the same operation; no write-amplification shift attributable to 0122 is shown.
- After normal close/reopen, numeric segment-directory counts were the same between baseline and candidate (files 5, fragments 2, directories 3, entities 2). Final index bytes were 134,978,517 in pairs 1 and 3 on both sides; pair 2 differed by 4,178 bytes / two files, small RocksDB-state variance. This provides no evidence of persistent segment accumulation or extra disk growth.
- End-of-operation PSS varied widely across runs (roughly 197–359 MB); swap stayed zero. The data do not establish a candidate-specific memory delta or peak-memory bound. The physical-doc guard bounds preservation below `output_target`; a very long-lived writer at that bound was not stress-tested.
- The active writer is flushed and remains available to accept later writes. On normal close, persisted layouts converge. A tombstone-only writer is allowed to remain active below target; query/tombstone and crash-recovery checks passed.

## Remaining-cost audit and floor

Do not add the broad `index_streaming`, `index_commit`, `index_optimize`, and worker-busy timers: they overlap. The exclusive application `index_optimize_files` stage still includes selected persisted-segment maintenance after 0122; candidate runs observed about 106–146 ms on some runs, with larger outliers. The 0131 large diagnostic host snapshots include heavy concurrent CPU jobs and are not qualified latency samples; 0134 supplies counterbalanced small-corpus phase attribution (CPU PSI near zero, but nonzero I/O PSI and active `zg` daemons), but no qualified production-size or end-to-end A/B. Treat these values as residual observations, not a theoretical minimum.

The 0130 native profile of the 43k bulk workload identifies the remaining work without evidence of another low-risk redundant operation: 412 staging batches / 90,340 staged docs; no segment rollover or FTS spill; FTS finish 1.116 s wall (0.363 s thread CPU), forward batch 0.772 / 0.412 s, scalar batch 0.314 / 0.284 s, vector batch 0.319 / 0.069 s, IDMap batch 0.041 / 0.040 s. These spans overlap and are not additive. The reported `segment_lock_wait` value (0.189 s / 563 calls) is **not** an isolated mutex wait: the timer starts before lazy scalar/FTS/doc-ID loading and ends after `seg_mtx_` acquisition. Exclude it from lock-contention claims; 0134 records the source call site and matched per-operation evidence. The separate `collection_lock_wait` was only 0.163 ms over 412 batches. IDMap is batched and materially smaller than representation work. FTS/forward/scalar/vector/IDMap work constructs required persisted indexes; there is no measured safe way to remove 80% of those stages. The many `ensure_sealed` calls included only one expensive `seal_indexes` pass, so the call count alone is not evidence of repeated sealing.

0121 remains separate: 4 MiB → 256 KiB reduces short-lived FlatStreamer capacity growth by 3,932,160 bytes per six-file add/modify; no stable latency gain was proven. Keep it for the demonstrated capacity reduction, not as a speed claim. No further patch is justified for ownership scans, IDMap, metadata rewrites, or lock lifecycle from current evidence; the measured lock/metadata costs are either small, durability-related, or not isolated enough to safely target.

## Decision / remaining blocker

Keep 0122 in the native patch stack and retain the Rust lifecycle/crash tests. The evidence supports a scoped, low-risk reduction of unselected writer-seal work with no demonstrated query, recovery, disk, or segment regression. The total native write-path cost floor and end-to-end latency gate remain unproven. A clean unprofiled A/B would require an uncontended window; unrelated builds were active and are outside this task's authority, so no further measurement was attempted. Do not claim that the global campaign is faster based on the contaminated pairs.

## Cleanup

The two task-owned synthetic scratch roots were deleted after their operation results, query canaries, host snapshots, model manifests, segment counts, and checksums were captured. Exact paths and byte counts are in `../cleanup.txt`. The baseline/candidate SDKs and Cargo target remain available for verification.


### 0134 follow-up

The matched small-corpus native profile isolates the 0122 win: baseline `writer_seal` is 92–111 ms per modify/delete optimize; candidate `writer_flush_for_preserve` is 1–2 μs, with selected phase-2 compaction remaining. See [receipt 0134](../../0134-matched-small-profile-20261226/README.md). The additional large uninstrumented attempts were contaminated or unstable, so they do not change the no-end-to-end-latency-claim status.
