# Receipt 0147 — cumulative native-stack ABBA (no host gate)

**Question:** how does the current native stack (0122–0125) compare with the 0121 baseline over the lifecycle workload, including fresh indexing and repeated incremental operations?

**Disposition:** correctness and runtime identity pass. One low-I/O pair favors the cumulative candidate by 101.5 ms summed reply time over the four operations, but the reversed pair overlaps a sudden I/O-pressure spike and a `kaggle kernels status` process. Do not treat this as a stable end-to-end result. The cumulative candidate's targeted optimize-file stage was 180.3 ms lower across modify+delete in pair16; pair17 is contaminated. No host/PSI/process gate was used.

## Method and identity

The corrected retry completed four arms, order baseline → candidate → candidate → baseline. Each arm ran the same 4,300-argument generated workspace (4,307 indexed files), then add, modify, delete, restart/query checks. The same pinned Rust `zg` release binary was used throughout: SHA-256 `bce022df6af92ff0db9469e50ebce3e705922456bd521ab74550c64fea739dfe`. The binary contains the 0142 Rust queued-accounting change in both sides.

- Baseline: round66 SDK, SHA-256 `c5f6d8ee2c129d1281b27f31b55974c2d6a0f80f9d6d46707f80928d6f95467f` (0121 stack).
- Candidate: round74 SDK, SHA-256 `db7eb58fb704ac221d0745b11c749fe7687b436f9cf734b01274b7dda2969e11` (0121–0125 stack).
- `native/build.sh --check` passed for both SDKs before the run. Per-arm `/proc/<pid>/maps` confirms each expected SDK actually loaded; analyzer reports `identity_all_ok=true`.
- Model payload and source manifests match. All live and post-restart query canaries pass in all four arms.
- The first launch attempt is preserved under `launch1-*`: all four arms exited before workload because the copied shell script pointed at the old runner filename. No scratch/workload was created. The runner path was corrected, fresh pair16/pair17 names used, and all four retry arms exited 0. The analysis script was also corrected to accept the initial operation's null mutation metadata; source result files were not changed.

## Results

Pair16 was the lower-I/O pair (CPU PSI 0.00%, I/O avg10 approximately 0.00–0.69%). Candidate minus baseline reply-wall deltas:

| Operation | Baseline reply | Candidate reply | Δ | Relevant stage Δ |
|---|---:|---:|---:|---:|
| initial | 2,788.8 ms | 2,691.5 ms | −97.4 ms | `index_commit` −185.6 ms; `index_streaming` −91.0 ms |
| add | 594.6 ms | 607.4 ms | +12.7 ms | mixed; `index_optimize` +7.7 ms |
| modify | 732.3 ms | 771.9 ms | +39.6 ms | `index_optimize_files` **−72.0 ms** |
| delete | 587.7 ms | 531.1 ms | −56.6 ms | `index_optimize_files` **−108.3 ms** |
| **sum (not a statistical estimate)** | **4,703.4 ms** | **4,601.9 ms** | **−101.5 ms (−2.16%)** | |

The summed row is a single paired point estimate only. In pair16, modify+delete `index_optimize_files` totals were 434.1 ms baseline and 253.8 ms candidate (−180.3 ms). This is consistent with the 0122 targeted-seal elimination evidence, but other stage deltas offset some end-to-end savings.

Pair17 is not a causal pair: during candidate operations, I/O PSI avg10 jumped from 0.54% to 3.04%; a `kaggle kernels status` process at 91% CPU was captured. I/O PSI later reached 4.62% during the baseline arm. Candidate reply deltas were +496.7 ms initial, +1,045.0 ms add, +1,397.8 ms modify, +1,014.1 ms delete. These large order-linked changes are recorded, not interpreted as a candidate regression or improvement.

Inventory file counts were identical by operation in every arm: 0→179→229→272→295. The initial index total differed by only 1–2 bytes; subsequent net inventory sizes matched exactly. No excess segment/file accumulation was observed in this short cycle. PSS was higher on the candidate side, but pair17's values (up to +70 MiB) coincide with high I/O pressure; pair16 deltas were +1.3, +14.3, +4.5, and +6.7 MiB for initial/add/modify/delete. Treat memory as a real trade-off, not a neutral result; longer-run retention is not established.

## Cost-floor interpretation

- Fresh-empty IDMap preflight has a separate matched component estimate: 79.114 ms baseline → 30.891 ms with 0123 → 28.450 ms with 0124. Approximately 50.7 ms is removed from that measured stage; the residual pending-overlay work remains necessary. The 0124 allocation estimate is ~99.54% fewer temporary lookup-buffer constructions, while its measured stage saving is 5.774 ms. These are separate receipts and not a matched full-stack floor.
- Targeted `index_optimize_files` pair16 showed 434.1→253.8 ms across modify+delete; 0122 directly reduces the unselected seal subspan from 127–360 ms to 1.2–1.5 μs (0133). The full stage still contains required selected compaction/finalization work.
- The cumulative lifecycle pair16 point (4.703→4.602 s) is a rough observed achievable point, not a stable whole-path floor. Pair17 contamination prevents a reliable global E2E estimate or claim that the 80%-of-avoidable-work target is met for total indexing.
- 0121 is retained for lower FlatStreamer logical-capacity growth, not a latency claim. 0125 removes a duplicate default-CF flush call structurally; no physical-write or robust latency reduction is attributed to it. 0142 removes duplicate queue accounting traversals in release builds; no E2E latency gain is claimed.

The original native profile's large seal/rollover spans include required FTS/scalar construction and waits for async rollover work; they are not all removable. The observed 12.6 MB difference between process `write_bytes` and traced `wchar` remains unattributed. mmap/page-cache writeback and kernel accounting may contribute, but no missing syscall path or redundant write was proven; it is not a basis for suppressing durability work.

Receipt 0144 measured Rust `storage_close` at 77–227 ms while the four native `Collection::flush` calls within it totaled only 0.097–0.222 ms. Source inspection shows the residual is the post-write verification/trust path: `files.list()`, `directories.load()`, `fragments.verify_storage()` (opens/verifies native collections), dropping native state, then `health::write()` (schema read plus `.ipc`/`.sst` path/size/mtime fingerprint and atomic trust-record rename). That check is deliberately required before the next session can trust the index and skip a full probe. Its substage allocation is not measured, and no redundant step is established; no patch was made. Native close-time flush and no-op/finalize paths remain unchanged for durability/low ROI (0144–0145).

`analysis.json`, `analyze-0147.py`, the no-gate runner, exact SDK maps, per-arm host/process snapshots, and the preserved first-launch failure are included. This is not a clean full-stack E2E qualification.
