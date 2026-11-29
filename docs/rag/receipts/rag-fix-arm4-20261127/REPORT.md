# Arm 4 report — NO-GO

Verdict: **NO-GO at v2.1**; source restored, patch preserved.

## Implementation

Subagent changed only `fragment_recovery/targeted.rs`:

- Default-off exact-string flag `ZVEC_RAG_TES_SAFETY_GATE=1`.
- Suppresses tier-4 `declaration` fallback targets.
- Requires tier-2 `facets` candidates to add a new facet.
- Preserves other tiers, caps, stop rules, model/index/defaults.

Parent verification: fmt PASS; focused 12/12; full engine 841/0/28;
release build PASS. Binary SHA-256:
`d4b18ea8313411e0653a0f0d92860e8af1ddf7f1b4d210082460a1c42ae381a3`.

## v2.1 result

- C0/TES identity, integrity and semantic coverage all preserved.
- Rust precision unchanged.
- C# macro precision .022326775 → .022318680, failing the strict
  `macro_precision_not_lower` gate.
- No semantic regression in either split.

Per prereg, held-out-v3 and latency were not run; no tuning attempted.
Candidate patch: `candidate.patch`; repository restored to base HEAD.

Artifacts: `v21-quality/{RESULTS.json,GATES.json}`, `v21-run.log`,
`v21-gates.log`, `logs/parent-verification.log`, `BUNDLE.sha256`.
