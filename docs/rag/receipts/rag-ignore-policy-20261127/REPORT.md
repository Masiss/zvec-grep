# Scoped ignore-policy fix: root-anchor `env/`

Separate work item from recall/selector. Rag worktree remains at `3178c8f`; changes uncommitted.

## Change

`rust/crates/zg-engine/src/file_selection/policy.rs`:

- Default ignored directory `env` is added as `/env/` instead of `env/`.
- Other 36 default directory names and all 23 default file patterns are unchanged.
- Default ignores stay enabled; no schema, manifest field, metadata, or global ignore-off switch.

`rust/crates/zg-engine/src/file_selection/tests.rs`:

- New `env_default_ignore_is_root_anchored_and_keeps_nested_source_modules`:
  - root `env/local.rs` stays ignored;
  - `clap_complete/src/env/mod.rs` and `shells.rs` are discovered under default policy;
  - `use_default_ignores:false` still discovers root `env/` too;
  - direct policy assertions for root ignore and nested inclusion.
- Existing nested `results/` default-ignore test remains unchanged and passes.

Patch: `ignore-policy.patch` SHA-256 `70ca01946c751ab6c06a847ec1c81ef332f819340793236fe9661b554a175179`.

## Verification

- `cargo fmt --all`: PASS.
- `cargo check -p zg-engine --lib`: PASS.
- `cargo clippy -p zg-engine --lib --message-format short`: no warnings in changed files (pre-existing warnings elsewhere untouched).
- `cargo test -p zg-engine --lib file_selection::`: **21 passed, 0 failed, 0 ignored**, including the new scope test and unchanged nested-results test.
- `cargo test -p zg-engine --lib`: **830 passed, 10 failed, 28 ignored**. The 10 failures are the pre-existing environment failures caused by symlink `~/.zvec-grep` (same set as the prior NO-GO receipt), not touched by this change.
- `cargo build -p zg --release`: PASS.

Resource preflight before build: filesystem 460G/453G used (5.2G available), RAM 15Gi with 6.1Gi available, swap 23Gi with 13Gi free. No large index/model operation was run.

## Scope and limitations

- This fixes future discovery/indexing under default ignores. Existing indexes built with the old policy are unchanged; no reindex performed here.
- The H3R10 residual after the v3.1 corpus reindex remains a pack-selection issue, not a reason to reindex again.
- TES, blind_v4, recall research patch, schema, model and production defaults untouched by this fix. Recall research files remain pending NO-GO and uncommitted.

No commit, merge, push, deploy, index rebuild, metadata addition or production-default change.
