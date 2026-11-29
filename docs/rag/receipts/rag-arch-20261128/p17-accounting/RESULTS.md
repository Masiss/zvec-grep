# P1-7 — displacement accounting: measured, both variants NEGATIVE

Baseline arm: E2 `runs-D` (773 assertions / 927), same env (TES + answerability + anchored files),
240 cases, 24,576 B / 64 items.

| Variant | Change | Hits | Gained | Lost | Net |
|---|---|---:|---:|---:|---:|
| A | `max` → **sum** over evicted A0 + partial-overlap credit + never evict an accepted reserve | 763 | 0 | 10 | **−10** |
| B | keep `max`, add partial-overlap credit + reserve protection | 771 | 0 | 2 | **−2** |

Losses (A): `B64-rust5` −2, `B64-rust9` −2, `B64-rust26` −2, `v31-H3R10` −4.
Losses (B): `B64-rust26` −2 only.

## Interpretation

The defect is real in accounting terms (a clipped A0 item is charged as a full loss, and reserves are
not protected against each other), but **fixing it makes the delivered evidence worse on every exposed
cohort**: the lenient `max` guard is what lets the reserve replace redundant head items, and charging
those items at full value removes evidence that was answering questions.

Partial-overlap credit barely moves the result (A → B recovers 8 of the 10 lost assertions), which means
most evictions are full evictions, not clips: the guard is not mis-costing clips, it is being *asked* to
admit reserves whose displacement is genuine but whose value proxy understates what they replace.

## Decision

Both variants reverted (`git checkout` on `answerability.rs`). The remaining defect needs a different
formulation — value the displaced evidence by what it actually asserted (or by delivered-pack utility),
not by the reserve's own `signal.value` proxy — and it cannot be validated on these cohorts without a
fresh holdout. Recorded as an open item rather than shipped.
