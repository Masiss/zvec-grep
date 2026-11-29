# E21 — route-consensus prior in admission (PREREG, frozen before code)

Frozen 2026-11-29. Owner approved this order (E21 before the flag ablation).

## The measurement it is built on

Every depth-50 candidate (92 200 rows, 240 cases) joined to route membership (`fragment_fused.recall`) and
labelled against gold spans:

| route set | candidates | share of pool | gold-bearing | **gold rate** |
|---|---|---|---|---|
| both legs | 23 972 | 26 % | **750** | **3.13 %** |
| vector only | 33 104 | 36 % | 212 | 0.64 % |
| fts only | 35 124 | 38 % | 61 | 0.17 % |

A both-leg candidate is **~5×** more likely to carry gold than a vector-only one and **~18×** more than an
FTS-only one; **73 %** of all gold-bearing candidates sit in the 26 % both-leg class. Meanwhile the pack spends
24 KiB on ~40 items, and the oracle decomposition (`receipts/fate-trace-20261129/FATE.md`) says **+59 hits** are
available at depth 50 *if* the selector knew which candidates matter, against **+79** that require a deeper pool
(oracle d50 829 vs oracle d200 908 vs real 770).

This is the first candidate signal in the session with a large measured enrichment; the six failed arms used
density, overlap, tail size and per-file caps, none of which carries evidence about *whether the fragment answers*.

## Hypothesis

Admitting candidates that **both routes agree on** before single-route candidates — inside the same byte and item
budget — raises the density of gold-bearing windows in the pack and therefore full-span coverage, without
touching recall, chunking, ranking scores, or the budget.

## Change under test

`ZVEC_RAG_ROUTE_CONSENSUS=1` (**default off**), in the fragment flow, **after** ranking and **before** the fit walk:

1. Partition the ranked candidate list into `agreed` (retrieved by ≥2 routes) and `single` (exactly one route),
   preserving the original rank order **inside each partition**.
2. Walk `agreed` first, then `single`, both through the existing admission path with unchanged byte/item budgets
   and unchanged clipping/dedup rules.
3. Nothing else changes: no score change, no recall change, no cap, no re-fill, no writer change.
4. A single-route candidate that carries gold must still be reachable in the second pass — the rule must never
   drop it while budget remains (unit test).

## Arms (same binary, `sha256` + HEAD recorded)

- `off`: frozen settings, depth 50 — must reproduce **770 / 927**, full-span **171**.
- `on`: `ZVEC_RAG_ROUTE_CONSENSUS=1`, depth 50.

## Metrics

Assertion hits; scorer-free full-span coverage; **gold-bearing item density in the pack** (gold bytes ÷ delivered
bytes, and gold-bearing items ÷ items) — the mechanism metric; per-case losses/gains; delivered bytes/items;
distinct files; wall.

## Frozen gates

1. **Mechanism must move**: pack gold density (either form) rises by **≥ 1.3×**; if it does not, the rule is
   `INERT` on the mechanism and the arm is `NEGATIVE` regardless of hits.
2. **POSITIVE** iff `net(T19) ≥ +5`, `loss(221) ≤ 3`, `gains ≥ losses`, `total ≥ 0`, **full-span ≥ 171**, and the
   mechanism gate above.
3. If POSITIVE: **L2 ≥ 124 is mandatory in the same run** (rule 3; E12 taught that depth-driven gains do not
   transfer, and this one is not depth-driven — that is exactly what L2 must confirm).
4. **NEGATIVE** if any of: `net(T19) ≤ 0`, `gains < losses`, `total < 0`, `full-span < 171`, or the mechanism does
   not move. Report the single-route gold lost (cases where a gold-bearing candidate was single-route and the
   pack no longer covers it) — that is the expected failure mode.
5. No default change, no push.

## Expected result and falsifier

Expected **+5…+20 T19** and full-span 171 → 180+ if enrichment translates into delivery; the plausible failure is
that the both-leg advantage is already exploited by the current rank order (fusion favours agreement), in which
case the partition changes little and the arm is `INERT` on packs.

Falsifier: density rises ≥1.3× but hits do not move ⇒ richer candidates do not make richer packs (the budget is
binding elsewhere), and the consensus prior is closed.

## Limits

One run per arm; depth 50 only; exposed cohorts plus the L2 gate; assertions proxy answerability (P5 not built).
