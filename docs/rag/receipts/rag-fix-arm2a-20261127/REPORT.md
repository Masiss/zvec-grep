# Arm 2A report — QUALITY PASS, NO PROMOTION

Date: 2026-11-27  
Verdict: quality gates PASS, but the arm delivered **no semantic recovery** and
was not retained. Source restored to `3178c8f`; patch preserved.

## Implementation

Subagent changed only `fragment_recovery/targeted.rs`:

- New exact-string default-off flag `ZVEC_RAG_FILENAME_ANCHOR_FIX=1`.
- Excludes explicit filename stems from the global function-anchor early return.
- Adds three gold-blind tests.

Parent verification:

- fmt PASS
- focused TES tests: 11 passed / 0 failed
- full `zg-engine --lib` serial isolated `/tmp`: 840 passed / 0 failed /
  28 ignored
- release build PASS
- binary SHA-256:
  `7abe01a96b66cf31090ddef525108bd1f8ae4f5a67b4f3c95da15f36227894f0`

## Quality

### Frozen v2.1 — PASS

- C0 and TES byte-identical to baseline.
- Rust/C# semantic-complete remained 16/16.
- Rust precision .087753 → .087764; C# unchanged.
- No integrity/budget/surface errors.

### Held-out-v3 — PASS gates, no benefit

- C0/TES identity preserved.
- Rust semantic 54/70 → 54/70; C# 72/89 → 72/89.
- Rust precision .019120 → .019128; C# unchanged.
- Mean tokens Rust 7972.69 → 7959.06; C# unchanged.
- Zero integrity/budget/surface errors and zero protected mutation.

Per-case effect:

- `H3R03`: TES targets 0 → 2, but correct 0 → 0 and semantic still incomplete.
- `H3R09`, `H3R16`, `H3C09`: no activation and no change.

The early-return collision was real, but simply enabling TES there selected two
wrong fragments. This confirms the audit's separate budget/selection bottleneck.

Latency was not run because the arm was not retained: it has no demonstrated
quality benefit. This is a utility decision, not a failed latency gate.

## State

- Candidate patch: `candidate.patch`
- `targeted.rs` restored to base HEAD.
- Worktree has only the two untracked plan docs.
- No commit, merge, push, deploy, reindex, model/index/cap change.

## Artifacts

- `v21-quality/{RESULTS.json,GATES.json}`
- `v3-quality/{RESULTS.json,GATES.json}`
- `logs/parent-verification.log`, `build-info.json`, `BUNDLE.sha256`
- host/time receipts and run logs.
