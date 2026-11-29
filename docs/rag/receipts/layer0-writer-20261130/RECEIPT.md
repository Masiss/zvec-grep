# Layer 0 — writer/ordering investigation: the "+65 span headroom" is retracted

2026-11-30. Analysis over the depth-50 dumps (`fate-trace-20261129/compact`, packs byte-identical to
`profile-baseline-20261129/arm-fragment`, 240/240). No engine run, no code change. Scratch and dumps in
`<repo>/.tmp/` per the new rule.

## What the engine actually does with the delivered ranges

Matching every delivered item (`sel`, 9 756 rows) to the best-overlapping candidate (`gci`) on the same path:

| relation | rows | share |
|---|---|---|
| delivered range **equals the candidate range** | 9 009 | **92,3 %** |
| delivered range is inside the candidate's **entity** range | 520 | 5,3 % |
| no candidate on that path | 107 | 1,1 % |
| partial overlap | 99 | 1,0 % |
| delivered superset of the entity | 21 | 0,2 % |

So the writer does **not** expand to the entity as a rule; it delivers the candidate fragment range. The earlier
modelling gap was therefore **not** a range-geometry problem.

## What it does with the order

Counting fully covered gold spans on the same 240 cases:

| pack | full spans |
|---|---|
| **engine, real pack (`sel`)** | **240** |
| walk in **candidate rank order**, delivered = candidate range, same 24 576 B / 64-item caps | **161** |
| walk in the engine's **own delivery order** | **193** |

And the decisive number: **only 6 of 240 cases deliver in candidate rank order.** The engine's admission order comes
from its own selection metric (`coverage` 229 rows, `global_fill` 9 527), not from the fused rank.

## Consequence — the retraction

The "+65 spans of ordering headroom at depth 50, +98 at depth 200" was produced by comparing a **rank-order strawman**
(161) with a **gold-oracle order** (226) inside an emulation whose writer under-credits the engine (193 vs 240 even
when given the engine's own order). Those two numbers are not comparable to the engine:

- the engine's real pack already covers **240** spans,
- the emulated gold oracle covers **226** — *less* than the engine, under the same emulation.

⇒ **There is no measured evidence of a 65-span ordering headroom. The claim is retracted.** What remains measurable is
the fate table itself: of 301 spans, **240 delivered**, `no-window` 27, `outside-slice` 18, `in-ceiling` **16**. So the
recoverable-by-ordering residue is **at most 16 spans in the ceiling plus part of the 18 outside it** — i.e. ≤ 34 spans
(≈ 11 %), not 65 (≈ 22 %).

This also re-prices every arm that was justified by the 65: the ceiling R = (spans − 161)/65 was computed against a
strawman baseline, so all "fractions of headroom" in the scorer simulation must be re-expressed against 240 (the engine)
or dropped.

## What this means for the loop

The instrument question changes shape: a faithful *offline* writer emulation is not required to answer the real
question. What is required is an **oracle that runs through the real engine writer**. That is a test-only ordering
override flag (`ZVEC_RAG_ORDER_OVERRIDE=gold`, default off), which makes the oracle's number directly comparable to
770 / 240 / 908 — the first oracle number in this session with no emulation in the path.

Proposed next hypothesis (L0/h3), with its own control: with the override off, the engine must reproduce **770 hits /
240 full spans**; with the override on (gold-bearing candidates first, rest unchanged), the difference is the true
ordering headroom, and it is measurable in **P5 answer-level** terms as well as spans.
