# Application-level performance root-cause follow-up — 2026-12-25

This follows the absolute application lifecycle in [`application-level-performance-20261225.md`](application-level-performance-20261225.md). It does not implement an optimization, run an independent audit, or touch the canonical index.

## Conclusions

1. **The 334.6 s full-index result is not representative of the current production model.** That 1,213-entity run used `local/embeddinggemma-300m` (GGUF Q8, CPU). Reproducing that configuration took 319.1 s in the engine, of which the embedding stage alone accumulated 317.466 s (99.5%). The worktree's production-default configuration is `local/potion-code-16m-v2`, Model2Vec on CPU: the same-size synthetic workspace took 0.860 s in the engine; a 43,013-entity generated workspace took 3.498 s. These are one-run, synthetic measurements, not a production-data throughput guarantee.
2. **With Model2Vec, initial indexing is dominated by native commit/seal/optimize work rather than embedding.** On 43,013 entities, `index_prepare` was 0.756 s, `index_embedding` 0.258 s, `index_commit` 2.483 s, and `index_optimize` 1.893 s. These are named spans with overlap; do not add them as disjoint buckets. Forced fragment sealing alone was 1.272 s.
3. **Six-file incrementals write about 18–26 MiB at the daemon level, but retained index growth is only about 5.35 MiB for add/modify and 0.123 MiB for delete.** Across 1,213 and 43,013 entities, the byte counts and changed-component sizes are nearly the same. There is no evidence of a full-index-size-proportional rewrite through 43k entities. The dominant explanation is fixed native segment/metadata/seal/optimize work; exact physical write bytes cannot be attributed to individual files/components with the current instrumentation.
4. **The 649 MiB idle sample belongs to the EmbeddingGemma scratch run, not a production-default Model2Vec daemon.** Its stable PSS split was 338.3 MiB file-backed and 311.1 MiB anonymous. The 327.1 MB model mapping explains most file-backed residency. Allocator telemetry after indexing showed about 59 MiB in use and 98 MiB retained-free, with further anonymous runtime/native memory not isolated. A Model2Vec daemon after incremental work was 167.5 MiB PSS at 40 s idle; after a 43k full index, internal snapshots show about 308 MiB PSS and 293 MiB allocator retained-free. This points to workload-dependent allocator retention, not simply model weights; it does not establish a leak.
5. A **read-only candidate CLI query** against the existing 3.06 GB Ricons index succeeded in 2.37 s with refresh off. The inventory hash and 746-file/3,062,476,583-byte total were identical before and after. It is a single query with uncontrolled cache state, not a latency distribution.

## Model/backend representativeness

`receipts/0128-production-config-rootcause-20261225/run-configuration.json` records the candidate as `local/potion-code-16m-v2`, CPU, with model artifacts sourced from the existing `~/.zvec-grep-dogfood/models/model2vec` cache. The worktree catalog identifies this entry as Model2Vec (`crates/zg-engine/src/models/catalog/entries.rs`, around line 202). The slow reproduction used `local/embeddinggemma-300m`, a separate Llama.cpp/GGUF Q8 model (artifact SHA is recorded in the receipt).

The Ricons workspace manifest does **not** persist an embedding-model identifier. Therefore this confirms the current worktree's declared production default and the configuration used in the new Model2Vec run, but not the historical model used to create every existing index or every deployed daemon. The 334.6 s result should be retained as an EmbeddingGemma CPU result, not described as the production-default indexing time. The substitution was explicitly hard-coded by the assistant in the 0127 benchmark command; it was not user-approved and did not change source defaults or installed runtime. The fresh Potion-only rerun and command-level chronology are in [`potion-only-app-rerun-20261225.md`](potion-only-app-rerun-20261225.md).

## Full indexing: absolute application and engine timings

All rows below used generated Rust workspaces and the daemon/MCP application path for indexing. The 127-file Model2Vec and EmbeddingGemma datasets each contained 1,213 entities; the larger Model2Vec set contained 4,307 files and 43,013 entities. “Engine” is the API-reported index duration; “MCP wall” includes transport and application wait. Single run per condition.

| Model/config | Workload | Engine | MCP wall | `index_prepare` | `index_embedding` | `index_commit` | `index_optimize` | daemon `write_bytes` / retained index growth |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| EmbeddingGemma Q8, CPU (non-production) | 127 files / 1,213 entities | 319.138 s | 319.594 s | 38.2 ms | 317.466 s | 85.9 ms | 688.6 ms | 44.47 MB / 9.16 MB |
| Potion Model2Vec, CPU | 127 files / 1,213 entities | 0.860 s | 1.265 s | 20.5 ms | 5.9 ms | 56.4 ms | 624.0 ms | 43.40 MB / 9.18 MB |
| Potion Model2Vec, CPU | 4,307 files / 43,013 entities | 3.498 s | 4.032 s | 755.8 ms | 258.4 ms | 2.483 s | 1.893 s | 168.52 MB / 133.87 MB |

Selected attribution for the 43k Model2Vec run: scan 40.2 ms; source read 62.2 ms; extraction 401.4 ms; code parse 99.8 ms; AST walk 198.8 ms; entity emission 81.2 ms; fingerprint 112.1 ms. Forced fragment seal was 1.272 s, forced scalar seal 239.9 ms. `index_commit`, `index_streaming`, and `index_optimize` are stage spans with overlap, so the table is not an additive accounting identity.

The EmbeddingGemma profile contains 117 complete model-call spans (sum 310.454 s; median 2.56 s; maximum 3.96 s); the final profiler record was truncated during daemon shutdown. The engine counters still report 1,213 embedding requests/unique inputs and zero cross-file duplicate inputs. The complete batch counters are mostly 10 inputs per model call (range 10–16); admission wait summed to only 166 μs. This makes CPU embedding inference the clear cause of the 319–335 s result, not extraction or native optimization.

For Model2Vec at 43k entities, 174 batch calls covered 43,067 inputs across the initial index plus six-file add; 167 batches contained 250 inputs. The call-span total was 140.4 ms (median 0.75 ms). The separate tokenization and pool/normalize profile captured 165/174 batches before its tail was truncated: 377 ms tokenization and 559 ms pool/normalize accumulated worker time. Treat these substage totals as lower bounds, not wall time. Embedding is a small share of the 43k full-index run; native persistence/sealing/optimization is the remaining bottleneck.

## Incremental cost and storage-component attribution

The Model2Vec small and large workspaces were generated independently with the same per-file shape. Add indexed 54 entities; modify indexed 66 entities; delete removed six files. “Daemon writes” are `write_bytes` deltas over the internal `service_run_index_start` → `service_run_index_end` interval in `ZG_INDEX_RESOURCE_PROFILE`. “Retained delta” is the before/after index inventory size difference; it is not physical I/O.

| Base index | Operation | Engine | MCP wall | Daemon writes | Retained index delta | Largest component net growth |
|---:|---|---:|---:|---:|---:|---|
| 1,213 entities | add 6 / 54 entities | 279 ms | 545 ms | 19.08 MB | 5.615 MB | fragment store +5.39 MB; `index/files` +138 KB |
| 1,213 entities | modify 6 / 66 entities | 468 ms | 675 ms | 26.02 MB | 5.487 MB | fragment store +5.05 MB; `index/files` +129 KB |
| 1,213 entities | delete 6 | 345 ms | 458 ms | 18.36 MB | 129 KB | `index/files` +124 KB; fragment store +0.5 KB |
| 43,013 entities | add 6 / 54 entities | 251 ms | 1.411 s | 20.28 MB | 5.615 MB | fragment store +5.39 MB; `index/files` +138 KB |
| 43,013 entities | modify 6 / 66 entities | 644 ms | 1.015 s | 24.02 MB | 5.487 MB | fragment store +5.05 MB; `index/files` +130 KB |
| 43,013 entities | delete 6 | 378 ms | 1.404 s | 18.06 MB | 129 KB | `index/files` +123 KB; fragment store +0.5 KB |

The 43k operation timings show where time goes: add scanned 4,313 files in 23.3 ms, embedded 54 inputs in 0.6 ms, committed in 116.5 ms and optimized in 81.8 ms. Modify scanned in 24.1 ms, reconciled 60 existing entities in 46.9 ms, embedded six inputs in 1.5 ms, committed in 136.3 ms and optimized in 311.5 ms. Delete scanned in 27.6 ms, deleted stale files in 68.2 ms, and spent 281.8 ms in optimize (252.9 ms of that in optimize-files).

The fragment store accounts for nearly all retained growth on add/modify. Delete leaves almost no fragment-size change but still writes about 18 MiB and changes file/entity metadata plus `index/gc.cursor`; this is consistent with tombstone/metadata, RocksDB flush/seal and optimize work, rather than rewriting the corpus. Exact physical write bytes per storage component are not available from `/proc` because native writes may be mmap/writeback attributed; the component figures above are net file-size deltas only.

The old 0127 lifecycle reported 14.63/14.12/18.15 MB for add/modify/delete, but its add changed only six entities and its modify result was five files/55 entities. The 0128 synthetic Model2Vec run changed 54/66 entities. Those workloads are not byte-for-byte comparable; the repeated 1.2k-vs-43k results in the table are the valid size-scaling comparison. Large add ran in the initial daemon; large modify/delete resumed in a new daemon after a harness filename-format error, against the same scratch index.

## Idle memory and thread ownership

The 0127 40 s idle series was stable across nine samples: 649.4 MiB PSS, 653.8 MiB RSS, 338.3 MiB file-backed PSS, 311.1 MiB anonymous PSS, and 102 threads. That process was the EmbeddingGemma scratch lifecycle. In the 0128 EmbeddingGemma profile, the GGUF model mapping was 327,065,600 bytes; after index completion PSS was 590.9 MiB (334.1 MiB file-backed, 256.7 MiB anonymous), with allocator telemetry of 59.1 MB in-use and 97.9 MB retained-free. This supports a model-file plus anonymous runtime/native/allocator explanation; it does not partition all anonymous bytes exactly.

For the current Model2Vec candidate, the corrected daemon sample after the 43k index's incremental modify/delete was stable over 40 s: PSS 167.5 MiB (33.9 MiB file-backed, 133.6 MiB anonymous). Its 104 threads included three measurement-only profiler writers; the rest were 66 Tokio workers, 12 model-compute workers, 20 RocksDB workers, two cache threads, and the main thread. The full 43k indexing process's internal no-op snapshot was higher (307.9 MiB PSS, 278.1 MiB anonymous) and showed 293.1 MB allocator retained-free / 19.8 MB in-use. The incremental-only process showed 149.2 MB retained-free / 21.1 MB in-use. The roughly 144 MB retained-free difference aligns with the roughly 145 MB resident-anonymous difference; this is strong evidence of allocator retention after full indexing, not proof that every retained byte is reclaimable or unused.

The separate installed production daemon snapshot around the attempted read-only server query enumerated 102 threads: 70 Tokio, 16 RocksDB low-priority, 4 RocksDB high-priority, 8 model-compute, one watcher, one model-cache, one index-read-cache, and the main thread. Its PSS was about 259–260 MiB and `smaps_rollup` showed about 1.29 GiB swapped. This is a different process/configuration snapshot from the 649 MiB scratch measurement; PSS alone hides the swapped footprint. The original 649 MiB run did not record names per thread, so its exact 102-thread breakdown cannot be reconstructed retrospectively.

## Existing large-index read-only query

The successful run used the worktree candidate CLI in direct mode with refresh off against `/home/masis/itc/Ricons` (`.zvec-grep` inventory: 746 files, 3,062,476,583 bytes). Wall time was 2.370 s; stdout was 1,494 bytes; the before/after inventory hashes matched (`74f53f…bd0306`). No snippets or file paths were stored. This is a one-shot query with cache state uncontrolled and no result-count assertion. A separate legacy installed-daemon CLI attempt exited before producing a result; its unchanged index proves no write, but it is not a successful query measurement.

## Method corrections, limits, and remaining bottlenecks

- The first 0128 runner sampled its MCP stdio bridge PID for outer `process_delta`; those fields in the early JSON receipts are invalid for daemon CPU/I/O. The internal index-resource snapshots carry the daemon PID and were used for write-byte intervals. The large modify/delete rerun resolves and samples the actual daemon PID. This correction is preserved in `receipts/0128-production-config-rootcause-20261225/process-capture-caveat.md`.
- One run per condition, shared host, synthetic generated repositories, warm-copied model files. No repeated distribution, controlled device-cold query, real-data full indexing, or exact per-file physical-write trace. Do not extrapolate throughput linearly to the 3 GB real index.
- The internal stage timings overlap and the detailed profile's last records were truncated at daemon shutdown. We preserve complete records and explicitly label lower bounds above.
- The successful real-index query is one direct CLI request; it does not qualify daemon/MCP query latency or search quality. The previous synthetic lifecycle's MCP query results remain in the 0127 report.
- No optimization was accepted. Temporary source hooks used for attribution were reverted; source hashes match the recorded pre-hook hashes. The measurement-only patch, binaries' SHA, scripts, per-stage JSONL and results remain in the 0128 receipt. Scratch model copies and generated indexes are not evidence artifacts and are excluded from the commit.

### Ranking for any later, separately authorized optimization work

1. **Production-default full indexing at 43k:** native commit/fragment sealing/optimize (largest measured spans); investigate only with component-level physical I/O and matched cold/warm evidence.
2. **Incremental mutations:** fixed ~18–26 MiB daemon-write floor for six-file operations, with much smaller retained growth; focus on native seal/optimize/metadata attribution, not embedding.
3. **Idle memory:** distinguish allocator retained-free after full indexing from live model/native state; the Model2Vec artifact itself is only a small part of PSS. Thread count is dominated by fixed runtime and RocksDB pools, not per-query growth.
4. **Production data query:** one 2.37 s read-only CLI result is insufficient to rank query bottlenecks or make a cold/warm claim.
