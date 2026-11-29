# E21 prereg errata — amendment **before** any arm result was seen

Written 2026-11-29 after the owner rejected the "ceiling ≈ 15 spans" framing and required three offline checks.
The accounting of the earlier prereg (`9f258dfc…`) is superseded; its treatment and thresholds are kept except
where stated. No arm result had been read when this was written (the d50 arm was still running).

## 1. Superseded claim: the +59 / +79 / 138 flat

The prereg justified E21 with "oracle d50 829 vs d200 908 vs real 770". The fate analysis at both depths shows
that split is not a clean pool/selection decomposition, so **it is withdrawn** and replaced by the numbers below.
Closure thresholds are unchanged and were fixed before any ceiling was loosened: `net(T19) ≥ +5`, `loss(221) ≤ 3`,
`total ≥ 0`, `full-span ≥ 171` at depth 50, and `L2 ≥ 124` mandatory if positive.

## 2. What "reachable by ordering" actually is

Per-span transition, d50 → d200 (301 spans, same cases):

| d50 \ d200 | full | in-ceiling | outside-slice | no-window |
|---|---|---|---|---|
| full (240) | **240** | 0 | 0 | 0 |
| in-ceiling (16) | 6 | 9 | 1 | 0 |
| outside-slice (18) | 2 | 0 | 16 | 0 |
| no-window (27) | 11 | 0 | **11** | 5 |

Nothing that was delivered becomes lost when depth grows, and depth turns 11 absent windows into present-but-
outside-the-slice ones. So "depth changes the shape of the loss" is true, but the pool effect is real (+19 fully
covered spans) and the slice effect is the new bottleneck.

Missed spans that are **in the pool but not delivered**: 34 at depth 50 (16 in-ceiling + 18 outside-slice),
37 at depth 200. The owner is right that `outside-slice` is orderable — the rank of the last admitted item decides
what enters the prefix, so budget and order are one question, not two.

## 3. Displacement-aware ceiling (the number the prereg was missing)

Same writer as the engine (skip when the item does not fit, 24 576 B / 64 items), applied to the real candidate
lists, with two orderings: true rank order, and **gold-bearing candidates first** (then the rest unchanged). Zero
extra budget, zero extra depth, same candidates.

| depth | rank order | gold-oracle order | delta | cases gaining |
|---|---|---|---|---|
| 50 | 161 full spans | **226** | **+65** | 53 × +1, 6 × +2 |
| 200 | 155 | **253** | **+98** | 72 × +1, 13 × +2 |

**No case loses a span**: the items displaced by moving gold-bearing candidates up are non-gold, so displacement
is free in this simulation. This is the real ordering headroom, and it is far larger than 15 spans. Caveat, stated
plainly: the simulation delivers raw candidate ranges (no coverage expansion or clipping), so its absolute level
(161/155) sits below the engine's real 240 — only the delta is being used.

⇒ The ceiling of E21 is **not** 15 spans. What is small is **the share of that ceiling that a route-consensus
signal can reach**: simulated with the same writer, consensus ordering gains **+2 spans at depth 50** (5 cases up,
2 down) and **+5 at depth 200** (4 cases up, 0 down) — i.e. **3–5 % of the ordering headroom**.

**Prediction, recorded before the arm returns:** the d50 arm will be `INERT`-to-marginal on spans, and the arm
closes only if it reproduces that.

## 4. Mechanism gate replaced

The prereg gate "pack gold density ≥ 1.3×" is withdrawn as the primary mechanism check; density can rise while the
delivered spans do not. Replaced by, in this order:

1. **Gold-span retention**: the number of gold spans fully covered must not fall (per-case losses must be 0 unless
   compensated).
2. **Position of the gold window in the final delivered order**: for each span, the delivered-position index of the
   item that covers it, before vs after (median and count moved earlier). This is the mechanism the rule actually
   claims to change.
3. Gold-bearing item share in the pack — reported, but no longer gating.

## 5. Depth decision

`d50` stays the registered primary arm because it is already running and it isolates the mechanism at the depth the
product uses. `d200` is run **only if** the d50 arm moves the two mechanism measures above; the simulation says
its gain is 2.5× larger (+5 vs +2 spans), but depth carries the L2 risk that E12 exposed, so it may not be promoted
on d50 evidence alone.
