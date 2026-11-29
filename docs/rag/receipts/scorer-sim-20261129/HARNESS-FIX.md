# File-split harness fix — the −1,806 was the harness, not the scorer

Child run timed out before writing this file; the numbers below are taken from its own log `sim_fixed.log` (the run
completed and printed every metric). Harness changed only in `sim_fixed.py`/`final_metrics.py`; features, labels,
writer emulation and span counter are unchanged and were verified identical to `feats.npz`
(`identity vs feats.npz: X True, y True, path True, rank True, case True`).

## The defect

A file-grouped split assigns whole files to folds, so inside a single case the candidates' predicted scores come from
**different models**. Comparing those scores is meaningless, and the resulting ordering scrambles the pack.

## Controls (run before any model number)

| control | full spans | meaning |
|---|---|---|
| plain rank order | **161** | reference |
| rank order through the **old** stitching path | **131,4** (folds 148/117/134/124/134, R −0,455) | the old harness corrupts even an ordering that needs no model |
| rank order through the **fixed** path (per-case normalisation) | **161** | harness valid |

So the previous `R = −1,806` was **instrument error**. It is retracted.

## Corrected results (R = (spans − 161) / 65)

| model | split | full spans | R |
|---|---|---|---|
| logistic | file-grouped, normalised | 163 | **+0,031** |
| logistic | leave-one-corpus-out | 163 | +0,031 |
| gradient boosting | file-grouped, normalised | **175** | **+0,215** |
| gradient boosting | file-grouped, raw scores | 174 | +0,200 |
| gradient boosting | leave-one-corpus-out | 174 | +0,200 |

## What this changes

1. **"The gain is file memorisation" is withdrawn.** With whole files held out, GBM keeps **174–175 spans**, i.e.
   **+13…+14 spans of transferable signal**. Small, but real, and it survives the strictest split we can build.
2. **The verdict does not change.** `R = 0,215` is below the tightened 0.35 bar (and below the earlier 0.25 bar).
   `NOT_SCORING` stands — but for the right reason: the cheap feature set reaches about **one fifth** of the headroom,
   not zero.
3. **Direction for the next attempt**: to pass 0.35 the model needs information the 13 features do not carry —
   content features or a dedicated embedding — which is a stronger argument for the embedding work than the earlier
   (wrong) "no signal at all" reading.
