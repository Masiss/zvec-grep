# Fate trace — what actually happens to the gold-bearing window at depth 50

240 frozen cases, 301 gold spans, depth-50 stage dumps whose written packs are **byte-identical to
`profile-baseline-20261129/arm-fragment`** (240/240 `pack_sha_match`), 0 errors. Classification uses only the
candidate list with ranks (`context_group_items`), the selected list with ranks and reasons, and the pack.
The fate of a span is decided by the **union of delivered byte ranges on its path**, after merging intervals.

## Fate table (spans, gold bytes, cases with any loss)

| fate | spans | gold B | lost B | cases |
|---|---|---|---|---|
| `delivered-full` | 240 | 164 552 | 0 | — |
| `no-window` (no candidate overlapping the span at depth 50) | **24** | 12 435 | **12 435** | 24 |
| `outside-slice` (candidate exists, fused rank beyond the delivered ceiling) | **12** | 11 847 | **11 847** | 11 |
| `delivered-partial` (a delivered range on the path, but not covering the span) | 23 | 20 097 | 2 373 | 22 |
| `refused-in-ceiling` (candidate inside the ceiling, not delivered) | **2** | 3 736 | 3 736 | 2 |

Total gold bytes lost: **30 391 B** across 61 spans.

## What dominates

1. **Acquisition, not choice.** 24 spans (12.4 KB, 41 % of the loss) have **no candidate at all** at depth 50, and
   another 12 (11.8 KB, 39 %) have a candidate whose rank sits **beyond the delivered ceiling**. Together that is
   **80 % of the lost bytes** and it cannot be fixed by re-ordering what the selector sees.
2. **Choice inside the ceiling is small.** Only **2 spans / 3.7 KB** are candidates that were ranked inside the
   ceiling and not delivered, and `delivered-partial` costs 2.4 KB. So "window choice" is ~20 % of the loss by
   bytes — far less than the class counts suggested, because those counted *cases* where the gold **file** was
   delivered, not cases where the gold **window** was available and refused.
3. The 33 rank-≤64 cases are mostly `delivered-partial` and `outside-slice`, not refusals: the pack is a
   contiguous rank prefix (ceiling median 40), so a window at rank ≤ 64 is either inside the prefix and delivered
   with a clipped/expanded range, or its rank is beyond the prefix because the prefix ends earlier.

## Oracle decomposition (same cases, same scorer, 0 integrity errors)

| pack | hits | what it measures |
|---|---|---|
| real arm at depth 50 | **770** | today |
| **oracle-d50**: gold-bearing candidates **from the depth-50 pool**, rank order | **829** | reachable by *knowing which candidates matter* (+59) |
| oracle depth-200 (`ORACLE.md` O2) | **908** | + knowing the pool must be deeper (+79) |
| gold spans only | 926 | absolute ceiling (one benchmark defect keeps it from 927) |

So the 138-hit gap splits as **+59 selection/precision** and **+79 acquisition**. Neither is a re-ordering
problem: the first needs a relevance signal that ranks gold-bearing fragments above the rest (six attempts
failed), the second needs a deeper pool (E12: +30 exposed, **L2 124 → 124, non-transferable**).

## Method notes

- `delivered-full` uses merged delivered intervals; without merging, 5 spans were miscounted (coverage
  double-counted) — the numbers above are post-merge.
- The oracle packs contain only gold-bearing candidates (typically 2 items, ~1.9 KB), which is why they score so
  high: they spend the whole budget on relevant material.
- Not computed: the same fate table at depth 200 (would show how much of the +79 is slice vs pool).

## Addendum — the same fate table at depth 200 (240 cases, 301 spans)

| fate | depth 50 | depth 200 |
|---|---|---|
| `delivered-full` | 240 spans | **259 spans** |
| `no-window` | **27 spans / 13 218 B** | **5 / 3 366 B** |
| `outside-slice` | 18 / 12 239 B | **28 / 17 055 B** |
| `in-ceiling` (candidate inside the ceiling, not delivered) | 16 / 4 934 B | 9 / 1 185 B |

So the +79 hits the depth-200 oracle adds are **not purely pool**: deepening removes 22 `no-window` spans but
**creates 10 more `outside-slice` spans**, because the delivered prefix stays at ~64 items while the candidate pool
quadruples. Net gain is 19 fully covered spans. In other words depth **moves** the loss from "the window does not
exist" to "the window exists but the slice cannot hold it", and the slice is bounded by the 24 KiB / 64-item
budget, which no arm in this session has been able to spend better (E10, E11, E14, E17, E19 all negative).

`in-ceiling` misses fall 16 → 9 with depth, i.e. the residue that a *selection* rule could reach is small at both
depths — consistent with E21 targeting ~15 spans at depth 50, not 138 hits.
