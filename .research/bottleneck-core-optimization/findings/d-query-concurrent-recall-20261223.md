# D — query read concurrency and parallel recall routes (2026-12-23)

## Clean query profile (no stage trace)

The earlier diagnostic runner always set `ZVEC_DISCOVERY_TRACE_FILE`; its
`dump_stage` serializes every recalled/fused/loaded row inside the timed
fusion/load/ranking spans. On the canonical query (`Ricons`, cache on, refresh
off) trace-enabled p50 was ~125 ms, while trace-off warm p50 was 38.20 ms
(9 queries; first 2.25 s under host load). Trace-off baseline stages (warm p50):
`recall` 20.79 ms, `load_results` 12.21 ms, `fusion` 0.35 ms, `ranking` 1.44 ms,
`query_embedding` 0.12 ms, `indexed_search` total 36.16 ms.

Finer trace on the same query: FTS recall p50 12.50 ms, vector recall 7.61 ms,
rank candidate load (`Entities::fetch_rank_rows` + file fetch) 10.58 ms,
top-K hydration 0.77 ms (first query/max values excluded).

## Allocation evidence

`gz_zvec_fp16::allocator_stats` (`mallinfo2`) after the query:
- cache off, after close: `in_use` 21.9 MiB, `free_retained` 764 MiB
  (arena 786 MiB) — query-open native heap is freed into glibc secondary
  arenas and not returned to the OS; repeated queries grew `free_retained` to
  ~835 MiB while `in_use` stayed ~23 MiB.
- cache on, after warm queries: `in_use` ~778 MiB stable (resident read-session
  native handles), `free_retained` ~22 MiB. File-backed `.proxima`/IPC pages
  are additional RSS; process max RSS ~1.9–2.1 GiB.

## Candidate

1. `SharedStore.state` changed from `Mutex<StoreState>` to `RwLock<StoreState>`:
   read operations share state (native queries/fetches are thread-safe and were
   already gated by the maintenance RwLock where needed); writes remain
   exclusive. `SqliteGraphStorage` (test-only graph feature) wraps its rusqlite
   connection in a `Mutex` so `StoreState` is `Sync`; graph operation behavior is
   unchanged.
2. `Fragments::ensure_indexes` double-checks under an init mutex so two
   concurrent first reads cannot open duplicate native collections.
3. `collect_adaptive_recall` runs independent FTS/vector (or extra symbol/bin)
   routes concurrently with scoped threads, preserving route result/error order
   when merging.
4. Idle read-session retirement calls `trim_heap()` after dropping retired
   native sessions, releasing their ~778 MiB heap from glibc arenas when the
   cache idle timeout/generation change retires them; no hot query is trimmed.

## Evidence and tests

Paired same-binary A/B (`bbeecece...`, 2 s canonical cache-on, trace off):
- sequential recall: warm p50 37.27 ms (15 queries, p95 42.96 ms)
- parallel recall: warm p50 34.72 ms (17 queries, p95 49.44 ms) — ~6.8% lower
  warm p50; host was noisy (load ~4-6), p95 is not meaningful at this sample.
- final clean run (binary `df8fea3b...`, trace off + profiler summary, 6 s):
  41 queries, first 2.35 s under host load, warm p50 35.46 ms, p95 41.75 ms;
  stage p50: recall 18.05 ms, load_results 11.64 ms, fusion 0.37 ms, ranking
  1.43 ms, indexed_search 33.80 ms. Index content comparison PASS (no added/
  removed/changed files or metadata). Baseline clean trace-off run (binary
  `fb2acd28...`) was 38.20 ms warm p50 with recall 20.79 ms / load 12.21 ms.
  Host was noisy (load ~4.6-6.7) throughout; treat percentages as directional.

Concurrency follow-up found native `CollectionImpl::create_iterator` rejects
overlapping iterator construction via its maintenance try-lock. `Files` now
serializes only its five iterator-based scans (`list`, `list_paths`,
`list_attributes`, `unfinished_paths`, `max_indexed_epoch_ms`) behind an
internal mutex; search/fetch reads remain concurrent. The new store test now
also runs concurrent `list_files` scans beside FTS/vector queries.

Targeted tests: `fts_and_vector_recall_routes_overlap` PASS; new
`concurrent_store_reads_share_state_and_query_native_collections` PASS;
`concurrent_cache_misses_open_one_session` PASS. `scripts/check.sh` passed fmt,
per-package checks and clippy, then engine lib 907 passed/0 failed/33 ignored.
Workspace tests pass with two pre-existing `index_corruption_recovery` cases
skipped: `damaged_files_table_is_detected_before_it_is_used` SIGSEGVs and
`unreadable_storage_rebuilds_instead_of_failing_or_claiming_success` asserts
files_added 0 vs 2; both reproduce at baseline `52ad1232` with the same Round21
SDK and are recorded in the receipt logs. Remaining metadata/npm checks: 156
passed, 2 skipped, 0 failed.
