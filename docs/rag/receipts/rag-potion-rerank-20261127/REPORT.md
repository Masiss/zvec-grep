# Arm P1 report — potion similarity rerank: NO-GO

Date: 2026-11-27  
Verdict: **NO-GO on v3.1 confirmation**; v2.1 passed. Candidate rejected and
source restored.

## Implementation

Subagent added a default-off exact-string flag
`ZVEC_RAG_POTION_RERANK=1`:

- fragment-flow only;
- reuses existing potion query vector/model lease;
- embeds at most 64 candidate fragments;
- adds a bounded cosine term up to 0.08;
- fail-closed on missing vector/model/shape errors;
- optional trace field `potion_bonus`;
- deterministic ties and no flag-off trace change.

Parent verification:

- fmt PASS
- focused potion tests 2/2
- full `zg-engine --lib` 843/0/28
- release build PASS
- binary SHA-256:
  `934097995d09b8ee1470b4fa33a91f56c9baa28db0d39dbb2b16ca6315de3e9d`

## v2.1 — PASS

- C0/TES identity preserved.
- Rust/C# semantic-complete 16/16 unchanged.
- Rust precision .087753 → .087769; C# .022327 → .022724.
- Mean tokens down in both splits.
- No semantic or integrity regression.

## v3.1 index-fixed confirmation — FAIL

Benchmark:
`d4c7362b0e0d852d2c56ba2b61a3b478e542b07c9682c5a369b385ac69e19ae2`

- Rust semantic 55/70 → 55/70; precision .021026 → .021139; tokens down.
- C# semantic 72/89 → 72/89; precision **.029878 → .029768**.
- Failed `csharp_macro_precision_not_lower`.

The raw gate also reported `zero_protected_mutation: false` because the v3.1
harness classified the new corpus-root Proxima cache as protected. Recomputing
with the configured model-cache paths gives **0 protected changed/added** and
only the two known operational Proxima read caches changed. This is a harness
classification issue, not a corpus mutation.

Per prereg:

- no latency run;
- no tuning after v3.1;
- patch preserved as `candidate.patch`;
- source restored to `3178c8f`.

## Interpretation

The historical potion audit was right that P1 is the only plausible potion
reuse: it is safe and improves v2.1 slightly. On the harder index-fixed held-out
set, it slightly harms C# precision without adding semantic recovery. Combined
with the earlier “no headroom for late interaction” finding, this closes the
current potion-rerank path.

## Artifacts

- `v21-quality/{RESULTS.json,GATES.json}`, `v31-quality/{RESULTS.json,GATES.json}`
- `logs/parent-verification.log`, `build-info.json`, `BUNDLE.sha256`
- `v21-run.log`, `v31-run.log`, host/time receipts
- `candidate.patch`, `SUBAGENT-REPORT.md`
