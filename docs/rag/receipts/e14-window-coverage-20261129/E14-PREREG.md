# E14 — overlap-aware admission inside a file (PREREG, frozen before code)

Frozen 2026-11-29, before implementing the flag. sha256 recorded with the receipt.

## What the loss map changed

`docs/rag/receipts/loss-analysis-20261129/LOSS-MAP.md` classifies every one of the 240 frozen cases by the
first stage that actually loses gold bytes:

| class | depth 50 | depth 200 |
|---|---|---|
| `c1` file delivered, span only partly covered | **38 cases (22 lose assertions)** | 33 (19) |
| `c0` file delivered, **0 %** of span covered | **19 (19)** | 13 (13) |
| `b` gold file never delivered | 3 | 10 |
| `a3` no gold-overlapping candidate in the top-50 route lists | 8 | — |
| `a1` gold file absent from the pool | 1 | 1 |
| `d` all gold bytes covered | 171 | 183 |

**Window choice inside an already-delivered file is 57 of the 69 losing cases at depth 50 and 46 of 57 at
depth 200.** The bytes are not missing: 82 % of the missed gold bytes (64,097 of 77,763 B) were already in
the depth-200 pool, and 33 of the 57 losing cases had a gold window at fused rank ≤ 64. E12's +30 was
mostly `c0→d` (28 hits) and `c1→d` (8), i.e. the same class reached by paying for a wider pool — and it did
not transfer to L2.

## Hypothesis

Inside one file the delivered windows **overlap each other** (adjacent fragments of the same entity share
bytes). When the byte budget runs out, the pack has spent it on overlapping copies of the same region
while a lower-ranked window of the same file covering a *different* region was skipped. Changing only
**which** windows of that file are admitted — prefer uncovered byte ranges, defer the redundant ones —
should raise span coverage without moving bytes between files.

This is not E10 (no per-file cap, no cross-file refill by rank), not E11 (no density swap, no fixed
1:1 pairing), not E9a (no clipping), and not a ranker: it uses only the byte ranges already on the item.

## Change under test

`ZVEC_RAG_WINDOW_COVERAGE=1` (default **off**, strict boolean), applied **inside the existing fit loop**
(`fragment_recovery`, where `accept_with_caps` decides), on the fragment flow only:

1. Maintain, per `relative_path`, the union of byte intervals already delivered.
2. A candidate whose `content_range` is **≥ 80 % covered** by that union is **deferred**, not dropped: it
   goes to the end of the walk instead of consuming budget at its rank position.
3. After the ranked walk finishes, if byte or item budget remains, deferred candidates are admitted in
   their original rank order until the budget is full.
4. Nothing else changes: no cap per file, no reordering of non-deferred items, no change to `ranking`, no
   change to recall depth, no clipping, no body coalescing.

## Arms (one binary, `sha256` recorded)

- `off`: no flag (the frozen 24 KiB baseline).
- `on`: `ZVEC_RAG_WINDOW_COVERAGE=1`.

Env otherwise frozen (`PREFLIGHT-v3.1` base + TES + answerability + `DIRECT_FILE_HEADERS=1`, `--limit 50
--mode direct --refresh off`, 24,576 B / 64 items).

## Metrics and mandatory instrumentation

Assertion hits (imported `run_quality.score`, never reimplemented), per-case `semantic_hit_vector`; plus
per request: **deferrals**, admitted-after-deferral, deferred-not-admitted, delivered bytes/items, distinct
files, span-coverage change for the delivered files, and `items_cap_bound`. Report the deferral
distribution — a rule that defers nothing is `DOSE_NULL`, not a negative.

## Frozen gates

1. **POSITIVE** only if `net(19) ≥ +5` **and** `loss(other 221) ≤ 3` **and** `gains ≥ losses` (cases)
   **and** `total ≥ 0` (ledger rules 5–6).
2. Then `NODRIFT_OK` on the **exact `sha256` of the binary the arms used** (flag off must reproduce the
   frozen 128 packs; flag on the 240).
3. Then the **L2 gate partition (40 cases) must be `>= 124`**. The **20-case reserve stays closed**.
4. **DOSE_NULL** if deferrals occur in `< 25 %` of cases (fewer than 60 requests): report the counts, no
   verdict on the hypothesis.
5. **ARM_INVALID** if median delivered bytes fall below 99 % of the off arm (the deferral rule must not
   shrink the pack; if it does, the backfill is broken).
6. **NEGATIVE** if `net(19) ≤ 0` or `gains < losses` or `total < 0`, with the CI and MDE reported.

## Expected result and falsifier

- Expected: the dose is real (38 `c1` + 19 `c0` cases at depth 50; the busiest file carries a median of 39
  candidate windows), and the mechanism targets exactly those. A plausible outcome is **+4…+12 on T19**
  with a handful of losses; anything inside the arm's own MDE must be reported as "no detectable effect".
- Falsifier of the hypothesis: `net(19) ≤ 0` **with a deferral rate above 25 %** — that means overlapping
  windows are not what the budget is being spent on, and window choice is not reachable by re-arranging
  admission inside the file.
- If it works on the exposed cohort but not on L2, it is non-transferable (rule 3) and is not promoted.

## Limits

Exposed cohorts; one run per arm; assertions proxy answerability (P5 does not exist); no default change;
nothing pushed; E7/E10/E11/E9b stay reverted; the item-cap/byte-cap policy question is Phase C and is not
folded in here.
