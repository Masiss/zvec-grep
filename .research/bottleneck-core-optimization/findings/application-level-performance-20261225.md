# Zvec-grep application-level performance — 2026-12-25

> **Model-scope and provenance correction (0129 follow-up):** this 334.6 s run explicitly passed `--embedding local/embeddinggemma-300m --device cpu`. The assistant chose it because the local Q8 artifact was available and mistakenly treated it as representative; the user did not choose or approve a model change. This was only a benchmark parameter on scratch data—not a source/default or installed-runtime change. The current work remains on Potion/Model2Vec. See [`application-level-rootcause-20261225.md`](application-level-rootcause-20261225.md) and [`potion-only-app-rerun-20261225.md`](potion-only-app-rerun-20261225.md) for the correction and fresh Potion results.

## Conclusion

The current release candidate completes a **127-file synthetic full index in 334.6 s**, with the daemon charging **1,317 CPU-s**. This is the dominant measured cost; the run was CPU-heavy, but it did not capture timestamps inside the embedding and native-write phases, so their exact shares remain unknown. Public MCP search calls were **65–97 ms warm** in five samples; one targeted-cold/warm pair was **136/97 ms**. Six-file incremental add/modify/delete requests took **1.98/1.30/0.41 s** end-to-end at the CLI, with **14–18 MB** of daemon `write_bytes` per operation.

This is an **absolute measurement of the current candidate**, not a baseline comparison. It used a generated Rust workspace, one lifecycle, a local CPU embedding model, and a shared host. No optimization or independent audit was performed.

## Workload and actual application path

- Built release executable from `7a4705981324aaea0424738249b60a817c512c46`; daemon MCP toolset `agent`; all requests ran against an isolated workspace and app home under `/home/masis/.cache/zvec-grep-appperf-20261225`.
- Workspace: **126 Rust files + `Cargo.toml`**, 127 initially indexed files. A local `local/embeddinggemma-300m` Q8 model (333,590,944 bytes; SHA-256 in the receipt) ran on CPU. Model bytes were copied and hashed before the run, so its page cache was not cold.
- Public path: `zg --server on` → daemon on `127.0.0.1:47225` → `zg --index ... --mode server` → stdio MCP client calling `zvec_grep_search` → daemon-backed `--status` → `zg --server off`. No direct engine harness was used for these measurements.
- To observe idle reclamation without waiting hours, this scratch daemon alone used `ZVEC_GREP_WATCHER_IDLE_TIMEOUT_SECONDS=15`. Production default is 4 h (`crates/zg-daemon/src/workspace_runtime/lifecycle.rs:9`). The 40 s idle observation therefore describes the short-TTL run, not production-default residency.

## Lifecycle cost map

| Stage | CLI/MCP wall | Daemon job | Daemon CPU | Daemon `read_bytes` / `write_bytes` | Result |
|---|---:|---:|---:|---:|---|
| Start | 60 ms | — | — | — | Ready; initial daemon PSS 31.7 MiB |
| Full index | 334.95 s | 334.607 s | 1,317.23 s | 2.98 / 44.22 MB | 127 added, 1,213 entities, 0 failures |
| Unchanged index | 28.4 ms | 4 ms | — | — | 127 unchanged, 0 entities |
| Add 6 files | 1.982 s | 1.754 s | 6.05 s | 4 KiB / 14.63 MB | 6 added, 6 entities; mutation-to-fresh result 2.603 s |
| Modify 6 files | 1.302 s | 1.231 s | 3.61 s | 136 KiB / 14.12 MB | CLI reported 5 modified, 55 entities; see counting caveat below |
| Delete 6 files | 414 ms | 341 ms | 0.29 s | 60 KiB / 18.15 MB | 6 deleted, 0 entities; fresh query returned no match |
| Targeted-cold MCP query | 136.3 ms | — | 0.30 s | 3.37 MB / 0 | Five hits; only scratch source/index pages were evicted |
| Warm same-session MCP query | 97.1 ms | — | 0.25 s | 0 / 0 | Same request, same MCP session, five hits |
| Restart’s first MCP query | 551 ms | — | 0.71 s | 0.47 MB / 0 | Persisted add marker found after restart |
| 40 s idle | 40.48 s | — | 0.09 s total | 0 / 0 | PSS 649.4 MiB, RSS 653.8 MiB, 102 threads, stable |
| Stop | 60 ms | — | — | — | Daemon exited; final status `stopped` |

Process CPU and I/O are deltas from `/proc/<daemon-pid>/{stat,io}`. `read_bytes`/`write_bytes` are process-attributed kernel counters, not a device-level storage trace. CLI wall time includes client/daemon transport and job waiting; the shorter job duration is the CLI-reported index-job duration.

### Indexing

The full scan emitted progress through model preparation, per-file embedding, optimization and finish; the only reliable phase duration is the aggregate **334,607 ms**. Daemon CPU time was **1,317.23 s / 334.607 s = 3.94 CPU cores averaged**. Only 2.98 MB was charged as process `read_bytes` while the model file was already cached; 44.22 MB was charged as `write_bytes`. That points to a CPU-dominant index path on this host, but does **not** prove that embedding alone consumed all CPU time. Exact embed-vs-native-build/optimization attribution needs in-process stage timing.

The no-op scan cost 28 ms at the CLI, of which the index job reported 4 ms. This establishes a small application/control-path floor; it is not a throughput benchmark.

### Incremental add / modify / delete and freshness

- **Add:** six files became six entities. CLI wall was 1.982 s, job time 1.754 s, and the first MCP `wait_for_fresh` query returned the expected marker in 109.3 ms. The run’s recorded mutation-to-fresh-result duration was 2.603 s.
- **Modify:** six source files were rewritten. The explicit CLI result said **5 modified / 55 entities**. A following fresh MCP query found the new marker and rejected the old marker; after shutdown, direct read-only FTS with refresh disabled found all six new markers in their expected files. Therefore correctness was confirmed, but the request-level file count does not isolate all six edits. A workspace watcher may have consumed one change before/during the explicit CLI request; this run did not capture the watcher job boundary. Do not interpret 1.302 s as a clean six-file isolated update cost.
- **Delete:** six files were removed. CLI wall was 414 ms, job duration 341 ms, and the fresh MCP search returned no match in 46.8 ms.

Each update produced roughly **14–18 MB of daemon `write_bytes`** for six small files. This is a clear write-volume signal, but the application run cannot distinguish segment sealing, metadata, cache flushes, or other native storage writes. It should not be labeled an exact write-amplification ratio without file-level attribution.

### Query, cold/warm, memory, and restart

Five initial warm MCP searches ranged **65.1–96.9 ms** (median **74.3 ms**). Separately, one same-session pair followed targeted eviction of all **6,520/6,520** resident pages covering **434 files / 25,834,465 bytes**. The cold request took 136.276 ms and the next warm request 97.106 ms: **(136.276 − 97.106) / 136.276 = 28.7% lower**. The cold call charged 3.37 MB of process `read_bytes`; the warm call charged none. This is targeted-cold retrieval only: the daemon and embedding-model pages stayed warm. One pair is not a repeatable latency distribution.

After the query pair, a no-request 40.48 s interval showed no further process I/O and about 0.09 CPU-s total. PSS/RSS remained about 649/654 MiB and thread count stayed 102. Workspace file descriptors/mappings were absent at the first idle sample; the process itself remained alive and retained substantial model/runtime memory. The 15 s override shortens workspace-runtime retention; it does not evict the model from the daemon.

After a measured 60 ms stop and 70 ms restart, the first MCP query took 551 ms and found a marker persisted before shutdown. The daemon grew from 22.3 MiB PSS / 22 threads to 552.5 MiB PSS / 84 threads. The model was still in the OS page cache, so this was not a cold-model-from-disk test. CLI status then reported 100% coverage, 127/127 files, the expected local model and code tokenizer.

## Bottleneck ranking and what is not established

1. **Full indexing CPU path — dominant wall-time cost.** 334.6 s wall and 1,317 CPU-s for 1,213 entities; model preparation/embedding is visible in progress output. Exact model inference vs native indexing split is unmeasured.
2. **Incremental storage/index path — material but brief.** Add/modify/delete cost 0.41–1.98 s per six-file operation and 14–18 MB process writes. Root cause within native persistence is not isolated here.
3. **Targeted-cold query I/O — secondary.** Eviction added about 39 ms in one pair and caused 3.37 MB process reads. Warm query response is about 65–97 ms in the small sample.
4. **Idle resource retention — material memory floor.** The daemon held about 649 MiB PSS after 40 s; only the workspace runtime was subject to the scratch 15 s TTL.
5. **CLI/MCP control path — not the leading cost in this workload.** Examples: unchanged index 28 ms total vs 4 ms job; add 1.982 s total vs 1.754 s job. No-op and query paths still include formatting/transport not split further.

## Limits, safety, and evidence

- Synthetic workload, one full lifecycle, one target-cold/warm pair, five warm calls, one host, no baseline A/B. The host had 20 CPUs available to the process, load average 3.49, an existing `zg` daemon at ~108% CPU, ~8.5 GiB available memory, and 6.1 GiB swap already used. This is useful absolute evidence, not an isolated benchmark.
- The model’s page cache was warm; full-index physical disk-read cost and cold-model startup are not measured. Per-phase indexing spans and device-level I/O are absent.
- One environment preflight typo issued a read-only query against the repository root and failed compatibility validation. No canonical workspace/index was copied or modified; all successful index and mutation operations used the separate scratch workspace. The final scratch daemon was stopped.
- Default MCP `agent` tools did not expose an index-status tool; durable state was checked through the public CLI status and post-restart MCP search.
- No source or installed runtime files were modified. No optimization, independent audit, or RAG work was started.

Full receipts: `.research/bottleneck-core-optimization/receipts/0127-application-level-lifecycle-20261225/`.
