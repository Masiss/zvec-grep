# Receipt 0140 — 0123 IDMap preflight component + reopen diagnostic

Status: **component improvement supported; whole-operation latency unqualified**. This receipt extends 0139 and does not close clean E2E qualification or the wider native write-path mission.

## Protocol and identities

- Two paired runs over identical generated source manifests (4,307 files, 10,892,764 source bytes, manifest SHA-256 `e4a9b1beea50348ca25b903c839864a4ee07b16f0741f02a1dae2ee91c0accf3`). Pair 1 order: candidate 0123 then baseline 0122; pair 2 reverses that order.
- Each arm: initial fresh index, graceful daemon stop, daemon restart, add one synthetic file, verify 4,307 unchanged files and no failures. Pair 2 then ran an FTS query against that added file on both SDKs.
- Model: `local/potion-code-16m-v2`, CPU, source tree hash `ae0ef035fa13063996e9860abc0b2a9e5072e77c4987f0c5d6f3e16e7ab71401` (production configuration retained).
- Baseline SDK SHA-256 `950f21ce721b45fc9ff8a9e3823116777018d6755edf98aa44230c9af58c3cc6`; candidate SDK SHA-256 `4404788131a018ed302c8c431366ac77b81e8020a95661006bd1dd28f80c5fc9`. Both runtime mappings are captured in per-arm receipts.
- No quiet-window gate was used. CPU/I/O/memory PSI and process state are retained as telemetry. No canonical dataset or index was copied.

## Paired component result

Both arms recorded exactly 412 `staging_id_preflight` calls. Candidate values were stable across order (30.081–31.702 ms wall; 29.967–31.456 ms thread CPU), while baseline was 73.909–84.319 ms wall and 72.719–83.920 ms CPU. Mean wall reduction was **48.222 ms (61.0%)** and mean thread-CPU reduction was **47.608 ms (60.8%)**. See `aggregate-comparison.json` (reproducible via `analyze-0140.py`) and the two raw `results.json` files.

The candidate branch avoids RocksDB read probes only while a newly created IDMap is known empty. Pending-map checks remain, so this is a reduction of the preflight stage, not elimination of the entire stage. The repeated component result in both execution orders plus source-path evidence supports the causal fast path. It does not establish the exact 80%-of-avoidable-work convergence target for the complete write lifecycle.

## Whole-operation and open/finalize caveats

Observed fresh-index MCP wall times were 5.739 s candidate vs 4.844 s baseline in pair 1, and 5.893 s candidate vs 5.456 s baseline in pair 2. Candidate was slower in both exploratory pairs. Stage attribution is not stable: pair 1 candidate commit/stream/finalize were all slower; pair 2 candidate commit/stream were faster but forced fragment/scalar sealing was slower. These hundreds-of-milliseconds differences are outside the 0123 read-skip and vary with phase/order/host state. Therefore neither a latency win nor a stable regression is accepted from these two pairs.

The writable `storage_opened` detail was 285.6/272.1 ms (candidate/baseline) in pair 1 and 293.5/315.6 ms in pair 2. For the one-file post-restart write it was 98.5/69.0 ms in pair 1 and 248.3/76.3 ms in pair 2; pair-2 candidate pre-run I/O PSI avg10 was 0.80% vs baseline 0.17%. These values are order/host-sensitive and not attributable to the atomic empty-state field. The incremental operation had zero `staging_id_preflight` calls, so it did not use the optimization.

## Restart, query, and storage evidence

- Both post-restart writes added exactly one file, left 4,307 unchanged, and had zero failures. `query-canaries.json` records the exact SDK mapping and successful FTS hit for `incremental-diagnostic-0140.md` on candidate and baseline.
- Final index inventories each had 221 files. The `index/fragments_bf8b` component had 79 files on every arm. Pair 2 total bytes differed by one byte (candidate 133,166,174; baseline 133,166,173); pair 1 differed by 531 bytes. This small diagnostic found no extra fragment-file accumulation from 0123, but does not prove long-run maintenance behavior.
- Disk summary: `disk-layout-summary.json`. Query canary source: `run-0140-query-canary.py` (requires scratch workspaces still present). Raw host snapshots and resource profiles are retained under this receipt.
- Memory snapshots are similarly inconclusive: at `storage_close_start`, candidate/baseline PSS was 515.6/495.7 MiB in pair 1 and 527.2/527.2 MiB in pair 2; `VmHWM` was 537.2/512.8 MiB and 546.6/543.1 MiB. After heap trim, PSS was 286.6/235.6 MiB and 273.5/259.0 MiB. These allocator/host-sensitive samples do not establish memory neutrality or a stable regression; the atomic state itself is one field per IDMap. No additional memory acceptance claim is made.

## Scope

Clean end-to-end qualification remains pending. The prior 180-second watcher was explicitly stopped; this receipt does not install another watcher or PSI gate. Continue investigating remaining measured collection/segment, IDMap/RocksDB, commit/finalize, ownership, and lifecycle costs. Do not report campaign convergence from this component result.
