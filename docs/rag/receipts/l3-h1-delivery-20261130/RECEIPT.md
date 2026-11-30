# L3/h1 — where the 20,5 KB of gold that selection covered but the pack does not actually goes

2026-11-30. Offline, byte-exact (`clip4.py`, byte sets, no interval arithmetic). Prereg question: for the gold bytes that
`context_selected` covers but the pack does not deliver, **which delivered item removed them, and is that item
gold-bearing?** The prereg's falsifier was "≥80 % clipped against gold-bearing items ⇒ clipping is redundancy removal,
close the channel".

## Control

| measure | value |
|---|---|
| `\|gold ∩ pre-covered − post-delivered\|` at depth 50 | **20 545 B** |
| cross-check from the span-level tables (v3 50 916 − v2 30 391) | 20 525 B (**Δ 20 B**, counting-method difference) |

The control holds, so the byte-level attribution is meaningful.

## Result: it is **not** overlap clipping

| split of the 20 545 B | bytes |
|---|---|
| bytes covered by **some delivered item on the same path** (true overlap clip) | **0** |
| bytes covered by **no delivered item** | **20 545 (100 %)** |

So **no delivered item removes these bytes**: they are simply never delivered. The channel is not "item A clipped item
B"; it is **the delivered window being narrower than the selected range**.

## The mechanism, measured

For every one of the 9 756 delivered items, is it contained in a selected range on the same path?

| relation | items |
|---|---|
| contained in a selected range | **8 086** (82,9 %) |
| partially overlapping a selected range | 1 665 |
| no overlap at all | 5 |

Of the contained ones, **3 708 are narrowed**: delivered size ÷ selected size has **median 0,08** and **p10 0,005**. The
writer shrinks selected windows to a fraction of their range to fit the 24 KiB budget.

## Verdict

**L3/h1 POSITIVE for a different mechanism than preregistered**: the loss is **budget-driven narrowing of delivered
windows**, not overlap clipping against other items. The prereg's falsifier (clipping against gold-bearing items) does not
apply because there is no such clipping.

Correction to the plan: Revision 4's label "overlap clipping — 20 525 B" must read **"delivery narrowing — 20 545 B"**.

## What follows (L3/h2, prereg needed)

If windows are narrowed to a median of 8 % of their selected range, then the budget is being spent on **many truncated
windows** rather than on **fewer complete ones**. Testable without changing the budget: prefer dropping an item over
truncating it (deliver fewer, larger windows) and measure gold bytes, P5 answer-level, and L2. Controls: flag off must
reproduce 770 hits / 229 full spans / P5 188; falsifier: gold bytes improve but P5 does not ⇒ the answer-level ceiling is
not coverage.
