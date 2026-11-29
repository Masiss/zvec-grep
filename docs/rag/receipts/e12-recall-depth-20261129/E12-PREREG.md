# E12 — the list, not the packing: recall depth 50 → 200 at the same 24 KiB (PREREG)

Frozen 2026-11-29 by the parent session, before the arm is run. sha256 recorded with the receipt.

## Question

E11, E10 and E9b all re-allocated the same delivered set and all failed (0, −242, −12 hits; `net(19)` 0,
+4, 0). The remaining variable is **which candidates the choice is even offered**. Several opt-in layers
read the pool beyond the rank prefix — TES, the answerability reserve, facet recovery — and the fragment
layer builds windows from whatever the pool contains. Does widening the retrieval candidate list, with the
**delivered** budget unchanged at 24,576 B / 64 items, improve assertion hits?

## Change under test

**A request parameter, not code: `--limit 50 → 200` per query group.** No flag, no source change, no
reindex, no default change. Same binary for the comparison, and the 24 KiB / 64 item delivery contract to
the agent is untouched — this is the cheap direction of E8 (E8 bought +4/+6 T19 with 2× delivered tokens;
this buys nothing extra in tokens and pays in CPU instead).

Why it is not a no-op, measured before this prereg (18-case probe, same binary, same 24 KiB):
`--limit 200` changes **17/18** packs, bytes never exceed 24,576, item median 42 → 41, wall/case
**2.28 s → 4.15 s (+82 %)**. Prior diagnostic that motivates it: at the qualification depth only **7/19**
wrong-file cases have a gold-file fragment in the pool; at `--limit 200` it is **18/19**, gold at rank
38–1266 (median 449).

## Arms

- `off` = the frozen baseline, `--limit 50`: **already measured**, 770 hits / 927 assertions, per-case
  identical across the stored E10/E11/E9b off arms. Not re-run.
- `on` = `--limit 200`, everything else frozen: `PREFLIGHT-v3.1` base env + TES + answerability +
  `DIRECT_FILE_HEADERS=1`, `--limit 200 --mode direct --refresh off`, 24,576 B / 64 items.

## Instrumentation (mandatory)

Per case: delivered bytes, item count, `items_cap_bound` (items == 64 with bytes < 24,576 — the item cap
binding before the byte cap, observed at limit 50), distinct files, max windows in one file, wall time,
and whether the pack differs from the off pack (byte level). Aggregate: median/max bytes, count of packs
over any cap (must be 0), `items_cap_bound` count, file-count distribution, latency mean/median.

## Frozen gates

1. **POSITIVE** only if `net(19) >= +5` **and** `loss(other 221) <= 3` **and** `gains >= losses` (case
   count) **and** `total hits >= 0` (ledger rule 5).
2. Then the **L2 gate partition (40 cases) must be `>= 124`**; the **20-case reserve stays closed**.
3. **No-drift is checked differently for this arm**, because the arm *is* the request parameter: the
   off arm must be per-case identical to the frozen 770/927 baseline (that is the default-path check), and
   no source file may change. A NODRIFT run against packs produced at `--limit 50` is not applicable to
   the `on` arm by construction and must not be reported as a failure.
4. **INERT** if fewer than 5 % of packs differ from the off pack (implementation/harness defect).
5. **NEGATIVE** if `net(19) <= 0` or `gains < losses` or `total < 0`; **INCONCLUSIVE** only if
   `net(19) ∈ +1..+4` **and** loss `<= 3` **and** total `>= 0`.
6. Latency is **reported, not gated**: the product question is whether the recall-depth cost is acceptable,
   and that belongs with the owner, not in the pass/fail.

## Limits

Exposed cohorts only; one run per arm; assertions proxy answerability (P5 does not exist yet); no default
change; nothing pushed; the 24 KiB delivery contract is unchanged, so a positive here is "same tokens,
better evidence", which is the only cheap kind of win left at this budget.
