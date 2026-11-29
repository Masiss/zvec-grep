# E19 — cap the windows each file contributes, before selection (PREREG, frozen before code)

Frozen 2026-11-29. Owner approved trying it. This is candidate 2 of the pre-pool analysis
(`~/.cache/zvec-grep/prepool-sim-20261129/SIM.md`).

## What the simulation measured (240 cases, depth-200 dumps)

| question | answer |
|---|---|
| keep the best **k = 8** windows per file before selection: pool size | **−32.9 %** |
| gold spans still present | **270 / 301** |
| in-file rank of the best gold window | median **1**, p90 **7**, **91.2 % ≤ 8** |
| file gating top-N instead | N = 50 keeps 217/240 files but the pool is still 965 fragments ⇒ does not decouple depth from fragment count |
| adaptive trigger (gold-free) | no rule exists: best single rule fires TP 11 / FN 1 / **FP 134**; over a 3 024-rule grid the minimum FP at TP ≥ 10 is 118 against a budget of 22 |

Also corrected the same day: the "gold-fragment rank median 449" is **T19-only** (441 over 19 cases); over all 235
cases with gold in the pool the best gold-window rank is median **2**, p75 19, 80 % ≤ 40. So the pool is not
"full of useless windows" globally — the excess shows up as 39–137 candidates per busy file, and the tail is where
it matters.

## Hypothesis

The per-file window population is the thing that scales with recall depth (39 → 102 → 137 candidates on the
busiest file), and it is what makes depth expensive. Capping each file at its **k = 8** best windows, applied
**after ranking and before the fit walk**, keeps the gold window in 91 % of spans while cutting the candidate set
by a third — so depth can be raised without the fragment explosion E12 paid for.

## Change under test

`ZVEC_RAG_FILE_WINDOW_CAP` (integer, **unset = off**; `8` is the registered dose), applied in the fragment flow
**after** `rank_fragments` and **before** the fit walk:

1. Group the ranked candidates by `relative_path`, keep the first `k` of each, preserve the original order of the
   survivors.
2. **No score or order changes**: scores and relative order of surviving candidates must be identical to the
   uncapped run (assert in a unit test), so the delivered prefix can only change by items that were removed.
3. Nothing else: recall depth unchanged, no re-fill, no per-file byte share, no writer change, no ranker change.

## Arms (same binary; `sha256` + `git rev-parse HEAD` recorded per arm)

| arm | settings |
|---|---|
| `base50` | depth 50, no cap — **must reproduce 770 / 927, full-span 171** |
| `cap8@50` | depth 50 + `ZVEC_RAG_FILE_WINDOW_CAP=8` |
| `cap8@200` | depth 200 + `ZVEC_RAG_FILE_WINDOW_CAP=8` |

240 frozen cases, `--mode direct`, `--refresh off`.

## Metrics

Assertion hits, **scorer-free full-span coverage**, candidates (median), distinct files in the pack (median),
delivered bytes/items, wall, packs differing vs `base50`.

## Frozen decision rule

1. **`cap8@50`**: POSITIVE only if `hits ≥ 765` **and** `full-span ≥ 169`; **INERT** if its packs are byte-identical
   to `base50` in ≥ 95 % of cases (then the cap is not a delivery-time lever at depth 50 — report, do not spin);
   NEGATIVE otherwise.
2. **`cap8@200`**: POSITIVE only if `hits ≥ 785` **and** `full-span ≥ 165` **and** median candidates ≤ 70 % of
   depth-200's 1 468 **and** median wall ≤ 4.15 s (E12's measured depth-200 cost). This is the whole point: the
   same recall at a lower candidate count.
3. Any arm that raises hits **must** then pass **L2 ≥ 124** on the frozen gate partition (rule 3; E12 taught that
   a depth-driven gain can be non-transferable). Reserve stays closed.
4. **NEGATIVE** if `cap8@50` loses hits/full-span, or `cap8@200` fails any of its four conditions.
5. No default change, no push.

## Limits

One run per arm; cap `k = 8` is the preregistered dose (not tuned); exposed cohorts only except gate 3; CPU share
of embedding not measured.
