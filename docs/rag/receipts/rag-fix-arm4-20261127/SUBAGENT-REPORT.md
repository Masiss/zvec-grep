# Arm 4 implementation report — TES target safety gate

Date: 2026-11-27  
Base HEAD: `3178c8fcba40697054ed564c31a6c1be200dda3c`  
Worktree: `/home/masis/src/zvec-grep-rust-rag-20261126` (branch `work/recover-rag-evidence-20261126`)  
Prereg: `/home/masis/.cache/zvec-grep/rag-fix-arm4-20261127/ARM4-PREREG.md`

## Scope

Edited only:

- `rust/crates/zg-engine/src/pipelines/indexed_search/fragment_recovery/targeted.rs`

The two pre-existing untracked plan docs under `rust/docs/` were not modified.
No commit, merge, push, deploy, reindex, benchmark, latency run, tune, worktree
change, or subagent launch was performed.

## Implementation

- Added exact-string flag handling for `ZVEC_RAG_TES_SAFETY_GATE`: only the
  literal value `1` enables the gate; unset/absent or any other value leaves the
  qualified baseline behavior unchanged. The flag is read by the public
  `reserve_actions` wrapper on each call.
- Split the policy into a pure `reserve_actions_with_gate(..., safety_gate:
  bool)` so both gate states are exercised deterministically without mutating
  process-wide environment variables in tests.
- When the gate is on, skip a scored candidate only when:
  - it is `tier == 4` with `kind == "declaration"` (the low-confidence
    declaration fallback), or
  - it is `tier == 2` with `kind == "facets"` and `new_facets.is_empty()`
    relative to the already-computed baseline source/path facet set.
- All other classification, eligibility, sorting, stop rules, overlap
  clipping, and the 2-item / 4-KiB caps are untouched. Filename, path-stem,
  exact-symbol, scope-strong, tier-3 weak-symbol, and tier-2 candidates with a
  genuinely new facet remain eligible. No case IDs, gold spans, or benchmark
  answer literals were introduced.

## Tests

Focused tests in the same module (gold-blind synthetic fixtures):

1. `safety_gate_flag_is_exact_and_default_off` — verifies only `Some("1")`
   enables the gate (`None`, `""`, `"0"`, `"true"`, `"01"` do not).
2. `safety_gate_suppresses_tier4_declaration_but_not_flag_off` — identical
   tier-4 declaration fixture is reserved with the gate off and suppressed
   with the gate on.
3. `safety_gate_preserves_explicit_reserve_routes` — gate on still reserves
   tier-5 `filename`, tier-5 `path-stem`, tier-4 `symbol`, tier-4 `scope`, and
   tier-3 `declaration`.
4. `safety_gate_requires_new_facet_for_tier2_reserves` — tier-2 candidate whose
   facets are all already present in the baseline source/path set is reserved
   with the gate off and suppressed with the gate on; a tier-2 candidate with
   one new facet remains reserved.

The eight pre-existing targeted tests were switched to an explicit gate-off
helper for deterministic flag-off parity. The existing cap test now checks the
2-item / 4-KiB bound under both gate states.

## Commands run

All Rust commands used the required environment:

```
CARGO_TARGET_DIR=/home/masis/.cache/zvec-grep/rag-engine-port-20261127/target
CARGO_BUILD_JOBS=2
TMPDIR=/tmp/zvec-grep-arm4-20261127
ORT_DYLIB_PATH=/home/masis/.cache/zvec-grep/rag-engine-port-20261127/bundle-tes-clean/lib/libonnxruntime.so.1
```

- `cargo fmt --all` — passed.
- `cargo fmt --all -- --check` — passed.
- `cargo test -p zg-engine --lib fragment_recovery::targeted::tests -- --nocapture`
  — passed: `12 passed; 0 failed; 0 ignored; 0 measured; 857 filtered out`.
- `git diff --check` — passed (no whitespace errors).
- `git status --short` — only `targeted.rs` modified; the two pre-existing
  untracked plan docs remain untracked; nothing staged.

Pre-build resource snapshot: root filesystem 13 GiB available, `/tmp` 4.1 GiB
available, host memory 5.8 GiB available. No long-running job was started.

## Residual risks / unverified

- No full `zg-engine --lib` suite, release build, frozen v2.1 regression,
  held-out-v3 confirmation, or latency measurement was run, per the task's
  explicit boundary. Those remain parent-side qualification gates.
- The prereg's wording was implemented exactly as `tier4:declaration`; tier-3
  `declaration` weak-symbol reserves are intentionally unchanged.
- The flag parser is an exact `"1"` comparison, so a truthy but non-`1` value
  deliberately does nothing.

```acceptance-report
{
  "criteriaSatisfied": [
    {
      "id": "criterion-1",
      "status": "satisfied",
      "evidence": "Only targeted.rs changed; exact-string default-off flag wrapper plus gate filter for tier4 declaration and no-new-facet tier2; explicit routes, caps, and stop rules unchanged."
    },
    {
      "id": "criterion-2",
      "status": "satisfied",
      "evidence": "fmt and fmt --check passed; focused targeted suite passed 12/12 with required CARGO_TARGET_DIR, CARGO_BUILD_JOBS, TMPDIR, and ORT_DYLIB_PATH; git diff --check passed; no staged files."
    }
  ],
  "changedFiles": [
    "rust/crates/zg-engine/src/pipelines/indexed_search/fragment_recovery/targeted.rs"
  ],
  "testsAddedOrUpdated": [
    "rust/crates/zg-engine/src/pipelines/indexed_search/fragment_recovery/targeted.rs (4 new gate tests; 8 existing tests routed through explicit gate-off helper; cap test checks both gate states)"
  ],
  "commandsRun": [
    {
      "command": "cargo fmt --all && cargo fmt --all -- --check",
      "result": "passed",
      "summary": "Formatting applied to the edited file and workspace format check clean."
    },
    {
      "command": "CARGO_TARGET_DIR=... CARGO_BUILD_JOBS=2 TMPDIR=/tmp/zvec-grep-arm4-20261127 ORT_DYLIB_PATH=... cargo test -p zg-engine --lib fragment_recovery::targeted::tests -- --nocapture",
      "result": "passed",
      "summary": "12 passed; 0 failed; 0 ignored; 857 filtered out."
    },
    {
      "command": "git diff --check && git status --short && git rev-parse HEAD",
      "result": "passed",
      "summary": "No whitespace errors; HEAD unchanged at 3178c8f; one modified file, two pre-existing untracked docs, nothing staged."
    }
  ],
  "validationOutput": [
    "test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 857 filtered out; finished in 0.01s"
  ],
  "residualRisks": [
    "Full suite, release build, v2.1/v3 quality, and latency intentionally not run by this worker",
    "Tier-3 declaration deliberately preserved because the preregistered suppression is tier4-only"
  ],
  "noStagedFiles": true,
  "diffSummary": "targeted.rs: +290/-18 lines, mostly focused gate tests; production change is a flag wrapper, a pure gate predicate, and a 6-line scoped candidate filter.",
  "reviewFindings": [
    "no blockers"
  ],
  "manualNotes": "Implementation left uncommitted for parent review; no benchmark, index, model, default, cap, commit, merge, push, deploy, or worktree changes."
}
```
