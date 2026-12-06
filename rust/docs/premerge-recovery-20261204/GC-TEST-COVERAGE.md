# GC test coverage and explicit waivers

Status: local verification on 2026-12-06. CI green is not claimed.

## Action matrix

| Action | Selection test | Execution test |
|---|---|---|
| `SEAL` | `gc_action_selection_covers_seal_build_evacuate_consolidate_and_drop` | `gc_seal_and_evacuate_preserve_queries_and_drop_dead_segments` |
| `BUILD_INDEXES` | same selection test | existing `finalization_builds_every_model_index_in_reopened_flush_only_storage` |
| `EVACUATE` | same selection test | `gc_seal_and_evacuate_preserve_queries_and_drop_dead_segments` (native `optimize_segments`) |
| `CONSOLIDATE` | same selection test | `gc_native_consolidation_merges_small_segments` |
| `DROP` (all-dead `EVACUATE`) | same selection test | `gc_seal_and_evacuate_preserve_queries_and_drop_dead_segments` |

The selection test also covers the no-action cases: one clean segment,
and a segment larger than the GC input budget.

## Crash, lease, cursor and query parity

| Requirement | Test |
|---|---|
| kill during maintenance, reopen, settle debt | `gc_kill_during_maintenance_reopens_and_settles` (child is SIGKILLed while the maintenance hook is active) |
| simulated crash with a durable marker | `gc_pending_marker_reopens_and_settles_without_losing_rows` |
| two processes contend for the maintenance lease | `gc_lease_is_exclusive_across_processes` (child process holds the file lock) |
| in-process lease is exclusive and released | `maintenance_lease_is_exclusive_and_released` |
| cursor rotates and does not starve a dirty collection | `gc_cursor_visits_every_dirty_collection_without_starvation` |
| query parity before/after EVACUATE/DROP | `gc_seal_and_evacuate_preserve_queries_and_drop_dead_segments` (FTS + vector) |
| full-build vector completeness | `one_text_model_indexes_text_and_skips_images_without_embedding_them` |
| no-op must not mutate storage | `noop_fast_path` suite; currently 10/11 (see open issue) |

## Ignored native handle tests (explicit waiver)

Five tests remain `#[ignore]` because they exercise the **native handle
maintenance API directly**:

- `native_query_and_write_during_optimize_on_pinned_zvec`
- the four `handle-based maintenance` tests for scalar/fragment concurrency.

Why this is a waiver, not silent coverage:

1. zvec 0.8.0 can reject readers/writers during optimize and, in the direct
   handle test, SIGABRT. The product never calls native maintenance without the
   store maintenance gate.
2. The gate behavior is covered by the passing
   `iterator_reads_wait_for_native_optimize`,
   `fragment_optimize_releases_the_store_state_lock_for_readers`, and the
   one-action/lease tests above.
3. If a future change exposes a native handle outside the gate, these ignored
   tests must be re-enabled; the waiver does not bless that path.

## Real-corpus parity

`rust/scripts/gc-real-corpus-parity.sh` copies a real workspace, deletes 40%
of `.cs` files, runs up to three GC passes and compares the top query paths.
On `bench/ws2-cap` the top-5 path set survived (rank 4/5 swapped), but pass 1
failed with a native FTS reducer error:

```
FtsRocksdbReducer: segments have overlapping or unordered doc_id ranges. field=text
```

Receipt: `receipts/gc-real-corpus-parity-20261206.txt`. This is an open native
GC blocker; the script is a local acceptance check, not in CI.

## Current open issues

1. `noop_fast_path::repeated_noop_passes_leave_manifest_and_index_untouched`
   still fails: the no-op pass changes native index files (manifest and file
   rows are unchanged). This is a storage-open/compaction behavior, tracked
   separately.
2. The real-corpus native FTS reducer error above must be fixed before claiming
   real-corpus safety.

## Commands used locally

```bash
export ORT_DYLIB_PATH=$HOME/.local/lib/libonnxruntime.so.1
export ZVEC_LIB_DIR=<patched zvec SDK>
export LD_LIBRARY_PATH=$ZVEC_LIB_DIR:$LD_LIBRARY_PATH
export ZVEC_JIEBA_DICT_DIR=native/prebuilt/jieba-dict
cargo test -p zg-engine storage::store::tests::gc_ -- --test-threads=1
```

Result: **10 passed, 0 failed** for the new GC suite. Storage suite
`storage::store::tests`: 66 tests after the additions (**60 passed, 6 ignored, 0 failed**).
