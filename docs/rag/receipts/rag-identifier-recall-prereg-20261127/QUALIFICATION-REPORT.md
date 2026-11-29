# Arm 1 qualification report — NO-GO

Date: 2026-11-27  
Verdict: **NO-GO at frozen v2.1.** Candidate rejected and source restored.

## Implementation

Subagent implemented the bounded default-off `ZVEC_RAG_IDENTIFIER_RECALL=1`
two-hop FTS recall arm in:

- `pipelines/indexed_search/identifier_recall.rs`
- `pipelines/indexed_search/mod.rs`
- `pipelines/indexed_search/pipeline.rs`

Parent review accepted scope. Parent verification:

- `cargo fmt --all -- --check`: PASS
- focused identifier-recall tests: 6 passed / 0 failed
- full `zg-engine --lib`, serial isolated `/tmp`: 844 passed / 0 failed /
  28 ignored
- release build: PASS

Research binary SHA-256:
`b3cecc0dc7975347f46a46d3380626b483a6e2c944d4dfd07493f71ec50c48fb`

## Frozen v2.1 result

Arms: C0, TES, ID (`TES + identifier recall`).

- C0 and TES packs remained byte-identical to baseline.
- Zero integrity/surface/cap errors and zero protected mutation.
- ID regressed both splits:

| Split | TES semantic-complete | ID semantic-complete | TES precision | ID precision |
|---|---:|---:|---:|---:|
| rust | 16/16 | **12/16** | .087753 | **.071186** |
| csharp | 16/16 | **14/16** | .022327 | **.018527** |

Semantic assertion coverage dropped 89/89 → 81/89 (rust) and 112/112 →
100/112 (C#). Regression cases: `H2R02`, `H2R04`, `H2R05`, `H2R16`, `H2C06`,
`H2C07`.

Failed gates:

- both `semantic_coverage_not_lower`
- both `no_semantic_complete_regression`
- both `macro_precision_not_lower`

## Interpretation

The two-hop FTS expansion changed the candidate pool and TES reserve selection,
displacing answer-bearing baseline evidence. It did not demonstrate recovery of
the eight audit-proven recall losses before the gate failed.

Per the preregistration:

- Held-out-v3 was **not run**.
- Latency was **not run**.
- No tuning was attempted after the failure.
- Candidate patch saved as `candidate.patch`.
- Source restored to HEAD `3178c8f`; worktree has only the two untracked plan
  docs.

## Artifacts

- `v21-quality/{RESULTS.json,GATES.json}`
- `v21-run.log`, `v21-gates.log`, `v21-host-before.txt`,
  `v21-host-after.txt`, `v21-time.txt`
- `logs/parent-verification.log`
- `build-info.json`, `BUNDLE.sha256`
- `candidate.patch`
