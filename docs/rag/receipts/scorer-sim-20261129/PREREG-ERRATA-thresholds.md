# Scorer-sim prereg errata — thresholds tightened **after** the result (post hoc)

Owner asked for a stricter bar: 0.50 → **0.70**, and the "one more iteration" band replaced with **0.35–0.70**.
Recorded here rather than silently rewritten, because threshold changes after seeing a result are normally inadmissible.
This one only **tightens**, so it cannot turn today's negative into a win; it constrains *future* attempts.

## Bands now in force

| R | verdict | what follows |
|---|---|---|
| **≥ 0.70** (≥ 206,5 spans) | `SCORING_IS_THE_LEVER` | build the in-engine scorer, then E22 gates |
| **0.35 – 0.70** (184 – 206) | `SIGNAL_BUT_BLOCKED` | one iteration: feature ablation + **real writer** re-measurement |
| **< 0.35** (< 184) | `NOT_SCORING` | bottleneck is writer or metric → P5 |

## Effect on the measured result

None. The measured values were `R = 0,000` (logistic, case split), `R = 0,052` (GBM, case split) and `R = −1,806`
(file split). Every one of them is below 0.06, so the verdict is `NOT_SCORING` under the old and the new bands alike.
The tightening matters only in that a future model must now reach **+45 spans** (206,5 of 226) rather than +33 to be
called the lever.

## Guard added with the tighter bar

Because 0.70 is aggressive, a model that lands in 0.35–0.70 is **not** discarded on `R` alone: the iteration must also
report **precision@40** (share of the 40 delivered items that carry gold, baseline: 337 / 9 756 = 3,45 % in the engine
pack) and the same **file-grouped split**. If the file split still collapses, the band resolves to `NOT_SCORING`
regardless of `R` — that is the rule the 164,4-vs-43,6 result earned.
