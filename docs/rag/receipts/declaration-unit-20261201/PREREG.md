# Prereg — declaration-unit delivery (stage 3→4)

**2026-12-01. Written before any run.** Scope: does delivering the *enclosing declaration* of a
retrieved fragment recover the gold lost inside entities that were already loaded?

## Why this and not something else

Measured on the frozen Rev7 trace (`PIPELINE-LOSS-STATE.md`): **14 447 B (6,8 % of gold)** sit inside an
entity the engine already loaded, but outside the fragment slice it delivered. 70 % of that band is two
C# files. Packs are shredded rather than analysed: 240 packs hold 40,6 items on average, item median
**382 B**, p90 1 735 B, max **2 044 B**, and 63 % of items are under 512 B, while the entities holding
the lost gold are 1–7 KB declarations inside a 41 KB class. A method declaration of 6 809 B can never be
delivered whole at this granularity.

Rejected directions, with the evidence that rejects them:
- whole entity (10–29 KB / 41 KB) — E7 NEGATIVE under a 4 KiB cap;
- file-scoped FTS as a stage-1 fix — 1 503 of its 1 699 B `G_new` land in files the direct-file overlay
  already targets, so it deepens named files rather than reaching missed ones;
- larger byte budget — E8: 32 KiB −2 net, 48 KiB +9 net, assertions/MiB 133,7 → 100,0 → 67,6.

## Mechanism (gold-blind)

For every candidate fragment whose enclosing declaration entity is at most **8 192 B**, the item range
becomes the **declaration** range; otherwise the fragment slice is kept. Nothing else changes: fusion
order, the three selection passes, item budget 64, byte budget 24 576. The rule may read the query, the
loaded entity and its fragments — never the gold table, never the case id.

Gate: `ZVEC_RAG_DECLARATION_UNIT`, **default off**, presence-gated with an explicit truthy check so
`=0` means off.

## Arms

| arm | what it delivers |
|---|---|
| C | control: frozen binary, frozen packs (C0 parity required byte-for-byte) |
| D | declaration-unit, cap 8 192 B |
| P | placebo: same number of items and the same byte total as D, chosen by a deterministic seeded pick among declaration-sized ranges of the same file that the rule did **not** pick |

P exists to separate "the rule chose the right range" from "spending the same bytes on any range of the
same file is what helped".

## Gates (all must hold before a verdict)

1. C0 parity: 240/240 packs identical to the frozen baseline for arm C.
2. Provenance: `raw` rows and route hits unchanged by D/P (a delivery change must not alter recall).
3. Caps: every pack ≤ 24 576 B and ≤ 64 items, no gap, status OK, integrity 0.
4. Signal: `G_new ≥ 1 000 B` **and** `G_net > 0` on the evaluation stratum; `G_lost = 0`.
5. Placebo gap: D's `G_new` must exceed P's by at least the same 1 000 B, otherwise the effect is
   attributed to byte spend, not to the rule.
6. Firing rate and cost recorded separately from yield: how often the rule fires, how many bytes and
   items it adds per case.

## Data discipline

The 240 frozen cases are **exposed**; they can size and debug the mechanism but cannot confirm it, so any
run on them carries `EXPLORATORY`. Confirmation runs on a new three-way set: pilot (measure headroom and
firing rate, tune the cap), dev (close the rule, no further changes), test (one shot). Cases are selected
by **headroom** on pilot — gold inside a loaded entity but outside delivered slices — and results are
reported on both the headroom stratum and a random stratum, plus leave-one-file-out.

## Statistics

Per-case paired deltas, bootstrap 95 % CI, `σ_diff` with the implied MDE; a result below its own MDE is
"no detectable effect", never "negative". CI including 0 may not be cited in either direction.

## Not claimed

No transfer beyond the two corpora, no answer-quality (P5) claim, no product-default decision. A positive
result licenses a release candidate review, not a ship.
