# E21 — route-consensus prior in admission: NEGATIVE (mechanism confirmed, magnitude negligible)

Prereg `9f258dfc…`, errata `a98d65f2…` (written before results: predicted `INERT`-marginal, simulated **+2** full
spans at depth 50). Binary `rust-target-recovered-20261105/release/zg`, sha recorded in each `RESULTS.json`.

## Arms (240 cases, depth 50, same binary)

| | hits | T19 | full-span | items median | gold-bearing items | gold bytes |
|---|---|---|---|---|---|---|
| `arm-off` | **770** | 9 | **171** | 40 | 337 / 9 756 (3,45 %) | 161 751 |
| `arm-on` (`ZVEC_RAG_ROUTE_CONSENSUS=1`) | **771** | 9 | **172** | 38 | 338 / 9 431 (3,58 %) | 163 022 |

- `net_t19` **0**, T19 gains 0 / losses 0; other-cohort gains **6**, losses **4**; `total_net` **+1**.
- Packs differ in **204 / 240 (85 %)** — the rule is **not inert**, it genuinely reorders the fill.
- Wall 1,518 s → 1,533 s median per case: no cost change worth reporting.

## Gates (from the prereg/errata, unchanged)

| gate | result |
|---|---|
| `net(T19) ≥ +5` | **0** → fail |
| `losses ≤ 3` | **4** (`H2/SR18` 4→0, `B64/rust26` 2→0, `B64/rust27` 1→0, `B64/rust3` 4→3) → fail |
| `gains ≥ losses` | 6 ≥ 4 → pass |
| `total ≥ 0` | +1 → pass |
| full-span ≥ 171 | **172** → pass (+1) |
| mechanism: gold-span retention | +1 net, but **3 cases lost full span, 4 gained** — mixed, not a clean improvement |
| L2 ≥ 124 | not run (gate 1 already failed; the prereg makes L2 conditional on POSITIVE) |

**Verdict: NEGATIVE.** The three failures are the two that decide (net T19 and loss count).

## The predicted failure mode happened exactly, and it is now documented

`SINGLE-ROUTE-LOSS.json` names the spans the rule pushed out, with their route sets and ranks:

| case | gold bytes lost | route set | rank |
|---|---|---|---|
| `H2/SR18` | 1 274 | fts only | 247 |
| `B64/rust27` | 771 | fts only | 118 |
| `B64/rust26` | 686 | fts only | 54 |

All three are **single-route FTS windows**: promoting agreed candidates demotes them past the byte budget. The
errata named this as the expected failure ("a single-route candidate that carries gold must still be reachable"),
and the unit-level guarantee held (the candidate was still admitted when budget remained) — the *pack-level* effect
is what hurts.

## What E21 settles

1. **The consensus signal is real but weak**: it changes 85 % of packs and moves **one** full span. The offline
   simulation said +2; the engine says +1. The signal is genuine, the magnitude is noise.
2. **The +65-span ordering headroom will not be reached by hand-built priors.** Six prior-style arms have now
   failed (E11 density, E9b 2:1 windows, E9c overlap utility, E14 overlap admission, E17 tail, E19 per-file cap),
   and E21 shows a prior with a *measured 5–18× enrichment* still lands at +1 span. The remaining lever is a
   **scored re-rank**, not another heuristic.
3. The mechanism metrics did their job: gold density barely moved (3,45 % → 3,58 %) while packs changed wholesale —
   a density-only gate would have looked like a small win, the span/position gate refused it.

## Disposition

- Patch kept at `e21-route-consensus.patch` (263 lines, `fragment_recovery.rs`); **code reverted**, flag not shipped.
- No default change, no push, no L2 run.
