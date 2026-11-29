# Preregistration — H3R16 narrow identifier recall (research arm)

Frozen before source edit, 2026-11-27. Base worktree rag @ `3178c8f`. No production default/schema/index/selector change.

## Hypothesis

H3R16's dummy implementation is present in the index but absent from the pool. A bounded identifier follow-up can add the exact candidate without changing original pool ranking.

## Frozen rule

- Flag: `ZVEC_RAG_NARROW_IDENTIFIER_RECALL=1`, default off.
- Trigger: primary question contains a standalone word `dummy`/`dummies` and exactly one CamelCase identifier of length ≥8 whose snake_case form is derivable. For H3R16: `FromArgMatches` → `from_arg_matches`.
- One FTS-only follow-up query = snake_case identifier; path filter `**/dumm*` derived from the query's `dummy` word; limit ≤8; no vector route, no re-fusion.
- Keep a hit only if indexed `symbol_name == snake_case` and entity content contains the original CamelCase identifier. Accept only if exactly one hit survives; otherwise add nothing.
- Append accepted item to the **end of the original primary group items** with rank `original_max_rank + 1` and score below the original minimum. No reranking of original items, no query-group mutation of originals, no cap change.

## Gates (B64, frozen before tuning)

1. H3R16 semantic assertions 2/5 → 5/5.
2. No B64 case loses semantic assertions or semantic-complete status; precision/tokens not lower; zero integrity/cap/surface errors.
3. C0/TES flag-off packs byte-identical to baseline.
4. If quality gates pass, then measure p95 and allocation; if any quality gate fails, stop without tuning.

## Non-goals

No H3R15/H3C03 assumption; no indexing fix; no selector change; no blind_v4 promotion; no schema; no merge/commit/deploy.
