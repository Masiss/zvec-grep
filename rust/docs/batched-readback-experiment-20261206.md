# Batched manifest readback and incremental embedding reuse — 2026-12-06

**Status: DONE (exploratory experiment).** Batched readback, exact telemetry, incremental reuse A/B, and the full-size Ricons profile are complete. The candidate run succeeded with zero file failures and exact 732,907-row readback counters. It did **not** demonstrate a speedup: observed full-run wall time was 25:25 versus 22:51.9 for baseline, but the candidate started under much higher I/O pressure and lower available RAM, so the difference is not attributable to batching. No performance qualification or general speedup claim is made. I removed only the old Cargo `debug/deps` cache after inventory; it measured 17.57 GiB Btrfs-exclusive, and `df` reported 63 GiB free afterward.

## Implementation and correctness

The indexing commit path now stages a batch of per-file canonical replacements, reads stored vectors in batches, and only then publishes each file's manifest. Readback keys retain `(file_id, model, fragment_id)` ownership; only rows returned with an exact requested owner are accepted. Fingerprints are still computed from decoded stored vectors, not the pre-storage embedding. If readback fails, canonical indexing remains committed but the affected manifests are published without reuse evidence. Existing per-file failure/publication behavior remains covered by the regression tests.

Readback telemetry reports elapsed time at the whole-readback, store-call, and native-fetch layers, plus explicit storage/native call counts and requested, returned, owner-matched, and fingerprinted row counts. The aggregate `index_reconcile_manifest_readback` count is defined as logical storage-batch calls; native fetch calls are separate. A post-profile correction fixed that aggregate count's meaning; the raw run receipts retain the explicit storage/native counters.

## Incremental reuse A/B

Both arms started from separate copy-on-write clones of the same frozen Ricons index and applied the same frozen 200-file edit set. The only arm difference was `ZVEC_GREP_DISABLE_EMBEDDING_REUSE=1` in the disabled arm. Both used the same candidate binary, pinned model/runtime, and data. Each arm ran once.

| Measure | Reuse enabled | Reuse disabled |
|---|---:|---:|
| External wall (`/usr/bin/time`) | 10.77 s | 23.50 s |
| Pipeline result duration | 9.432 s | 21.028 s |
| Files scanned / modified / unchanged | 16,848 / 200 / 16,648 | 16,848 / 200 / 16,648 |
| Failed files / entities created | 0 / 2,166 | 0 / 2,166 |
| Embedding stage | 0.038 s | 8.713 s |
| Reuse-vector fetch stage | 2,251 vectors; 1.069 s | 0 vectors; 0 s |
| Requested fragment embedding inputs | 200 | 2,451 |
| Unique model inputs / cross-file duplicates | 200 / 0 | 1,788 / 658 |
| Peak RSS | 1,039,068 KiB | 1,020,696 KiB |

The observed wall difference is **12.73 s (54%)** in favor of reuse. The more direct stage comparison is 8.675 s less embedding time; after charging the reuse arm's 1.069 s vector-fetch overhead, the measured embedding-plus-reuse stages differ by about **7.61 s**. These are one-shot results, not a qualified general estimate.

The wall-time A/B is materially confounded by host I/O: before the enabled run, I/O PSI `some/full` avg10 was 0.03/0.03 and load average 1.30; before disabled, it was 0.47/0.41 and load average 2.98. Correspondingly, scan time differed (4.637 s vs 10.590 s). Do not attribute the entire 12.73 s wall delta to embedding reuse. No repeat was made just to improve the estimate.

## Batched readback telemetry

Both arms read back and fingerprinted the same 2,451 rows, with 2,451 returned and owner-matched:

| Counter | Reuse enabled | Reuse disabled |
|---|---:|---:|
| Logical store readback calls | 1 | 10 |
| Native fetch calls | 3 | 10 |
| Total readback elapsed | 200 ms | 388 ms |
| Store-call elapsed | 135 ms | 280 ms |
| Native-fetch elapsed | 109 ms | 232 ms |
| Rows requested / returned / matched / fingerprinted | 2,451 / 2,451 / 2,451 / 2,451 | 2,451 / 2,451 / 2,451 / 2,451 |

The pre-change implementation called the readback path per file, so the 200 successful changed files would structurally require 200 logical calls; this is inferred from the old call path, which was not rerun. The measured new path used 1 or 10 calls, depending on batch composition. Readback is necessary in both arms to preserve fingerprints of the stored representation.

## Full-scale Ricons profile

The batched candidate rebuilt the same frozen Ricons corpus at concurrency 2. It indexed **16,848 files / 641,709 entities**, with **0 failed files**. The produced index occupied **2.38 GiB Btrfs-exclusive**. The source tree was reverified afterward: all 29,393 manifest files retained their SHA-256 values; baseline and original Ricons indexes were untouched.

| Measure | Existing baseline | Batched candidate |
|---|---:|---:|
| External wall | 22:51.90 | 25:25.08 |
| User + system CPU | 2,668.46 s | 3,023.44 s |
| Peak RSS | 3,625,708 KiB | 3,123,384 KiB |
| Readback elapsed | 108.34 s | 119.75 s |
| Manifest publish | 68.69 s | 69.00 s |

The candidate telemetry counted **1,804 logical storage readback calls**, **2,054 native fetch calls**, and **732,907 rows requested, returned, owner-matched, and fingerprinted**. Readback subtimers were 90.97 s at the storage layer and 77.26 s in native fetch; they overlap and must not be added. The old baseline's readback count was zero because that build lacked the new call/row telemetry; this is not evidence that it made zero calls.

The candidate was **11.2% slower wall** and **10.5% slower in measured readback time** in this single run. Pre-run I/O PSI avg10 (`some/full`) was **1.57/1.15** for candidate versus **0.06/0.04** for baseline; available RAM was **2.2 GiB vs 6.4 GiB**. Therefore the observed slowdown is confounded, and this experiment does not show that batching improves end-to-end performance. It does establish that batched ownership/fingerprint readback processes the full corpus with exact row counters and no file failures.

Machine-readable comparison: `/home/masis/.cache/zvec-grep/batched-readback-20261206/full-scale-comparison-v1.json`. Raw profile and time/host receipts are under `/home/masis/.cache/zvec-grep/batched-readback-20261206/full-scale-batched-v1/`.

## Verification

- Full serial `zg-engine` library suite: **824 passed, 0 failed, 28 ignored**, finished in 165.49 s. It ran before the final telemetry count-semantics correction below.
- Final telemetry semantics regression after that correction: **1 passed** (`readback_telemetry_reports_calls_rows_and_nested_durations`).
- `cargo fmt --all -- --check` and `git diff --check`: passed.
- Regression coverage includes cross-file owner scoping, exact readback counters, readback-error fallback, and stale-sidecar rejection after failed publication.

## Scope and evidence

- Experimental worktree: `/home/masis/src/zvec-grep-batched-readback-20261206`, branch `experiment/batched-readback-20261206`, based on `3fd2ae8c`.
- Code changes are uncommitted and limited to seven `zg-engine` pipeline/storage files.
- Frozen plan/edit set, run script, copied input roots, host snapshots, `/usr/bin/time` receipts, profile JSON, logs, and hashes are under `/home/masis/.cache/zvec-grep/batched-readback-20261206/`.
- The incremental edit-set SHA-256 is `e2c2eda92d63fc05933218bd446173be4a7cd334403f8749418ca27703de65a0`; source Ricons manifest SHA-256 is `445c73855b958ce73b57bb0ca5ff35a57e4400892daba33387718abf08a6b644`.
- Cleanup receipts are in `/home/masis/.cache/zvec-grep/batched-readback-20261206/legacy-debug-deps-cleanup-{pre,post}.json`. Only `/home/masis/.cache/zvec-grep/rust-target-recovered-20261105/debug/deps` was removed; `debug/build` (including native outputs), source trees, reports, and receipts were preserved.
- The full-scale candidate root was prepared under `/home/masis/.cache/zvec-grep/batched-readback-20261206/full-scale-batched-v1/root`; all 29,393 frozen source files were SHA-256 verified before and after indexing. The existing profile root and `/home/masis/itc/Ricons/.zvec-grep/index` were untouched. Candidate profile hash: `4af9ac024192b0865ed0375245e1d2b5f1a9324df3035f037b3a144832d3c7b2`; `/usr/bin/time` and host receipts are in the same run directory.

The incremental A/B supports a substantial reuse benefit on this 200-file edit set, while the full-scale run confirms batched readback correctness and exact telemetry. Neither the one-shot incremental comparison nor the host-confounded full-scale comparison qualifies a general performance claim; batching's speed effect remains inconclusive.
