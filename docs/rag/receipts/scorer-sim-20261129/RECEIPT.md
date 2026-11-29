# Scorer simulation — verdict NOT_SCORING (R = 0.05)

Prereg `60ed3644…` (thresholds frozen before any model ran). Data: 240 cases, **92 200 candidates**, label = fragment
overlaps a gold span (**1 023 positives, 1,11 %**). Same writer and span counter as the fate trace, so the numbers are
comparable to 161 / 226.

| ordering | full spans | R = (spans − 161) / 65 |
|---|---|---|
| rank order (reference) | **161** | 0 |
| gold oracle (upper bound) | **226** | 1.0 |
| logistic regression, **case split** | 161,0 (folds 161/160/161/162/161) | **0.000** |
| logistic regression, **file split** | 43,6 (folds 25/55/42/55/41) | **−1,806** |
| gradient boosting, **case split** | 164,4 (folds 163/162/165/170/162) | **0,052** |

Verdict per the frozen band: **R < 0.25 ⇒ NOT_SCORING**.

## What the numbers say

1. **Logistic regression reproduces rank order exactly.** The 13 features are dominated by the fused rank; once rank is
   in the model, nothing else adds ordering information.
2. **Gradient boosting finds +3,4 spans (R = 0,052)** — three orders of magnitude below the 65-span headroom, and the
   same magnitude as the non-learned consensus prior (E21: +1 span on the engine, +2 in simulation).
3. **The file split collapses (43,6 vs 161).** With the same file not allowed on both sides, the model is far worse than
   the plain rank order. So even the +3,4 spans of the case split are **file memorisation**, not a transferable signal:
   the features encode which files tend to hold gold, and that does not generalise to unseen files.

## Known limitation, stated before it is used as an excuse

The simulated writer delivers raw candidate ranges (no coverage expansion or clipping), so its absolute level is
**161 spans against the engine's 240** — it under-credits by ~33 %. Only deltas are interpreted. A scorer that helps
inside this harness could in principle help more inside the real writer, but the **file-split collapse** is not a
writer artefact: it is an ordering problem that would appear in the engine as well.

## Consequence

Per the prereg's `< 0.25` branch: the bottleneck is **not** "we have the features but use them badly". It is either
the writer/budget, or the benchmark/assertion metric. That branch hands the next decision to **P5** (answer-level),
because every number this session optimises an assertion proxy and we now have evidence that the obvious feature
families cannot improve ordering.

Cheap follow-up that is still worth one run before P5: re-measure the **gold-oracle** ordering through the *real*
writer (not the simulation) — if the engine's oracle pack also lands near its 908-hit ceiling, the writer is fine and
P5 is the only remaining question; if it lands far below, the writer is the bottleneck and the simulation's 33 %
under-credit was the warning sign.

## Errata (2026-11-30) — the file-split collapse was the harness

The claim above that "the file split collapses to 43,6 ⇒ the +3,4 spans are file memorisation" is **withdrawn**.
Controls on the same stitching path: rank order gives **131,4** through the old path and **161** through the fixed
one, so the old comparison was instrument error. With per-case score normalisation, gradient boosting holds
**175 spans (R 0,215)** and logistic 163 (R 0,031) under a file-grouped split, and the same numbers under
leave-one-corpus-out. See `HARNESS-FIX.md`.

The verdict `NOT_SCORING` stands (0,215 < 0,35), but the reason changes: the cheap feature set reaches about one
fifth of the ordering headroom and **does** transfer across files; it is below the bar, not absent.
