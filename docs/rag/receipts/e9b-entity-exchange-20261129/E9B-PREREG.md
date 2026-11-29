# E9b — exchange inside an entity, not across the pack (PREREG, frozen before code)

Frozen 2026-11-29 by the parent session, before implementing the flag. sha256 recorded with the receipt.

## What changed since the handoff wrote §3c

The handoff framed E9b as "eviction by evidence density, measured per byte, over the 125 refused
gold-bearing pieces". E10 then tested the *cross-file* version of that movement at constant bytes and lost
**31 % of hits** (770 → 528, 75 cases down; receipt `e10-per-file-cap-20261129/RECEIPT.md`). E11 tested
byte-neutral replacement **inside one entity** and moved nothing (net(T19) 0, 84 swaps, 93.5 % of eligible
swaps refused by its own no-growth guard; receipt `e11-entity-alloc-20261129/RECEIPT.md`).

So the untested cell is narrow: **inside one selected entity, trade several signal-free windows for one
statement-bearing window, byte-non-increasing.** That is what this arm is; it is not the cross-file
eviction E10 already falsified.

## Question

Inside an already-selected entity, do the windows that carry no declaration and sit outside the head
quarter ever occupy slots that a single declaration-bearing window of the same entity, paid for by two of
them, would do better?

## Change under test

`ZVEC_RAG_ENTITY_EXCHANGE=1` (default **off**, strict boolean). Same seam as E11 v3 (after selectors and
overlays, before the single request-budget choke point, rendered-items surface only).

1. Group delivered items by `(relative_path, entity_id)`; frame = the entity's own source span (`item.range`,
   BOM-shifted as the selector does).
2. Density of a window as frozen for E11: `2` = intersects the entity's first non-blank line, `1` = starts
   inside the first quarter of the span, else `0`.
3. **Out-pair**: an entity's two lowest-density delivered members (density 0 preferred; ties: highest rank).
   If the entity has fewer than two such members, it is skipped (no partial trade).
4. **In-window**: the entity's densest *not-yet-delivered* pool candidate with `density == 2`, ties: lowest
   rank. Skipped if the entity already delivers a `density == 2` window.
5. **Exchange** iff `len(in) <= len(out1) + len(out2)`; the two members are replaced by the one window in
   the earlier of the two slots, and the later slot is removed. Item count drops by exactly one per
   exchange; delivered bytes **never grow**; total delivered bytes stay under 24,576 B / 64 items.
6. At most **2 exchanges per request**, applied to the entities with the earliest member rank.
7. Not in this arm: cross-file movement (E10), per-file caps, body coalescing (E7), any ranker or objective
   function, any recall-depth change, any change to `rank_fragments`.

## Arms

- `off`: no flag. `on`: `ZVEC_RAG_ENTITY_EXCHANGE=1`. One binary, `sha256` recorded with the receipt.
- Env otherwise identical: frozen `PREFLIGHT-v3.1` base + TES + answerability + `DIRECT_FILE_HEADERS=1`,
  `--limit 50 --mode direct --refresh off`, 24,576 B / 64 items.

## Instrumentation (mandatory)

Per case: entities considered, entities skipped for lacking a two-window out-pair, entities already
delivering a density-2 window, in-window found, exchanges accepted, refused by size, bytes before/after,
items before/after. Aggregate over 240 cases and report the distribution, not just the total: a rule that
fires twice in 240 requests cannot be tested.

## Frozen gates

1. **POSITIVE** only if `net(19) >= +5` **and** `loss(other 221) <= 3` **and** `gains >= losses` (case count)
   **and** `total hits >= 0` — ledger rule 5, added after E10.
2. Then `NODRIFT_OK` on the exact binary `sha256`; then L2 gate `>= 124`; **reserve stays closed**.
3. **INERT** if packs are byte-identical (defect).
4. **DOSE_NULL** if the rule fires in `< 25 %` of the 240 cases (fewer than 60 requests with ≥1 accepted
   exchange): report the counts, no verdict on the hypothesis.
5. Otherwise **NEGATIVE** if `net(19) <= 0` or `gains < losses` or `total < 0`; **INCONCLUSIVE** only if
   `net(19) ∈ +1..+4` **and** loss `<= 3` **and** total `>= 0`.

## Limits

Exposed cohorts; one run per arm; assertions proxy answerability; no default change; nothing pushed; E11
and E10 are closed and must not be folded in; budget stays 24 KiB (ADR 0001).
