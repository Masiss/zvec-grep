# Arm 2B report — NO-GO

Date: 2026-11-27  
Verdict: **NO-GO at v2.1.** Candidate rejected; source restored to `3178c8f`.

## Implementation

Subagent changed only `fragment_recovery/targeted.rs`:

- Exact-string flag `ZVEC_RAG_IMPLICIT_ENTITY_TRIGGER=1`, default-off.
- Adjacent content-word pairs become conservative implicit anchors.
- Implicit anchor match adds a tier-4 `symbol` TES route only.
- No changes to eligibility, caps, stop rules, pipeline, ranking or budget.
- 12 focused TES tests passed; full engine 841/0/28; release build PASS.
- Binary SHA-256:
  `483154a83f8f9ce21d426995aa9927e4a3cc9f9533b813ea3e43e0bfd7299148`

## v2.1 result

- C0/TES identity and integrity passed.
- Rust semantic coverage 89/89 → 86/89.
- Rust semantic-complete 16/16 → 15/16; regression `H2R14`.
- Rust precision .087753 → .086458.
- C# metrics unchanged.

Failed gates: rust semantic coverage, no regression, macro precision.

Per prereg, held-out-v3 and latency were not run; no tuning attempted.
Candidate patch preserved in `candidate.patch`; repository restored.

## Artifacts

- `v21-quality/{RESULTS.json,GATES.json}`
- `logs/parent-verification.log`, `build-info.json`, `BUNDLE.sha256`
- `candidate.patch`, `SUBAGENT-REPORT.md`
