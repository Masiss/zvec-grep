# 0143 source audit

- Candidate source: pinned zvec tree plus ordered stack through 0124; exact local copy used for targeted relink: `.tmp/build/round69-idmap-empty-source/src/db/common/rocksdb_context.cc`.
- `RocksdbContext::create`: `src/db/common/rocksdb_context.cc:70-97` appends `db->DefaultColumnFamily()` even if the caller omitted it.
- Writable `RocksdbContext::open`: lines 188-209 enumerate all existing column-family descriptors and return all handles.
- `create_cf`, `drop_cf`, and reset replace the same `cf_handles_` entries; dropping default CF is rejected (`:471-492`, `:538-542`).
- `flush_unlocked`: lines 361-384 flushes every `cf_handles_` entry, then invokes `db_->Flush(flush_opts_)` again.
- Pinned RocksDB API: `.tmp/build/round69-idmap-empty-source/thirdparty/rocksdb/rocksdb-8.1.1/include/rocksdb/db.h:1485-1498` documents the no-argument overload as default-CF only; `options.h:1802-1804` sets `FlushOptions.wait=true`; `options.h:1243` defaults `atomic_flush=false`.
- `CollectionImpl::flush` in the pinned source takes `maintenance_mtx_`, schema access, and shared `write_mtx_` before `flush_unsafe`; segment comments specify collection writer exclusion during flush. IDMap and inverted-indexer flushes occur inside `SegmentImpl::flush_impl`.
- Pre-change profile evidence: receipt 0130 `cpp-finalize-profile-v1/large-4300.native-profile.log`, 14 IDMap flush stages, 175,142,599 ns wall / 70,847,483 ns thread CPU. Receipt 0142 captures four current IDMap stage calls per arm; order changes the baseline/candidate difference, so repeated matched native-stage measurement is required.


## Close lifecycle and profile interpretation

- `CollectionImpl::close_unsafe()` calls `flush_unsafe()` at `src/db/collection.cc:1092-1102`, then resets the segment/IDMap owners. `IDMap::~IDMap()` calls `IDMap::close()`, and writable `RocksdbContext::close()` calls `flush_unlocked()` before dropping handles (`src/db/index/common/id_map.h:51-55`, `id_map.cc:70-81`, `common/rocksdb_context.cc:331-357`). The inverted-indexer destructor likewise closes its context. This is a candidate duplicate flush only after proving all writes are covered by the collection flush and preserving returned error semantics.
- In `SegmentImpl::flush_impl()` (`segment/segment.cc:3807+`), a clean segment exits early; a dirty segment flushes indexers and IDMap before clearing its dirty state. RocksDB context close has no corresponding dirty check and flushes unconditionally. Direct DB writes in IDMap/indexer implementations mean any proposed dirty bit must account for successful `Write`/`Put`/`Delete` paths, not just wrapper calls.
- 0130 top-level span totals: `collection_optimize` 2.150 s wall; `segment_finalize/ensure_sealed` 1.630 s; `collection_flush` 0.749 s. These span families overlap. The large fragments `seal_indexes` worker takes 1.262 s (including 1.116 s FTS seal); the matching `drain_rollover_phase2` owner span is 1.262 s wall but only 45 μs thread CPU, so it is a join/wait overlapping required seal work, not additive idle time. The other dirty stores have 40–64 ms seals; repeated already-clean optimize/flush spans are near zero/sub-ms.
- 0143 source IDs and raw resource profiles are preserved in `pairs/qualified-pair{1..4}/`. The 4-pair component trend does not support a stable E2E claim; see the receipt table.
