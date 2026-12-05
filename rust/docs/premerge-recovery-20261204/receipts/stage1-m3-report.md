# Stage 1 / M3 — GC layout version guard in the workspace manifest

Status: **DONE** (uncommitted working-tree change, as instructed)
Date: 2026-12-05
Worktree: `/home/masis/src/.tmp/premerge-audit-20261204/wt-gc`
Branch: `fix/gc-stage1-20261205`
HEAD: `e783d59425f6ee339cdaedd4f772f01c2241dfb0`
Commits created: none (report + code left uncommitted)

## 1. Files changed

```
 M rust/crates/zg-engine/src/workspace/manifest.rs
 M rust/crates/zg-engine/src/workspace/mod.rs
```

`git diff --stat`:

```
 rust/crates/zg-engine/src/workspace/manifest.rs | 190 +++++++++++++++++++++++-
 rust/crates/zg-engine/src/workspace/mod.rs      |   3 +
 2 files changed, 192 insertions(+), 1 deletion(-)
```

No other module, storage layout, native manifest, or schema was touched.
`git diff --cached` is empty (nothing staged).

## 2. Implementation

### `workspace/mod.rs`

Added next to `CURRENT_INDEX_VERSION`:

```rust
/// Compatibility version of the on-disk index layout produced by garbage collection.
pub(crate) const GC_LAYOUT_VERSION: u32 = 1;
```

### `workspace/manifest.rs`

1. **Reader schema (`ManifestFields`, `rename_all = "camelCase"`, `deny_unknown_fields`)**
   gained `gc_layout: Option<u32>` (JSON key `gcLayout`). The value is deliberately not
   folded into `Workspace::from_manifest` (signature/state unchanged); the field only makes
   the current-format reader accept the key instead of failing with "unknown field".
   `#[allow(dead_code)]` with an explanatory comment is attached because the value is only
   validated through `ManifestHeader`.

2. **Tolerant header (`ManifestHeader`, no `deny_unknown_fields`)** gained
   `gc_layout: Option<serde_json::Value>` plus accessor:

   ```rust
   fn gc_layout(&self) -> Option<u32>   // absent / non-numeric / out-of-range => None => v0
   ```

3. **Compatibility gate** — `ManifestHeader::compatibility_error()` now checks the GC layout
   *first*, before the existing index-version logic, so a newer layout is reported even when
   `indexVersion`/`storageGeneration` would otherwise be accepted:

   ```rust
   fn gc_layout_mismatch(layout: u32) -> String {
       format!(
           "index GC layout v{layout} is newer than this binary supports (v{}); upgrade zvec-grep",
           super::GC_LAYOUT_VERSION,
       )
   }
   ```

   Both `inspect_workspace_manifest` (→ `ManifestState::RebuildRequired`, bypassable with
   `rebuild = true`) and `require_compatible_manifest` (hard error) go through this method, so
   both paths are guarded. `gcLayout > GC_LAYOUT_VERSION` ⇒ `EngineError::INDEX_INCOMPATIBLE`
   with the existing `zg --index --rebuild` guidance appended by the error type.

4. **Writer** — the writer serialises `&Workspace` directly (it has no `ManifestFields`-style
   write path), so a `#[serde(flatten)]` envelope was added instead of changing
   `domain::Workspace`:

   ```rust
   #[derive(serde::Serialize)]
   #[serde(rename_all = "camelCase")]
   struct ManifestWriter<'a> {
       #[serde(flatten)]
       manifest: &'a Workspace,
       #[serde(skip_serializing_if = "Option::is_none")]
       gc_layout: Option<u32>,
   }
   ```

   `write_workspace_manifest` maps `ZG_GC_LAYOUT` (presence only) to
   `Some(GC_LAYOUT_VERSION)` and delegates to
   `write_workspace_manifest_with_gc_layout(path, manifest, Option<u32>)`. When the variable
   is unset the field is omitted entirely and the emitted bytes are byte-identical to the old
   writer (verified: pretty formatting preserved, key appended last, existing key order
   unchanged). Flatten was chosen over going through `serde_json::Value` because
   `preserve_order` is only enabled by `zg-cli` in this workspace; building/testing
   `-p zg-engine` alone would otherwise reorder keys into `BTreeMap` order and break the
   existing field-order contract test.

## 3. Tests added (all inside `workspace/manifest.rs` `mod tests`)

| Test | Covers |
| --- | --- |
| `manifest_without_gc_layout_is_treated_as_layout_zero` | Requirement (a): writer without the field emits no `gcLayout`; header reports `None` (⇒ v0), `compatibility_error()` is `None`, manifest loads. |
| `newer_gc_layout_requires_a_rebuild_with_upgrade_guidance` | Requirement (b): `gcLayout = 2` gives `INDEX_INCOMPATIBLE`, help text contains `"GC layout"`, `v2`, `v1`, `upgrade zvec-grep`, and `zg --index --rebuild`; `inspect_workspace_manifest` reports `RebuildRequired` with a `GC layout` reason and `into_workspace(true)` still permits an explicit rebuild. |
| `current_gc_layout_round_trips_when_the_writer_includes_it` | Requirement (c): `gcLayout: 1` is emitted, existing top-level key order is preserved, header sees `Some(1)` with no compatibility error, and the manifest round-trips through `read_workspace_manifest`. |
| `old_binaries_fail_closed_on_manifests_with_gc_layout` | Requirement (d): a local `OldManifestFields` with `deny_unknown_fields` mirroring the pre-GC schema accepts the pre-change manifest and *rejects* the same manifest plus `gcLayout`, with `unknown field ... gcLayout`. |

No helper was added to another module; tests use only `workspace::manifest` internals.

## 4. Verification

`cargo fmt --all` run before the final test runs (no residual formatting changes).

Command (as specified):

```
CARGO_TARGET_DIR=/home/masis/src/.tmp/premerge-audit-20261204/target/gc \
CARGO_NET_OFFLINE=true \
ORT_DYLIB_PATH=/home/masis/.local/lib/libonnxruntime.so.1 \
LD_LIBRARY_PATH=/home/masis/src/.tmp/premerge-audit-20261204/lib/zvec-081 \
ZVEC_LIB_DIR=/home/masis/src/.tmp/premerge-audit-20261204/lib/zvec-081 \
cargo test --offline --locked -p zg-engine workspace::manifest
```

Relevant output (the requested `tail -30` only shows the empty integration-test
binaries after the lib target, so the lib section is quoted here):

```
running 31 tests
test workspace::manifest::tests::current_gc_layout_round_trips_when_the_writer_includes_it ... ok
test workspace::manifest::tests::manifest_without_gc_layout_is_treated_as_layout_zero ... ok
test workspace::manifest::tests::newer_gc_layout_requires_a_rebuild_with_upgrade_guidance ... ok
test workspace::manifest::tests::old_binaries_fail_closed_on_manifests_with_gc_layout ... ok
... (27 pre-existing manifest tests, all ok)
test result: ok. 31 passed; 0 failed; 0 ignored; 0 measured; 790 filtered out; finished in 0.02s
```

`tail -30` of the same command (integration targets, all filtered):

```
     Running tests/index_version.rs (...)
running 0 tests
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 2 filtered out; finished in 0.00s

     Running tests/noop_fast_path.rs (...)
running 0 tests
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 11 filtered out; finished in 0.00s

     Running tests/r1_public_api.rs (...)
running 0 tests
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 2 filtered out; finished in 0.00s

     Running tests/scan_failures.rs (...)
running 0 tests
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 3 filtered out; finished in 0.00s

     Running tests/storage_crash.rs (...)
running 0 tests
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 2 filtered out; finished in 0.00s
```

Additional checks:

* `cargo test -p zg-engine --lib workspace::` → `64 passed; 0 failed` (broader
  `workspace` module: manifest + index + mod + lock, so all writer call sites compile and
  behave).
* Env-var path sanity: `ZG_GC_LAYOUT=1 cargo test ... workspace::manifest::tests::writes_and_reads_a_single_workspace_root`
  → passes (manifest written with `gcLayout: 1` still reads back and keeps key order).
  The default (unset) path is exercised by the full module run above.
* Zero compiler warnings for the changed crate (`cargo test -p zg-engine --lib --no-run`
  produces no `warning:` lines).
* Manual dump of a written manifest with `gcLayout` confirmed pretty-printed output and
  existing key order (`sourceRoot, scan, indexVersion, storageGeneration, createdTime,
  updatedTime, index, gcLayout`).

## 5. Decisions / ambiguities

1. **Writer had no struct to extend.** `write_workspace_manifest` serialises
   `domain::Workspace` (serialize-only, no `Deserialize`) directly. Changing that type is
   out of scope, so the `#[serde(skip_serializing_if = "Option::is_none")]` field was added
   on a local flatten envelope in `manifest.rs`, which keeps `Workspace` untouched and the
   unset-env output byte-identical. A `serde_json::Value` insertion was rejected because
   key order depends on serde_json's `preserve_order` feature, which differs between
   `-p zg-engine` and full-workspace builds.
2. **Env-var testability without `set_var`.** Edition is 2024, so `std::env::set_var` is
   `unsafe` and would race other test threads. The env read therefore lives only in
   `write_workspace_manifest`, and tests exercise the deterministic inner helper
   (`write_workspace_manifest_with_gc_layout(path, &workspace, None|Some(v))`). The env path
   itself was validated manually via `ZG_GC_LAYOUT=1 cargo test` (see above); there is no
   automated test that mutates process env.
3. **Round-trip through a reader→writer cycle drops `gcLayout` unless the env is set.** The
   field is intentionally not part of `Workspace` state (task says do not change the native
   manifest), so a manifest read and re-written by a process *without* `ZG_GC_LAYOUT`
   loses the marker. This matches "write gcLayout ONLY when ZG_GC_LAYOUT is set" and keeps
   old-binary compatibility, but the GC stage must ensure the env is set for every writer
   that publishes a GC-layout index.
4. **Malformed `gcLayout` values.** A non-numeric value yields `None` in `ManifestHeader`
   (treated as absent, i.e. v0) so the tolerant header still parses; the strict
   `ManifestFields` pass (`Option<u32>`) then fails closed with
   `invalid workspace manifest ...` → `RebuildRequired`. So malformed values cannot be
   silently accepted.
5. `gcLayout` is *not* consulted for `unbuilt` (no `indexVersion`) manifests beyond the
   `> GC_LAYOUT_VERSION` check: a future layout still forces a rebuild path even for a
   disabled index. This is deliberately fail-closed.

## 6. Residual risks / notes

* No automated coverage of the `ZG_GC_LAYOUT` environment read itself (see decision 2).
* The marker is advisory for the *writer*: nothing yet forces GC-capable code paths to set
  `ZG_GC_LAYOUT`; that is follow-up work for the GC stage itself.
* Tests ran with `CARGO_TARGET_DIR=/home/masis/src/.tmp/premerge-audit-20261204/target/gc`
  (shared audit target dir); no build artifacts were added to the worktree
  (`git status` shows only the two source files).
* Worktree was not committed, pushed, or removed, per instructions.

## Review addendum (parent session, 2026-12-05)

Subagent delivered M3 (layout guard). Parent review found one correctness gap
and added M5.

### Fixed after review: the layout version was not sticky

`write_workspace_manifest` derived `gcLayout` from `ZG_GC_LAYOUT` on every
write, so unsetting the flag would silently drop the field and let an old
binary merge the new layout back. Now the writer reads the existing manifest and
keeps `max(existing, requested)`; once published, the guard cannot be removed
by unsetting the flag. Test: `gc_layout_is_sticky_when_the_opt_in_flag_is_removed`.

### M5: iterator/maintenance exclusion

- `SharedStore` gained `maintenance: RwLock<()>`; lock order is always
  gate -> state.
- `list_files`, `list_file_paths`, `list_file_attributes` take the gate shared
  before the state lock.
- `finalize_writes_detailed` takes it exclusive across the native optimize
  calls.
- **Writes are deliberately not gated.** Native `optimize` phase 2 is documented
  as "lock-free optimize. Readers and writers proceed freely"
  (`collection.cc:996`), and the existing
  `fragment_optimize_allows_concurrent_writes_and_queries` test passes. An
  attempted write gate was reverted after review: it broke that guarantee and
  would block writes for the whole merge (up to 97 s on Ricons) with no native
  basis. The SIGABRT exclusion in the ignored test concerns open iterators, not
  writes.
- `optimize_with_backoff` retries an "iterators are open" rejection (25/50/100
  ms); a persistent rejection defers maintenance (`index_optimize_deferred`),
  keeps the marker and dirty flags, and does not fail the indexing pass.
- Existing test `fragment_optimize_releases_the_store_state_lock_for_readers`
  now probes the state lock directly (the old version used `list_files`, which
  is intentionally gated now). New test `iterator_reads_wait_for_native_optimize`
  pins the gate behaviour.

### Results

- `workspace::manifest`: 32 passed
- `workspace`: 80 passed
- `storage`: 201 passed, 0 failed, 7 ignored

### Commit

- Worktree: `/home/masis/src/.tmp/premerge-audit-20261204/wt-gc`
- Branch: `fix/gc-stage1-20261205`
- Commit: `9a820fa5` — `fix(storage): guard the GC layout and serialize iterators against maintenance`
