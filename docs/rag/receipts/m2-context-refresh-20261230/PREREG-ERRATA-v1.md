# Preregistration erratum — context refresh cache

**Date:** 2026-12-30 · written after the first affected-suite run and before the corrected rerun.

The initial preregistration named candidate/need state as the cache key and identified candidate deltas as invalidation points. The first release retrieval filter exposed two existing tests whose transitions showed additional inputs to acquisition-context state:

- seen_evidence changes whether a focal enclosing read is still pending.
- seen_queries changes whether a checked source cue remains a live acquisition lead.

The implementation therefore invalidates the cached context state on either ledger mutation as well as on every candidate add/merge (which also covers intermediate-byte allowance changes). The direct test fixture mutations now use the same invalidation seam as production. No test was weakened. The initial filter had 57 passes, 2 failures and 2 ignored; the two failures were stale-cache invalidation defects, not accepted results. The unchanged-state reuse hypothesis and parity gate remain unchanged.
