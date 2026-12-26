# Receipt 0148 — native write-path convergence assessment

## Decision

The native write-side has **converged at the evidence-backed component level**, not at the level of a stable full-indexing latency claim. Keep the narrow work-elimination changes because they remove directly identified redundant work, retain correctness/recovery behavior, and do not create measurable index-file/segment growth in the exercised lifecycle. Do not promote a global speedup or claim the full 80%-of-avoidable-work target has been measured: the only low-I/O cumulative lifecycle pair is one observation, and the reversed pair is contaminated.

A clean full-stack E2E qualification remains pending as evidence, not as an execution gate. No quiet-window watcher is active or required to continue the mission.

## Component floors and observed savings

| Component | Baseline / current candidate | Estimated achievable floor | Decision |
|---|---|---|---|
| Fresh empty-IDMap preflight (412 calls, 90,340 rows) | 79.114 ms → 30.891 ms (0123) → 28.450 ms (0124) | ~28.45 ms pending-overlay work, needed for duplicate semantics | ~50.7 ms removed; ~64.0% of baseline; this component clears its 80%-of-estimated-avoidable target. Cross-receipt estimate, not a single matched full-stack pair. |
| Unselected writer seal during targeted optimize | 127–360 ms → 1.2–1.5 μs (0122) | ~1.2–1.5 μs for the identified subspan | Essentially all measured avoidable work in this subspan removed. This is not the whole optimize stage. |
| Cumulative initial/add/modify/delete lifecycle, 4,307 files, pair16 | 4,703.4 ms → 4,601.9 ms summed reply wall (one pair, −101.5 ms/−2.16%) | No reliable global floor established | Point estimate only. Pair17 candidate was +0.5–1.4 s per op during I/O PSI up to 3.04% and a concurrent 91%-CPU `kaggle kernels status`; do not attribute it to the candidate. |
| Modify+delete `index_optimize_files`, pair16 | 434.1 ms → 253.8 ms (−180.3 ms) | Remaining 253.8 ms contains required selected compaction/finalization | Supports target-stage work removal; pair17 is unusable for causal comparison. |
| Rust `storage_close` | 77–227 ms boundary; native Collection flush inside it 0.097–0.222 ms | Not a removable native flush floor | Source shows post-write file/directory/native-storage verification plus a post-drop fingerprint/trust record. No redundant step is proven. |

The structured calculations and caveats are in `cost-floor.json`. The native profile's 2.150 s `collection_optimize`, 1.630 s `segment_finalize/ensure_sealed`, and 0.749 s `collection_flush` are overlapping spans, not additive. Large FTS seal/rollover waits include required index construction and asynchronous rollover work. The observed process `write_bytes` versus traced `wchar` discrepancy (~12.6 MB) is unattributed; mmap/page-cache/kernel accounting may contribute, but it does not prove redundant writes.

## Change decisions

- **0121:** retain for measured FlatStreamer reservation/capacity reduction only; no stable latency claim.
- **0122:** retain; direct unselected-seal span is nearly eliminated and the target optimize stage improved in 0146 and the low-I/O pair16 of 0147. Record +6–24 MiB observed PSS in 0146; no index-inventory growth. Do not claim stable whole-operation latency.
- **0123/0124:** retain as fresh-empty-IDMap optimizations; existing/reopened databases preserve conservative RocksDB lookups. Exact-SDK test suites and fresh/reopen/restart canaries pass. No long-run maintenance-debt claim beyond the exercised repeated lifecycle.
- **0125:** retain the source-proven duplicate default-CF flush removal; no robust independent E2E or physical-write reduction is claimed.
- **0142 queue accounting:** retain the release-only redundant scan removal; no E2E latency claim.
- **No patch:** keep close-time flush/error semantics, low-ROI no-op finalize paths, and health/trust verification. These protect durability or next-open integrity; the available evidence does not establish redundant work.

## Verification and remaining limits

- Exact SDK `round74` serial `zg-engine`: **914 passed, 0 failed, 33 ignored**; crash/reopen, tombstone, subsequent-write and finalization coverage is in the test receipt.
- 0147 cumulative stack arms verified exact SDK mappings, model payload parity, paired source manifests, live/post-restart query canaries, and stable index file counts (0→179→229→272→295).
- 0146/0147 are no-gate runs: telemetry was recorded, not used to decide whether execution could start. 0147's first launch failure and corrected retry are preserved.
- Global baseline-to-candidate latency, memory under long-running production workload, and an all-operations theoretical floor remain unqualified. The campaign conclusion is limited to the component evidence above.
