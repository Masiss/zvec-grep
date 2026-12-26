# Source audit notes (0145)

Paths below refer to the checked native source copy `.tmp/build/round69-idmap-empty-source`; the source is local build material and is not added to the repository. The Rust and patch references are tracked.

1. `crates/zg-engine/src/storage/store/finalize.rs:214-237`: for dirty collections, `run_maintenance` flushes fragments and scalar collections first; on `forced`, it then calls `finish_forced_maintenance`.
2. `crates/zg-engine/src/storage/store/finalize.rs:141-155,160-199` and `crates/zg-engine/src/storage/fragments/maintenance.rs:64-83`: forced finalization calls fragment `seal_all()` then `build_indexes()`, and similarly seals then builds indexes for dirty scalar collections.
3. `src/binding/c/c_api.cc:7018-7048`: `zvec_collection_seal` invokes `Collection::optimize` with `seal_only_`; `zvec_collection_build_indexes` invokes it with `build_indexes_only_`; both set `merge_segments_ = false`.
4. `src/db/collection.cc:1637-1704`: optimize drains rollover work at entry and after a phase-1 writer switch. The build-index-only mode avoids a writer switch. `src/db/collection.cc:1957-1967`: seal-only task construction builds missing vector indexes in place and returns without merge/purge. The later build-only pass uses the non-merge/no-purge path and measures under 0.34 ms in all ten recorded arms.
5. `src/db/collection.cc:3117-3134` and `src/db/index/segment/segment.cc:3532-3545,3599-3603`: writer switch calls `dump()` (or `dump_forward()` for no-WAL bulk); `dump_forward()` calls `flush_locked()` before persisting forward blocks.
6. `src/db/index/segment/segment.cc:3799-3816`: public/internal flush shares `flush_impl`; it returns immediately if `has_unflushed_changes_` is false and the WAL has no record. Thus after the explicit successful flush, the later dump does not repeat component/IDMap I/O.
7. Tracked change under review: `native/patches/0125-skip-redundant-default-cf-flush.patch` narrows one redundant default-CF flush inside the RocksDB flush path. This audit does not alter that patch's disposition.

Interpretation limit: source proves the early-return ordering; the timing ranges describe existing end-to-end runs with host-sensitive runtimes and are used only to reject a sub-millisecond follow-up, not to claim a causal speedup.
