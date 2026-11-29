# Arm 2A preregistration — filename-stem/function-anchor collision

Date: 2026-11-27  
Base HEAD: `3178c8fcba40697054ed564c31a6c1be200dda3c`  
Flag: `ZVEC_RAG_FILENAME_ANCHOR_FIX=1` (new, default-off, TES requires
`ZVEC_RAG_TARGETED_EVIDENCE=1`)

## Evidence

`H3R03` query names `help_template.rs`. The token `help_template` contains `_`,
so `query_anchors()` adds it to `strong` as a function identifier. Because the
baseline already contains a symbol with that name, `reserve_actions()` early
returns at `targeted.rs:101-108`, producing zero TES targets even though the two
missing assertions are present in the frozen candidate pool at rank 177.

This is a filename-stem/function-anchor collision, not a recall or cap problem.

## Scope

In scope:

- Exclude identifiers that are stems of explicitly mentioned source filenames
  from the global `function_anchors` early-return set.
- Apply only when the new flag is enabled.
- Keep all other TES anchors, tiers, sort keys, caps and stop rules unchanged.
- Add focused gold-blind tests for the collision and flag-off parity.

Out of scope:

- `H3R09`/`H3C09` implicit trigger repair (separate Arm 2B).
- Any other no-activation case, recall route, ranker, budget, cap, model,
  index, storage format, default or daemon change.
- Benchmark/gold literals in runtime code.

## Bounded implementation

When the new flag is off, current behavior is byte-identical.

When on, build a set of stems derived from `anchors.files`; remove a `strong`
anchor from `function_anchors` only if its normalized form equals a normalized
explicit filename stem. Do not remove arbitrary strong anchors or change
`tier` assignment outside this early-return guard.

## Acceptance gates

- C0 and TES packs byte-identical to frozen baseline.
- No semantic-complete regression in v2.1 or held-out-v3.
- Semantic assertion coverage not lower.
- Macro precision not lower.
- Mean tokens <=1.10x.
- Zero integrity/budget/surface errors and zero protected mutation.
- Stop on any primary regression; do not tune after held-out-v3.

Upper bound: two assertions and one complete case (`H3R03`). Not additive with
other arms.

## Sequence

Child implements; parent reviews, tests, builds, and qualifies frozen v2.1
first, then held-out-v3 only if v2.1 passes. No commit or merge.
