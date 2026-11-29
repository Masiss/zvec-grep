# Arm 3 report — NO-GO

Verdict: **NO-GO at v2.1** for the existing
`ZVEC_RAG_QUERY_COVERAGE_SELECT` policy combined with TES. No source edits were
made; no held-out-v3 or latency run.

## Result

- TES v2.1 baseline: Rust 16/16 semantic-complete, C# 16/16.
- A3: Rust 4/16, C# 13/16.
- Semantic assertions: Rust 89/89 → 51/89; C# 112/112 → 97/112.
- Macro precision: Rust .087753 → .043695; C# .022327 → .021592.
- All four semantic/precision gates failed.

The generic term-coverage budget selector destroys the qualified TES evidence
surface; it is not a viable Arm 3 candidate. The 13 budget-loss assertions
require a source-aware/action-aware selector, not raw term coverage.

Artifacts: `v21-quality/{RESULTS.json,GATES.json}`, `v21-run.log`,
`v21-gates.log`, host receipts.
