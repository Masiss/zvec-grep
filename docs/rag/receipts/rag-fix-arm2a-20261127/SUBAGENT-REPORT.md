# Arm 2A subagent report — filename-stem/function-anchor collision

Date: 2026-11-27  
Repository: `/home/masis/src/zvec-grep-rust-rag-20261126` (worktree
`work/recover-rag-evidence-20261126`, base HEAD
`3178c8fcba40697054ed564c31a6c1be200dda3c`)  
Authoritative output path: `/home/masis/.cache/zvec-grep/rag-fix-arm2a-20261127/SUBAGENT-REPORT.md`

## Scope and guidance

Read first: root `AGENTS.md`, `rust/AGENTS.md`,
`rust/crates/zg-engine/src/models/AGENTS.md`, `ARM2A-PREREG.md`,
`ARM2A-CHILD-BRIEF.md`, the H3R03 section of `PIPELINE-AUDIT.md`, and the Arm 2A
section of `rust/docs/rag-answer-evidence-fix-plan-20261127.md`. No nested
`AGENTS.md` applies directly to `fragment_recovery/targeted.rs`.

Only `rust/crates/zg-engine/src/pipelines/indexed_search/fragment_recovery/targeted.rs`
was modified. Its two pre-existing untracked plan docs in `rust/docs/` were left
untouched. No commit, staging, benchmark, latency run, full suite, tune, reindex,
deploy, default change, or subagent spawn was performed.

## Design

1. `reserve_actions()` now reads `ZVEC_RAG_FILENAME_ANCHOR_FIX` once and accepts
   the value as an explicit boolean only when the environment variable is the
   exact string `"1"`; absent, non-UTF-8, or any other value leaves the fix off.
   It immediately delegates to a new private
   `reserve_actions_with_anchor_policy(query, candidates, baseline,
   filename_anchor_fix)`, which contains the unchanged TES body.
2. The existing inline construction of `function_anchors` was replaced with
   `function_anchors_for(&anchors, filename_anchor_fix)`. With the flag off the
   filename-stem set is empty and the resulting anchor set is exactly the prior
   set (strong anchors containing `_`).
3. With the flag on, `function_anchors_for` derives normalized stems from
   `anchors.files` via `Path::file_stem()` + `normalize()`, and removes a strong
   anchor only when `normalize(anchor)` equals one of those stems. The existing
   `!function_anchors.is_empty() && function_anchors.is_subset(&baseline_symbols)`
   early return, tier assignment, sort keys, caps, stop rules, and all other TES
   behavior are unchanged.
4. Tests inject the boolean into `reserve_actions_with_anchor_policy` instead of
   mutating process-global environment variables. This exercises the full TES
   policy while keeping parallel unit tests deterministic; the only untested-in-
   isolation line is the exact-string environment read in `reserve_actions()`.

The fixture names are synthetic (`report_template.rs`, `textwrap.rs`); no case
IDs, answers, gold spans, or benchmark literals were added to code or tests.

## Tests added

All in `targeted.rs` under `#[cfg(test)] mod tests`:

- `filename_stem_anchor_does_not_suppress_reserve_with_fix_enabled` — a baseline
  symbol named like an explicit filename stem no longer causes a false global
  early return when the fix is on; one tier-5 `filename` reserve is selected.
- `filename_stem_anchor_still_suppresses_reserve_with_fix_disabled` — the same
  fixture still returns zero reserves with the fix off (flag-off parity).
- `genuine_function_anchor_still_suppresses_reserve_with_fix_enabled` — an
  unrelated genuine underscore function anchor still fires the early return
  even when a filename is mentioned and the fix is on.

Shared helper: `filename_stem_collision_fixture()` and constant
`FILENAME_STEM_QUERY`.

## Commands and results

Resource precheck (no download/index/build from scratch; reused existing target
dir and ORT library):

```
df -h /home/masis/.cache/zvec-grep /tmp
free -h
```

Result: root filesystem 460G size / 17G available (97% used); `/tmp` tmpfs 7.7G
size / 5.2G available; RAM 15Gi total / 4.6Gi available; swap 23Gi total /
4.3Gi available. Expected incremental build artifact was only the recompiled
`zg-engine` test binary in the existing target dir, well below the available
space; no abort threshold was approached.

Initial formatting check (from `.../rust`):

```
cargo fmt --all -- --check
```

Result: failed on one overlong test `item(...)` call line in `targeted.rs`.
Applied formatting and rechecked:

```
cargo fmt --all
cargo fmt --all -- --check
```

Result: both exited 0; second check printed no diff. Only `targeted.rs` changed.

Focused tests (from `.../rust`, bounded environment exactly as briefed):

```
mkdir -p /tmp/zvec-grep-arm2a-20261127
CARGO_TARGET_DIR=/home/masis/.cache/zvec-grep/rag-engine-port-20261127/target \
CARGO_BUILD_JOBS=2 \
TMPDIR=/tmp/zvec-grep-arm2a-20261127 \
ORT_DYLIB_PATH=/home/masis/.cache/zvec-grep/rag-engine-port-20261127/bundle-tes-clean/lib/libonnxruntime.so.1 \
cargo test -p zg-engine --lib fragment_recovery::targeted::tests -- --nocapture
```

Result: compiled `zg-engine v0.3.0-rc.3` in 29.80s; `running 11 tests`;
`test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 857 filtered out;
finished in 0.01s`. All three new tests passed, as did the eight pre-existing
targeted tests. No full suite, clippy, release build, benchmark, or held-out run
was executed, per the task boundary.

Final status check:

```
git status --short
git diff --cached --name-only
```

Result: ` M rust/crates/zg-engine/src/pipelines/indexed_search/fragment_recovery/targeted.rs`
plus the two pre-existing untracked plan docs; staged file list empty.

## Concerns / residual risks

- Per the prereg sequence, C0/TES pack byte parity, v2.1, held-out-v3, token
  budget, latency, and qualification gates are parent-side and were not run
  here. This child report does not claim any semantic or benchmark result.
- The exact-string environment wiring is a single `std::env::var(...).is_ok_and(...)`
  expression; tests deliberately exercise the injected policy boolean rather
  than mutating global process state. Parent review should confirm this test
  seam is acceptable.
- Stem extraction uses `Path::file_stem()` and the crate's existing `normalize()`;
  filenames with unusual multi-part extensions are normalized from the full
  stem, matching the preregistered "normalized filename stem" rule. Only the
  early-return anchor set is affected; no tier or scoring predicate was edited.
- Changes remain uncommitted for parent review as required.
