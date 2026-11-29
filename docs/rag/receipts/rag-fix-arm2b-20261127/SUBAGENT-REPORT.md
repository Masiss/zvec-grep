# Arm 2B implementation report

## Scope and provenance

- Preregistration: `/home/masis/.cache/zvec-grep/rag-fix-arm2b-20261127/ARM2B-PREREG.md`
- Worktree: `/home/masis/src/zvec-grep-rust-rag-20261126`
- Base/current HEAD: `3178c8fcba40697054ed564c31a6c1be200dda3c` (unchanged; no commit)
- Authorized edits: only `rust/crates/zg-engine/src/pipelines/indexed_search/fragment_recovery/targeted.rs` (implementation plus inline `mod tests`).
- Working tree after edits: `M` targeted.rs; the two pre-existing untracked plan docs under `rust/docs/` were not touched. No staged files.

## Implemented rule

With `ZVEC_RAG_IMPLICIT_ENTITY_TRIGGER=1` only:

1. `normalize(query)` is split into tokens; adjacent token windows of two are retained only when both words have length > 1, are absent from the inherited `STOPWORDS`, and are absent from a generic action/preposition list (`IMPLICIT_NON_ENTITY_WORDS`). Retained pairs become snake_case anchors such as `account_comment`.
2. A candidate gets an implicit strong match only when a code entity is present and a query pair's compact form occurs in its source-local metadata text (symbol, scope, signature, or documentation). No gold, case IDs, answer literals, case-specific synonyms, or benchmark file names are encoded.
3. The implicit match is a fallback tier-4 `"symbol"` TES scoring route placed **after all existing tier routes**, so explicit filename, stem, symbol, scope/declaration, weak-symbol, and facet routes keep their existing tier/kind. Eligibility filters, function-anchor early return, selection stop condition, item/byte caps, selection loop, sort order, pipeline, ranking, budget, C0, and all other arms are unchanged.
4. Implicit pairs are stored separately from `Anchors::strong`; they never enter the function-anchor suppression set and never feed `raw_exact`/`scope_strong` stop conditions.
5. Flag-off path delegates to the same helper with `implicit_enabled = false`, preserving the legacy scoring path. No env var mutation occurs in tests.

## Tests added (all in targeted.rs `mod tests`)

- `implicit_entity_trigger_is_default_off_and_source_local`: flag-off helper returns empty; public `reserve_actions` matches flag-off legacy result when the env flag is not `1`; flag-on selects the source-local entity as tier-4 `"symbol"`.
- `implicit_entity_trigger_ignores_stopwords_and_action_words`: generic action words (`create`, `return`) and stopword-broken adjacency do not activate the trigger.
- `implicit_entity_trigger_requires_source_local_entity_support`: a query pair with no supporting entity metadata does not activate.
- `implicit_entity_trigger_preserves_cap_and_stop_behavior`: three implicit-supported candidates still stop at the existing two-item cap with unchanged tier-4 `"symbol"` roles.

## Commands run

All commands ran from the worktree. Shared environment for test/clippy commands:

`TMPDIR=/tmp/zvec-grep-arm2b-20261127 CARGO_TARGET_DIR=/home/masis/.cache/zvec-grep/rag-engine-port-20261127/target CARGO_BUILD_JOBS=2 ORT_DYLIB_PATH=/home/masis/.cache/zvec-grep/rag-engine-port-20261127/bundle-tes-clean/lib/libonnxruntime.so.1`

1. `cargo fmt --all --manifest-path rust/Cargo.toml` — passed (rustfmt expanded the new const list).
2. `cargo fmt --all --manifest-path rust/Cargo.toml -- --check` — passed.
3. `cargo test --manifest-path rust/Cargo.toml -p zg-engine --lib targeted::tests -- --nocapture` — passed: 12 passed, 0 failed, 0 ignored, 857 filtered out.
4. Same focused test command with `ZVEC_RAG_IMPLICIT_ENTITY_TRIGGER=1` — passed: 12 passed, 0 failed, 0 ignored, 857 filtered out. This also confirmed no existing targeted test changes tier/kind under the flag.
5. `cargo clippy --manifest-path rust/Cargo.toml -p zg-engine --lib -- -D warnings` — failed on 39 pre-existing warnings in other files (`fragment_recovery.rs`, `pipeline.rs`, `ranking/mod.rs`, etc.); `grep -n "targeted.rs" clippy.log` returned no findings. No clippy change was made outside the authorized file.
6. `git diff --check` — passed.
7. `git status --short` — `M rust/.../targeted.rs` plus the two pre-existing untracked plan docs; no staged files.
8. `git diff --numstat -- rust/.../targeted.rs` — 303 insertions, 6 deletions.

## Not run (per task boundary)

No full suite, benchmark v2.1/v3, quality gates, latency, tuning, reindex, commit, merge, push, deploy, worktree/spawn operations, or production flag changes.

## Residual risks / next step

- Runtime quality evidence is absent by design: no v2.1 first-pass gate, no v3 confirmation, no token/precision measurement. Parent must run the preregistered gates before any promotion.
- Clippy is not clean workspace-wide due to pre-existing warnings outside the edited file; targeted.rs itself has no clippy findings in this run.
- Focused tests are gold-blind unit fixtures; they do not prove the benchmark's two target cases recover assertions.
- Recommended next step: parent review the diff, then run the preregistered v2.1 C0/TES identity and quality gates with the flag on; stop on regression and only then consider v3.
