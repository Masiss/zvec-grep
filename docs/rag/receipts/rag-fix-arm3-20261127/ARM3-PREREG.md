# Arm 3 preregistration — existing query-coverage budget selector

Date: 2026-11-27  
Base HEAD/binary: qualified `3178c8f` clean bundle  
Arm: `A3 = TES + ZVEC_RAG_QUERY_COVERAGE_SELECT=1`

## Evidence

The audit assigned 13/33 missing assertions (39.4%) to
`in_pool_lost_budget_or_diversity`. The engine already contains an env-gated
`coverage_budget_select()` in `context.rs:631-696` that ranks candidates by
normalized query-term coverage before rank, deduplicates candidates, enforces
0.9 overlap and applies the unchanged 24 KiB/64-item caps.

This arm tests that existing opt-in selector with TES, without new code.

## Scope

No source edits, build, model/index/ranker/cap/default change.

Compare:

- C0 = frozen baseline
- TES = qualified baseline
- A3 = TES + query-coverage selector

## Gates

C0/TES identity; no semantic-complete regression; semantic assertion coverage
and macro precision not lower; mean tokens <=1.10x; zero integrity/budget/
surface errors and protected mutation. Frozen v2.1 first; held-out-v3 only if
v2.1 passes. Stop on primary regression; no tuning.

Upper bound: 13 budget-loss assertions, overlapping earlier arms.
