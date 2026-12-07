# GC maintenance-lease contention — root cause and fix plan (2026-12-06)

**Status: FIXED in commit `22c8b035`; current local `main` is `3fd2ae8c` (not pushed).**
The diagnosis was run on `main` `81e081ac` with temporary `eprintln!` probes; the
probes were reverted. The fix is merged locally and its regression evidence is
summarized below.

Related: [`GC-MAINTENANCE-SPEC.md`](GC-MAINTENANCE-SPEC.md) §§5, 8;
[`GC-TEST-COVERAGE.md`](GC-TEST-COVERAGE.md); [`BOTTLENECK-HANDOFF.md`](BOTTLENECK-HANDOFF.md) §8;
evidence: [`receipts/gc-lease-contention-20261206.txt`](receipts/gc-lease-contention-20261206.txt).

## Symptom

`noop_fast_path` (three of its tests) and
`engine_storage::one_text_model_indexes_text_and_skips_images_without_embedding_them`
fail nondeterministically when tests run concurrently (CI runs them as parallel
processes via nextest). The no-op suite passes 11/11 with `--test-threads=1` or
when each test runs alone.

CI run `47619951084` on `50967b47` failed:

- `one_text_model_indexes_text_and_skips_images_without_embedding_them`
  (`engine_storage.rs:1754`) — embedding completeness `0.0` after a fresh build;
- `changed_files_take_the_full_path_and_publish` (`noop_fast_path.rs:221`);
- `real_symbol_cursor_survives_a_noop_and_dies_on_commit` — “cursor was issued
  for a different index snapshot”;
- `same_size_same_mtime_edit_keeps_the_documented_fast_skip`
  (`noop_fast_path.rs:409`) — “the metadata fast path must not publish”,
  `updatedTime` changed from `1796541980458` to `1796541981003`.

Locally, five parallel runs produced 1–4 failures each, with the failing set
changing between runs; three sequential runs were 11/11.

## Root cause

`finalize_writes_detailed` (`rust/crates/zg-engine/src/storage/store/mod.rs`)
takes the **global maintenance lease before doing any work** and returns
success when the lease is busy:

```rust
let shared = self.shared()?;
let _maintenance = shared.maintenance.write()...;
let Some(_lease) = MaintenanceLease::try_acquire() else {
    return Ok(Vec::new());   // no flush, no marker handling, no forced maintenance
};
```

`MaintenanceLease` is a process-wide `Mutex<()>` plus a `flock` on
`${XDG_CACHE_HOME}/zvec-grep/maintenance.lock` — shared by **every workspace
on the machine**, not just one workspace. When any other workspace (or test)
is finalizing, this workspace's finalize becomes a silent no-op.

That lease is intended by §8 to bound **one native maintenance action at a
time** across processes. It is not meant to gate the per-workspace flush, the
fresh-build seal/build, or marker bookkeeping, but the current code makes it
gate all of them.

### Failure chain (confirmed with probes)

1. Index pass N ends and calls `finalize_writes_detailed`.
2. The global lease is held by another workspace → the function returns
   `Ok(())` before writing/clearing `optimize.pending`, before flushing dirty
   collections, and before forced maintenance.
3. The writer session then closes. `Store::close()` sees
   `state.dirty != 0 || state.needs_optimize`, writes `optimize.pending`, and
   flushes all collections — but **does not clear the marker**.
4. Index pass N+1 sees `debt = true`, so the read-only no-op preflight is
   skipped and the full pass runs, republishes the manifest (new `updatedTime`),
   and the marker stays until a later finalize gets the lease.
5. Consequences observed:
   - `pending_maintenance_marker...`: marker still present after the settling
     pass;
   - `same_size...`: manifest republished on a pass that reports no changes;
   - `real_symbol_cursor...`: snapshot token changes, cursor rejected;
   - `repeated_noop...`: manifest/index changed on a no-op;
   - `one_text_model...`: a fresh build whose forced seal/build was skipped has
     `embedding` completeness `0.0`.

The probe log shows `ZG-DIAG lease_busy who=<test>` for exactly the tests that
fail; see the receipt. The one `row_newer` line belongs to
`storage_newer_than_the_manifest_republishes_instead_of_noop`, which creates
that state on purpose. The freshness comparison is **not** the cause.

Why the unit suite passes but the integration suite fails: the `cfg(test)`
lease bypass in `MaintenanceLease::try_acquire` exists only when the library is
compiled for unit tests. Integration-test binaries link the normal library, so
they always take the real process mutex and file lock. `cargo nextest` runs
each integration test in its own process, but the `flock` is still global, so
CI reproduces the same contention.

## Impact

- Any two workspaces indexing on one machine can race: the daemon settles idle
  debt on root A while a user indexes root B. The root that loses the lease
  defers silently, leaves `optimize.pending`, and republishes the manifest on
  its next pass.
- A new/fresh workspace can end up with an unsealed writing segment and no
  vector index until a later pass gets the lease — queries see incomplete
  vectors.
- CI cannot be made green by serializing tests alone; the product path is
  wrong for concurrent workspaces.

## Fix plan and implementation

Keep the machine-wide cap for **actions**, remove it from flush and settlement. The implementation follows this plan:

1. `finalize_writes_detailed` must **always** flush the dirty collections for
   this workspace (no lease). Keep the existing `optimizing` guard and the
   generation check.
2. If `forced` (fresh build / rebuild): run the seal + build-indexes path
   **without requiring the global lease**. It is per-workspace correctness, not
   a compaction action. If the owner wants to bound it, use a short blocking
   `try_acquire` with timeout and, on timeout, keep the marker and return a
   deferred status — never report success with work undone.
3. Otherwise gather the read-only plans and select the action **before**
   acquiring the lease. A pass with no eligible action must clear the marker
   and the flushed dirty bits without touching the lease.
4. Only when an action is selected, `try_acquire` the lease. If busy, keep the
   marker and the dirty bits for the acted collection (defer) and return a
   `deferred` result; the caller must not treat that pass as settled.
5. Clear only the bits that were actually flushed/acted on. Do not use
   `state.dirty &= !acted` with a snapshot taken before concurrent writes; at
   minimum, re-read `state.dirty` and preserve bits set after the snapshot.
6. Decide and document the forced-maintenance concurrency policy (unconditional
   vs bounded blocking). Recommendation: unconditional per workspace, because
   the fresh-build seal is required for query completeness and is bounded by
   the new workspace's data.

Do **not** make the lease per-workspace as a shortcut: §8 deliberately limits
one compaction action machine-wide, and the disk/RAM guard depends on it.

## Verification on local `main` (lease fix `22c8b035`; current HEAD `3fd2ae8c`)

- `storage::store::tests`: **65 passed, 0 failed, 6 ignored** under default
  parallelism. The cross-process case holds the real machine lease in a child:
  two empty workspaces settle markers, while an action-bearing workspace
  returns retryable `RESOURCE_BUSY`, retains `optimize.pending` and dirty state,
  then succeeds after the child releases the lock.
- Lease-focused tests: no-action settlement, action deferral/retry, forced fresh
  build, and cross-process contention all pass individually.
- `noop_fast_path` with default parallelism: **11 passed, 0 failed**. The
  changed-file test verifies that a deferred call does not publish the manifest
  or clear the marker, then retries and verifies persisted file state.
- Fresh-build embedding integration:
  `one_text_model_indexes_text_and_skips_images_without_embedding_them` passes.
- Latest full `zg-engine --lib -- --test-threads=1`: **820 passed, 0 failed, 28
  ignored**; all 12 integration targets passed serially (**61 passed**). The
  `noop_fast_path` integration target also passes under default parallelism
  (**11 passed, 0 failed**). Receipts are under
  `/home/masis/.cache/zvec-grep/verify-trust-20261206/receipts/`.
- A latest default-parallel full-library run had **817 passed, 3 failed, 28
  ignored**. Three storage tests failed to acquire native collection locks under
  the full parallel load; each passes when run alone. The WAL crash-writer
  scenarios are now serialized and pass as a focused default-parallel group
  (3/3). A poison-tolerant M3 guard prevents one failure from cascading into
  unrelated mutex failures, but full-suite parallel stability remains open.
  The earlier trust-receipt clean-scan invalidation was fixed: health metadata
  and its parent-directory timestamps are excluded from the clean-scan storage
  seal, and the moved-workspace regression passes.
No-action workspaces settle without the lease; an action-bearing pass reports
retryable deferral and keeps its durable debt; forced fresh-build maintenance
follows the documented unconditional per-workspace policy so it cannot publish
an incomplete index.

## Reproduction recipe

1. Check out `main` and add the temporary probes shown in the receipt:
   `eprintln!` in the `try_acquire` `else` branch of
   `finalize_writes_detailed`, plus `who=<thread name>` in `plan_pass` and the
   preflight (the exact lines are in the receipt).
2. Build and run with the patched SDK:

   ```bash
   export ZVEC_LIB_DIR=/path/to/patched-sdk
   export ORT_DYLIB_PATH=$HOME/.local/lib/libonnxruntime.so.1
   export LD_LIBRARY_PATH=$ZVEC_LIB_DIR:$LD_LIBRARY_PATH
   export ZVEC_JIEBA_DICT_DIR=native/prebuilt/jieba-dict
   cd rust
   cargo test -p zg-engine --test noop_fast_path -- --nocapture
   ```

3. Grep the output for `ZG-DIAG lease_busy` and correlate `who=` with the
   failing test names. Revert the probes with `git checkout --` afterwards.

## Evidence files

- `receipts/gc-lease-contention-20261206.txt` — run matrix, probe excerpts,
  marker-test sequence, CI failing assertions.
- CI run <https://github.com/Masiss/zvec-grep/actions/runs/47619951084>.
- `GC-TEST-COVERAGE.md` — updated for the fixed lease behavior and latest
  default/serial evidence; the no-op suite is now green under default parallelism.
