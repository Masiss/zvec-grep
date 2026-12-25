# Potion-only application lifecycle rerun — 2026-12-25

## Model-choice correction

The earlier 0127 run did **not** inherit Potion or a production setting. Its initial-index command explicitly passed `--embedding local/embeddinggemma-300m --device cpu` (`receipts/0127-application-level-lifecycle-20261225/initial-index.time`); the same model was hard-coded for its no-op and incremental CLI requests (`run-post-index.py:176–177`, `run-incremental-remaining.py:61`). I made that test choice because a local Q8 GGUF artifact was already available and I mistakenly treated it as a representative CPU model. That was not a user decision, not a source/default change, and not an installed-runtime change. It was an unjustified substitution for this work, and I should have used Potion or asked before choosing a different model. The 0128 Gemma reproduction was also my diagnostic choice, not a decision by the user.

The worktree's current intended model remains `local/potion-code-16m-v2` (Model2Vec). This fresh run explicitly used that model and CPU for every indexing operation. Final workspace status reports `provider=local`, `model=potion-code-16m-v2`, dimension 256, state ready. No Gemma artifact was read or copied for this run.

## Workload and method

Fresh generated scratch workspace, same generator and same shape as the earlier lifecycle: 127 indexed files and 1,213 entities. The generator output matched (`initial_files=126`, `initial_rust_files=125`, `generated_bytes=312738`). The run exercised candidate CLI daemon + public MCP indexing, five repeated post-index searches, unchanged index, add/modify/delete, query after each mutation, 40 s idle, shutdown/restart, and a first query after restart. Scratch and the Potion model copy were under the worktree receipt directory; no canonical index or installed runtime was touched.

The candidate binary is the existing measurement-instrumented build recorded in `run-configuration.json`; its profiling overhead is not separately calibrated. One run only, shared host. Host affinity was CPUs 0–19; load average was 1.37/1.69/2.01 before and 1.79/1.76/2.02 after, CPU and memory PSI `avg10=0`, with an existing installed `zg` process around 108% CPU in both host snapshots. Treat small latency differences as descriptive, not a formal speedup claim.

## Results

| Operation | Engine duration | MCP wall | Entities | daemon `write_bytes` | retained index growth |
|---|---:|---:|---:|---:|---:|
| Initial | 847.867 ms | 1,197.961 ms | 1,213 | 44,421,120 B | 9,182,304 B |
| Unchanged | 3.689 ms | 28.663 ms | 0 | 28,672 B | 0 B |
| Add 6 files | 244.252 ms | 540.914 ms | 54 | 18,026,496 B | 5,615,049 B |
| Modify 6 files | 493.154 ms | 731.536 ms | 66 | 26,603,520 B | 5,491,764 B |
| Delete 6 files | 407.485 ms | 590.314 ms | 0 | 19,070,976 B | 128,914 B |

Initial indexing attribution: scan 3.183 ms, prepare 15.462 ms, embedding 5.910 ms, commit 81.947 ms, streaming 207.627 ms, optimize 615.507 ms; forced fragment seal 259.212 ms and scalar seal 248.078 ms. These profiler spans overlap and are not additive. This rerun again indicates that at 1,213 entities, Model2Vec embedding is not the dominant indexing cost; native persistence/optimize dominates.

Incremental write bytes remain much larger than retained size growth. The add/modify deltas are mostly new fragment data (5.39 MB / 5.29 MB respectively); delete retains only about 129 KB while writing about 19.1 MB. This matches the earlier size-scaling evidence but is not a per-component physical-I/O attribution.

Queries: first post-index query 42.361 ms; five repeats 17.806–22.923 ms, median 21.039 ms. Post-add/modify/delete query walls were 48.048/34.973/61.307 ms. Restart-to-first-query was 291.024 ms (the query RPC itself 174.465 ms). A separate raw-response check after restart took 160.461 ms and returned `freshness: fresh` with five hits. No controlled cold-query eviction was performed.

After 40 s idle, daemon PSS was 413,746 KiB (404.0 MiB): 370.6 MiB anonymous and 33.4 MiB file-backed; RSS 421.9 MiB, swap 0. PSS changed by only 64 KiB over the interval. The final sample showed 104 threads (66 Tokio, 12 model-compute, 20 RocksDB, 3 profiler-writer, 2 cache, 1 main); transient notifier/runtime threads made the first idle sample higher. This is below the earlier 649 MiB EmbeddingGemma scratch observation but still includes measurement writers and allocator/runtime retention.

## Comparison and limits

The previous Gemma run reported 334.607 s engine / 334.95 s wall for the same 127 indexed files and 1,213 entities. This Potion run is about 395× faster by engine duration, but this is a **cross-model descriptive comparison**, not a controlled model A/B: build instrumentation and host conditions differ, and the work should not have used Gemma as its primary configuration. The prior 0128 Model2Vec run (0.860 s engine) is consistent with this fresh 0.848 s result.

The new query helper initially retained only structured JSON and dropped the MCP tool's unstructured text. The call itself returned successfully; the separate raw-response receipt preserves one fresh five-hit response, but the other query outputs are not retained for correctness assertions. The index status does independently confirm the stored Potion model. All raw measurements and the exact runner are under `receipts/0129-potion-only-app-rerun-20261225/`.
