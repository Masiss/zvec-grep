# Roadmap execution prereg — P0/P1 (2026-11-28)

Base: RAG branch `088fa23` (ignore-policy fix committed); TES binary `bundle-tes-clean/bin/zg` SHA `6572433457…`; no engine patch, no reindex, no production/default/schema change.

## Scope

- Development batch: 48 cases (24 Rust, 24 C#), sourced by ascending sha256(relative path) from real source files unused by v2.1/v3.1/v4.1/v5; 12 with locator, 12 without per split (one vague replaced per split).
- Confirmation batch: 48 cases (24 Rust, 24 C#), disjoint source files, 12 challenge pairs per split: same function name/operation, different owner/arm; questions built before any TES run.
- Gold assertions/spans are literal source lines captured into the frozen benchmark before outputs. No TES outcome used in selection.
- Run all 96 cases; if fewer than 10 confirmed opportunities in pool, report inconclusive, not pass.

## Arms frozen before P1 measurement

A = frozen TES pack/trace. B = choose among existing windows by query-derived demand, cap unchanged. C = same as B but allow line-aligned subranges fully inside existing windows. D = C with guard-action linkage masked (abstain on relation-only cases).

Oracle upper bounds (hand-labeled demand, oracle window/segment) are diagnostic only; never counted as automated result.

## Budget and abort

- External root only: `~/.cache/zvec-grep/rag-roadmap-20261128/`.
- Abort if disk available <2 GiB, any single replay >15 min, or source/index/benchmark mutation detected.
- Snapshot disk/RAM/load/process before and after each measurement phase.
- No fourth worktree; no commit/merge/deploy; no auto-apply from P1 to engine.
