# Receipt 0143 — repeated RocksDB default-CF flush

Status: **retain 0125 as a narrowly scoped source-level work elimination; no stable end-to-end latency or write-volume improvement is established.** This completes the component investigation, not the native write-path mission. Clean E2E qualification for 0122 remains pending. The user-directed 180-second watcher is stopped; PSI/load are telemetry only.

## Source evidence and patch

Pinned RocksDB 8.1.1 defines `DB::Flush(options, ColumnFamilyHandle*)` as a single-CF flush; the no-argument overload forwards to `DefaultColumnFamily()`. `RocksdbContext::create/open` puts the default CF in `cf_handles_`, and create/drop/reset keep that vector current. `flush_unlocked()` awaits a flush for every handle and then repeats the default-CF flush through the no-argument overload. `FlushOptions.wait` defaults true and `atomic_flush` is false. Patch 0125 removes only the trailing no-argument call; the per-handle flush/error path and all WAL, IDMap, tombstone, metadata and publication behavior remain unchanged.

The close-lifecycle question was followed up in receipt 0144 with spans around Rust `storage_close`, native `CollectionImpl::close_internal/close_unsafe`, `RocksdbContext::close`, and nested IDMap close flushes. The ordinary close-time Collection flush pass was 0.10–0.22 ms across four collections; IDMap's nested RocksDB close flush was 6.7–9.1 μs. Full native destructor teardown was 7.24 ms across six collections in the incremental trace, with no material rollover-builder or lock wait. This is not enough ROI to suppress close flushes or change durability/error behavior; no such patch was made.

## Build and correctness

- Baseline SDK: round73/0124, `libzvec_c_api.so` SHA-256 `43af095885fe0c8a85e47211651d68d0ab7b651960f0718483687fe4ccaefe31`.
- Candidate SDK: round74/0125, SHA-256 `db7eb58fb704ac221d0745b11c749fe7687b436f9cf734b01274b7dda2969e11`; stamp `linux-x86_64-c61f623c73233a2c09826570a0d5f59e073969e651151a0d6dd5c6efc0cfbcc8`. Both native verification commands passed. Runtime loader trace for the candidate suite maps the exact round74 library. After the test run, the stored patch was normalized to zero context (same removed call and same added code); dry-run application passed and the existing identical library was restamped without relinking. The library SHA is unchanged.
- Exact-SDK serial `zg-engine` suite: **914 passed, 0 failed, 33 ignored**. The test binary includes `targeted_optimize_recovers_preserved_writer_after_process_kill`; query/tombstone/reopen coverage is also present. Candidate/baseline query canaries in the 0143 pair1/2 runs passed.
- Same Rust release binary in all measured arms: SHA-256 `bce022df6af92ff0db9469e50ebce3e705922456bd521ab74550c64fea739dfe`.
- Model/workload: production-default `local/potion-code-16m-v2` / Model2Vec / CPU; 4,307 source files, 10,892,764 bytes, manifest SHA-256 `e4a9b1beea50348ca25b903c839864a4ee07b16f0741f02a1dae2ee91c0accf3`. Four counterbalanced pairs were run (candidate→baseline, baseline→candidate, repeated); no quiet-window gate was used. Host load average was approximately 3.98–6.14 and was retained as measurement-quality telemetry.

## Matched results

Values below are candidate-minus-baseline. Positive means candidate slower. Native flush stage spans can include I/O waits and are not exclusive of whole-operation wall time.

| Pair | Order | Initial MCP wall | Restart/add MCP wall | IDMap flush stage | Inverted-indexer flush stage | Restart/add `storage_close` |
|---|---|---:|---:|---:|---:|---:|
| 1 | C→B | +199.9 ms | −753.6 ms | +10.46 ms | +8.58 ms | −230.1 ms |
| 2 | B→C | +46.8 ms | +112.2 ms | +2.81 ms | +59.79 ms | −54.9 ms |
| 3 | C→B | +1,131.1 ms | +54.8 ms | +18.43 ms | +18.41 ms | +13.8 ms |
| 4 | B→C | −140.6 ms | −57.8 ms | −3.55 ms | +2.17 ms | −7.3 ms |

The median paired restart/add MCP delta is about **−1.5 ms**; only two of four arms are faster. The incremental close substage is shorter in three of four pairs (median paired delta **−31.1 ms**), but write-volume counters are similar and host load is nontrivial. IDMap stage time is slower in three of four pairs; inverted-indexer wall time is slower in all four while thread-CPU deltas remain mixed. Thus the close-stage trend is not enough to claim that 0125 caused an end-to-end improvement. Keep it only because source/API evidence proves the removed call duplicates a completed awaited default-CF flush and the patch changes no persisted rows.

Each arm's post-restart operation added exactly one file, had zero failures, and retained all 4,307 prior files unchanged. No result-count, query, or lifecycle regression appeared. The close-stage process counters are in the raw `index-resources.jsonl` files; they show roughly 5.3–5.6 MB `write_bytes` versus about 0.817 MB `wchar` on these incremental closes, with no systematic candidate reduction.

## Cost floor and accounting interpretation

The 0130 large profile's top-level native spans include 2.150 s `collection_optimize`, 1.630 s `segment_finalize/ensure_sealed`, and 0.749 s `collection_flush`. These overlap and must not be summed. One large fragments segment accounts for about 1.116 s of FTS sealing and 1.262 s of `drain_rollover_phase2`; the drain span overlaps the worker's seal span and consumes only about 45 μs thread CPU in that example. It is a wait for required asynchronous index construction, not 1.262 s of independent idle work. Repeated clean collection flushes are sub-millisecond; the expensive flushes correspond to dirty stores. Receipt 0144 answers the close-flush follow-up: native close-time flush and teardown are small, while the 77–227 ms Rust `storage_close` boundary is not explained by those native spans. The remaining wall time is in broader Store integrity/trust-record work or related I/O; its exact allocation was not established here. Do not delete the rollover wait or required FTS/scalar sealing.

Two distinct accounting discrepancies must not be conflated:

1. The 0130 process `write_bytes` exceeded the traced `write`/`writev` payload by about 12.6 MB. `write_bytes` is process-attributed storage I/O; `wchar`/strace count bytes supplied to write-like syscalls. The old trace did not include mmap dirties or all delayed writeback. A Flat/Proxima mapped file was also extended with `ftruncate`, but that does not prove it accounts for the full gap. The most plausible explanation is mapped-page/delayed writeback; exact attribution remains unproven and is not an optimization target absent evidence.
2. `staging_docs` (C++ `docs.size()` at fresh-stage write) and Rust `native_rows` (queue accounting of entity rows, fragment rows, file row and possible directory rows) are different units, not physical byte totals. Their difference is not evidence of lost or duplicate disk writes.

## Disposition and next step

Keep 0125 in the ordered patch stack as redundant-call elimination, with **no throughput, E2E latency, or physical-write reduction claim**. Receipt 0144 closes the proposed native close-flush investigation without a patch: measured close work is too small to justify changing durability/error paths. Mission remains open; the clean 0122 end-to-end qualification remains pending, and the next work should continue on other measured commit/finalize costs rather than waiting on a quiet window.
