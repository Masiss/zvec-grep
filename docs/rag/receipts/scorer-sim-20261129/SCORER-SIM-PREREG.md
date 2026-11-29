# Scorer simulation — prereg with thresholds (frozen before any model result)

Purpose: decide, **without touching Rust**, whether the +65-span ordering headroom at depth 50 can be reached by a
**learned** score over features that already exist in the dumps — the question the seven failed prior-style arms
(E11, E9b, E9c, E14, E17, E19, E21) leave open.

## Fixed reference points (measured before this prereg)

| quantity | value | source |
|---|---|---|
| simulated writer, rank order, depth 50 | **161** full spans | `fate-trace-20261129` (candidate ranges, skip-not-fit, 24 576 B / 64 items) |
| same, **gold-oracle** order | **226** | same |
| headroom | **+65** | same |
| depth 200 pair | 155 → **253** (+98) | same |
| consensus ordering (non-learned) | +2 (d50), +5 (d200) | same |
| engine E21 (consensus, real packs) | full-span 171 → 172 | `receipts/e21-route-consensus-20261129` |

**Recovery** `R = (spans − 161) / 65` at depth 50. Everything below is stated in `R`.

## Thresholds (this is the decision instrument)

| R | verdict | what follows |
|---|---|---|
| **≥ 0.50** (≥ 194 spans) | **SCORING_IS_THE_LEVER** | build the in-engine scorer, then the E22 gate (`net(T19) ≥ +5`, `losses ≤ 3`, `full-span ≥ 171`, `L2 ≥ 124`) |
| **0.25 – 0.50** (177–193) | **SIGNAL_BUT_BLOCKED** | one iteration: feature ablation + re-measure with the **real** writer (expansion/clipping), because the simulated writer is the prime suspect |
| **< 0.25** (< 177) | **NOT_SCORING** | bottleneck is the writer/budget or the benchmark; go to P5 before touching selection again |

Why 0.50: no prior-style arm exceeded **0.05** (E21 = +1 span on the engine, +2 simulated). Half the oracle headroom is
the smallest effect that can still be expected to clear the pre-existing acceptance gate (+5 net T19 ≈ 11 % of the
25 exposed T19 cases) while remaining far above every heuristic tried. 0.25 is the point where the remaining gap is
more plausibly writer-induced than signal-induced.

## Stability requirements (prevent a lucky fold)

- 5-fold cross-validation **split by case** (a case's candidates never appear in both train and test).
- Report `R` per fold; **require ≥ 4 of 5 folds within ±0.10 of the mean**. Otherwise the verdict is `UNSTABLE` and no
  threshold applies.
- Report a second split **by file across the whole run** (group split): if `R` collapses when the same file cannot
  appear on both sides, the result was file memorisation, not scoring.

## Features allowed (only what production has at query time)

Route membership and per-route ranks (`raw`/`fragment_fused`), fused rank, rank within file, candidate count per
file/entity, fragment size, byte position in file, file extension/language, query-term overlap with the fragment
text, number of distinct queries that recalled it. **No gold information**, no benchmark identity, no case id.

## Models

1. **Logistic regression** (standardised features) — the interpretable floor.
2. **Gradient boosting** — the ceiling we can reasonably reach.

Both scored with the same writer and the same span counter as the reference points. Absolute numbers are comparable
to 161/226 because the harness is identical; only the ordering changes.

## What this does NOT decide

Answer-level quality (P5 is not built), L2 transfer (needs the engine), and clip/expansion behaviour (the simulated
writer ignores it — that is exactly what the 0.25–0.50 band exists for).
