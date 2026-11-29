# Arm 1 preregistration — gold-blind identifier/action recall

Date: 2026-11-27  
Base HEAD: `3178c8fcba40697054ed564c31a6c1be200dda3c`  
Flag: `ZVEC_RAG_IDENTIFIER_RECALL=1` (new, default-off)

## Hypothesis

Eight proven missing assertions are present in the index but not recalled by
the original natural-language hybrid query. A bounded two-hop FTS expansion can
recover them without changing the model, index, ranker defaults or caps:

1. Focused FTS subqueries retrieve code that mentions the requested action.
2. Code identifiers extracted from those recalls nominate exact follow-up FTS
   queries for definitions/implementations.

## Evidence

- `H3R15`: exact `default_missing_value` probe retrieves the answer fragment.
- `H3R16`: exact `from_arg_matches` probe retrieves the dummy implementation.
- `H3C03`: exact `GenEmployeeTotalByOrgQuery` probe retrieves the definition.
- Focused probes such as `missing values`, `FromArgMatches dummy`, and
  `SQL function calls` retrieve related code/identifiers, supporting the
  two-hop approach.

These diagnostics establish feasibility only, not quality or latency.

## Scope

In scope:

- Opt-in recall expansion in the RAG fragment flow.
- A bounded set of focused FTS subqueries derived from the original question.
- Extraction of code identifiers from the top focused recalls.
- Exact follow-up FTS routes for nominated identifiers.
- Deterministic ordering, deduplication, route IDs and trace provenance.
- Focused tests for expansion bounds, identifier extraction, flag-off parity,
  and deterministic ties.

Out of scope:

- Changes to TES, no-activation triggers, budget selection or target safety.
- Vector/model changes, new model calls, embedding changes or training.
- Index/schema/storage changes or reindex.
- Cap increases or production-default changes.
- Gold spans, case IDs, answer literals or benchmark-specific synonym tables.
- Quality tuning after held-out-v3 results are seen.

## Bounded algorithm

The child may choose the smallest maintainable implementation consistent with:

- At most 4 focused FTS subqueries.
- At most 20 initial focused hits examined for identifier extraction.
- At most 12 unique follow-up identifier queries.
- Existing recall depth and storage limits; no unbounded enumeration.
- Follow-up routes are FTS only.
- Identifier extraction recognizes snake_case and CamelCase/camelCase code
  identifiers, excludes language keywords/stopwords, and is deterministic.
- Existing original hybrid routes remain intact.
- Fusion/normalization accounts for added routes so scores remain bounded.
- Flag-off path is byte-for-byte unchanged.

## Primary quality gates

Evaluate frozen v2.1 first; held-out-v3 only after v2.1 passes.

- No semantic-complete case regression in either split.
- Semantic assertion coverage not lower in either split.
- Macro precision not lower in either split.
- Mean tokens <=1.10x baseline TES.
- Zero integrity, budget, coordinate or CLI/pack surface errors.
- Protected source/benchmark/model/index-manifest hashes unchanged.
- C0 packs identical to baseline.
- Stop on any primary regression; do not tune after v3.

Diagnostic metrics:

- Recall of the eight proven assertions.
- Number of added routes/hits and target accuracy.
- Per-case precision changes.

Latency is run only if quality passes; require p95 <=1.10x baseline TES and zero
failures.

## Expected ceiling

Eight assertions: two in H3R15, three in H3R16, three in H3C03. At most two
complete cases plus partial H3C03. This is an upper bound, not a forecast.

## Execution

1. Parent reviews this preregistration.
2. Child implements only the recall arm and tests; leaves diff uncommitted.
3. Parent reviews and runs focused/full verification.
4. Build research binary and run v2.1 quality.
5. Run held-out-v3 only if v2.1 passes.
6. Stop/reject on regression; preserve all receipts.
