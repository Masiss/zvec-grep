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
| no-op must not mutate storage | `noop_fast_path` suite; 11/11 only with `--test-threads=1`. Default parallelism and CI are nondeterministic (4 failing tests, see below). |

## Ignored native handle tests (explicit waiver)

Five tests remain `#[ignore]` because they exercise the **native handle
maintenance API directly**:

- `native_query_and_write_during_optimize_on_pinned_zvec`
- the four `handle-based maintenance` tests for scalar/fragment concurrency.

Why this is a waiver, not silent coverage:

1. zvec 0.8.1 (native pin `8f6d600`) can still reject readers/writers during
   optimize and, in the direct handle test, SIGABRT. The earlier "0.8.0"
   wording was stale; the limitation was re-run against 0.8.1. The product never calls native maintenance without the
   store maintenance gate.
2. The gate behavior is covered by the passing
   `iterator_reads_wait_for_native_optimize`,
   `fragment_optimize_releases_the_store_state_lock_for_readers`, and the
   one-action/lease tests above.
3. If a future change exposes a native handle outside the gate, these ignored
   tests must be re-enabled; the waiver does not bless that path.

Evidence on 0.8.1: running `native_query_and_write_during_optimize_on_pinned_zvec`
with `--ignored` aborts the process with SIGABRT (`arrow memory_pool.cc:
cannot create default memory pool`). Rust crates are `zvec-rust* 0.8.1`; the
native pin `8f6d600` is post-`v081-fetched`, so this is not an old-version
assumption.

## Real-corpus parity

`rust/scripts/gc-real-corpus-parity.sh` copies a real workspace, deletes 40%
of `.cs` files, runs up to three GC passes and compares the top query paths.
On `bench/ws2-cap` the top-5 path set survived (rank 4/5 swapped) and all
passes completed without errors after two native fixes:

- `0006-sort-compaction-inputs.patch` sorts compaction inputs by `min_doc_id`.
- `0007-build-indexes-no-purge.patch` keeps `BUILD_INDEXES` in place instead
  of turning it into a purge/merge after a large delete.

Receipt: `receipts/gc-real-corpus-parity-20261206.txt`.

## Ignored native handle tests (explicit waiver)

Five tests remain `#[ignore]` because they exercise the **native handle
maintenance API directly**:

- `native_query_and_write_during_optimize_on_pinned_zvec`
- the four `handle-based maintenance` tests for scalar/fragment concurrency.

Why this is a waiver, not silent coverage:

1. zvec 0.8.1 (native pin `8f6d600`) can still reject readers/writers during
   optimize and, in the direct handle test, SIGABRT. The earlier "0.8.0"
   wording was stale; the limitation was re-run against 0.8.1. The product never calls native maintenance without the
   store maintenance gate.
2. The gate behavior is covered by the passing
   `iterator_reads_wait_for_native_optimize`,
   `fragment_optimize_releases_the_store_state_lock_for_readers`, and the
   one-action/lease tests above.
3. If a future change exposes a native handle outside the gate, these ignored
   tests must be re-enabled; the waiver does not bless that path.

Evidence on 0.8.1: running `native_query_and_write_during_optimize_on_pinned_zvec`
with `--ignored` aborts the process with SIGABRT (`arrow memory_pool.cc:
cannot create default memory pool`). Rust crates are `zvec-rust* 0.8.1`; the
native pin `8f6d600` is post-`v081-fetched`, so this is not an old-version
assumption.

## Resolved local regressions

- `one_text_model...` passes; full/fresh builds now seal the writing segment and
  build vector indexes.
- `noop_fast_path`: 11/11 passes **sequentially** after normalizing the
  mtime-only touch of memory-mapped `.proxima` vector index files; sizes and
  content are unchanged.
- **Open, 2026-12-06:** the same suite is nondeterministic with default
  parallelism and in CI (run `47619951084`, main `50967b47`): 9/11 locally,
  and CI failed `one_text_model...`, `changed_files...`,
  `real_symbol_cursor...` and `same_size...` across runs. Each affected test
  passes in isolation and 11/11 sequentially; failures move between runs.
  Symptoms are a manifest republish on a pass that reports no changes and a
  maintenance marker that is not cleared, so this is a published-state /
  freshness race, not an action-selection bug. Do not cite the no-op suite as
  green until it is stable under parallel load.
  **Root cause identified:** `finalize_writes_detailed` takes the machine-wide
  maintenance lease before doing any work and returns `Ok` when it is busy, so
  the flush, marker clearing and forced fresh-build seal are silently skipped.
  See [`GC-LEASE-CONTENTION-20261206.md`](GC-LEASE-CONTENTION-20261206.md) for
  the failure chain, evidence and the fix plan (handed to a separate session).
- Real-corpus native FTS reducer error: fixed by native patches 0006/0007.

## Commands used locally

```bash
export ORT_DYLIB_PATH=$HOME/.local/lib/libonnxruntime.so.1
export ZVEC_LIB_DIR=<patched zvec SDK>
export LD_LIBRARY_PATH=$ZVEC_LIB_DIR:$LD_LIBRARY_PATH
export ZVEC_JIEBA_DICT_DIR=native/prebuilt/jieba-dict
cargo test -p zg-engine storage::store::tests::gc_ -- --test-threads=1
cargo test -p zg-engine --test noop_fast_path -- --test-threads=1
# The noop command must stay single-threaded until the freshness race above is fixed.

Result: **10 passed, 0 failed** for the new GC suite. Storage suite
`storage::store::tests`: 66 tests after the additions (**60 passed, 6 ignored, 0 failed**).
