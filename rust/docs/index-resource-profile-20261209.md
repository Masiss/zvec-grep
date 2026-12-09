# Opt-in index resource profile

`zg-engine` can write process-resource snapshots to JSONL without changing the public `IndexResult` schema or normal indexing behavior.

## Enable

Set `ZG_INDEX_RESOURCE_PROFILE` to an **absolute path** before starting `zg`:

```bash
ZG_INDEX_RESOURCE_PROFILE=/tmp/index-resource.jsonl zg --index /path/to/workspace --mode direct --rebuild
```

The file is append-only JSONL. If the variable is unset, the profiler does no `/proc` reads. If the path is invalid or writes fail, profiling is best-effort and indexing continues; check that the receipt exists and contains `zg-index-resource-v1` records before interpreting results.

## Recorded information

- Full stage snapshots: process `VmRSS`, `VmHWM`, `VmSwap`, `RssAnon`, `RssFile`, `RssShmem`, thread count; `/proc/self/smaps_rollup` `Rss`, `Pss`, anon/file/shmem PSS, shared/private clean/dirty, anonymous pages and swap; cumulative `/proc/self/io` counters.
- Pipeline/service boundaries: scan+diff complete, candidate ingest start/end, model preparation, finalization, fragment seal/index build, scalar seal/index build, storage close and workspace publication.
- Lightweight `bulk_commit_start/end` events carry status RSS/HWM/swap and cumulative process I/O. Match pairs by `details.operation_id`; their deltas indicate where writes happen during native bulk commits. Snapshots at frequent commit boundaries omit `smaps_rollup` to reduce profiler overhead.

`/proc/self/io` meanings: `rchar`/`wchar` are bytes passed through read/write-like syscalls; `read_bytes`/`write_bytes` are storage-layer bytes attributed to the process. These are different measures. Values are process-wide cumulative counters. Bulk-commit deltas are therefore boundary-based attribution, not exclusive accounting if another task in the process performs I/O concurrently; delayed page-cache writeback can also shift `write_bytes` across a stage boundary.

The engine profile records process metrics only. The Ricons companion runner samples process/cgroup and host state every second and, when PSS crosses another 512 MiB threshold, groups `/proc/<pid>/smaps` by mapping label (top mappings by PSS). This adds limited profiling overhead but helps attribute file-backed PSS to index/model/library mappings; it still cannot split anonymous allocations between Rust and native allocators. Do not infer a memory leak from RSS/PSS or allocator-retained pages alone.

## Instrumented stages

Events include `service_index_start`, `storage_opened`, `scan_diff_complete`, `candidate_ingest_start/end`, `bulk_commit_start/end`, `finalize_start/end`, `fragment_seal_start/end`, `fragment_index_build_start/end`, scalar seal/build boundaries, `storage_close_start/end`, `workspace_publish_start/end`, and `index_pipeline_result_ready`.

Stage snapshots are diagnostic samples, not isolated allocation profiles. `candidate_ingest` includes overlapping preparation, embedding and commit work. Exact Rust-vs-native allocation ownership still requires an allocation profiler with symbols or subsystem-specific allocation telemetry.

## Fresh-build resource and WAL safeguards

Fresh-generation indexing uses a bounded source window (64 MiB); a single source file above that limit fails the rebuild rather than silently bypassing the window. Prepared Rust payload accounting has a 256 MiB per-file limit and a 512 MiB retained window. A file over the per-file limit aborts the unpublished build; when the window would be exceeded, queued work is drained before reading the next candidate. The accounting includes extraction capacities, entity/fragment payloads, and expected embedding vectors, but is not an RSS cap: allocator overhead, native index state and some parser scratch are not included. Truly bounded peak memory for pathological expansion still requires streaming extraction.

Fresh unpublished generations disable the Zvec segment document WAL; incremental storage retains WAL/recovery. Fresh builds rely on staging-generation discard/rebuild on interruption, and flush completion is tracked independently of WAL records. The native C API option is included in `native/patches/0008-canonical-fingerprints-and-fresh-build-wal.patch`.

## Vector-index memory lifecycle findings (Ricons rebuild, 2026-12-09)

See the companion run report at `/home/masis/.cache/zvec-grep/ricons-resource-profile-v1-20261209/fresh-wal-budget-run-v1/RESULTS.md` for the run receipt, exact measurements, and source paths.

- The published `fragments_bf8b` collection has 20 `embedding.index.*.proxima` files in segment directories `0`–`19`; directory `20` has no vector index file. The files are 19 × 62,672,896 bytes and one × 24,408,064 bytes. This matches 1,265,889 fragments under a 65,536-doc segment cap (19 full segments plus 20,705 rows). This post-run file count is evidence about the published collection, not a direct snapshot of all objects open at the RAM peak.
- A segment cap bounds a single segment, not the collection's total number of persisted segments. During ingest there is one writing segment per collection/field, but completed segment indexers remain attached to the native segment objects. The per-segment index-build tasks execute sequentially; when an index build replaces a source indexer, `reload_vector_index()` destroys the old indexer. Thus many source mappings may be open together even though only one segment output builder runs at a time.
- In mmap mode, `VectorColumnIndexer` opens Proxima with `kMMAP`. HNSW open initializes chunk handles/base-pointer arrays and an upper-neighbor index backed by storage chunks; it does not visibly copy the full vector array into anonymous memory. The configured HNSW `use_id_map` default is false, so the open path does not rebuild that optional per-vector key map for this configuration. These source observations do not quantify Proxima's internal allocations or allocator retention.
- Rust embeddings remain `Vec<f32>` through the pipeline. `Fragments::prepare()` encodes FP16 into a temporary buffer and the native Doc owns FP16 bytes while the original `IndexedFragment` vector remains live. Storage materializes fragment Docs in slices of at most 1,024 rows. This confirms bounded FP32/FP16 coexistence during writes, but not that the whole corpus remains as FP32 at seal. The zvec native adapter receives FP16 data; whether Proxima's HNSW build widens data internally remains unmeasured.
- **Per-indexer anonymous memory is not measured.** The run's 2.932 GiB anonymous-PSS peak is process-wide and cannot be divided by 20 to attribute it to indexers. Source suggests idle mmap-open metadata is O(chunk count), not a full vector copy; the earlier KB-to-tens-of-KB estimate is only a rough hypothesis, not a measurement. Build/merge scratch is a different, potentially much larger lifetime.
- To measure this gap, use a controlled native harness with the same library/configuration and compare anonymous PSS for 0, 1, 2, then N idle mmap-open indexers, separately from a build/merge run. Keep file-backed PSS separate and record the indexer/segment counts. Do not infer per-indexer memory by dividing the full-run anonymous peak.

## Compatibility

The resource profile is opt-in, Linux `/proc` fields may be absent on other platforms, and all missing/unreadable sources are represented as null or omitted values. Profiling itself does not alter index format, maintenance policy, embeddings, or `IndexResult` serialization. The fresh-build safeguards above affect scheduling and recovery behavior but do not change the published index format.

Tests: `cargo test -p zg-engine --lib pipelines::indexing::resource_profile::tests -- --test-threads=1`.
