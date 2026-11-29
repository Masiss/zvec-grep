# Targeted Evidence Selection — implementation preregistration

## Scope

Implement one opt-in policy, `ZVEC_RAG_TARGETED_EVIDENCE=1`, on branch
`work/recover-rag-evidence-20261126`. No reindex, model change, ranker change,
production default change, merge, push or deploy.

Benchmark input: `rag-heldout-v2.1-20261127/benchmark.json`, SHA-256
`a8c643d9f36f6cba8b13b47a5dd4e42b7cdb52eef4cea5d677636ce997e56b39`.

## Policy

- Operates on existing `ContextItem` pool and C0 baseline only.
- Fragment/declaration-level reserve, not file-level absence.
- Source-local gaps by `(path, file_sha256)` for intervals, terms and symbols.
- Maximum 2 items, 2,048 incremental bytes/item, 4,096 total.
- Targets precede C0; final cap remains 24,576 bytes/64 items.
- Exclude test/example paths.
- Route tiers: explicit filename/path stem; exact symbol/scope/declaration;
  supported weak symbol+path; metadata-less multi-facet content.
- No case IDs, gold literals, table names or benchmark-specific branches.

## Gates

1. Flag-off parity 32/32 against v2.1 C0.
2. Recover semantic assertions in H2R07/H2R08/H2R12/H2R14/H2R16/H2C06/H2C15.
3. Preserve all 14 v2 strict all-gold cases and all 25 semantic-complete cases.
4. No per-case precision regression.
5. Zero pack integrity/coordinate/cap errors; <=64 items, <=24,576 bytes.
6. Mean tokens <=1.05x C0; p95 target <=1.10x, hard stop >1.25x.
7. Focused tests, zg-engine suite, fmt and clippy pass.

## Stop rules

- Stop after exact raw symbol match.
- Stop after scope match with action-symbol overlap.
- Stop after Tier-2 candidate covers >=4 facets.
- Stop when extracted facets are covered or quotas are reached.

## Interpretation

Strict byte-exact is diagnostic. Semantic assertion coverage is the primary
quality gate under v2.1. The five Rust recoveries may remain strict-byte failures
because their missing bytes are non-asserted docs/attributes/separators.
