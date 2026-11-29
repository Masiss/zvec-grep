# LOSS-MAP — where the RAG answer evidence dies, per stage (240 frozen cases)

2026-11-29, read-only. Inputs: E13 stage dumps at `--limit 200` (240 JSONL), E13 `census.json`, packs at
depth 50 (`e10/arm-off`) and 200 (`e12/arm-on`), gold spans from the five benchmarks, corpus roots from
`PREFLIGHT-v3.1.json`, scorer `h3r10-index-fix-20261127/run_quality.py` (imported, not reimplemented).

**Classes (coverage-first, per gold file = the first stage that actually loses bytes):** `a1` gold file
absent from the depth-200 pool · `a3` no gold-overlapping window retrievable at `--limit 50` (per-route
raw rank > 50) · `b` pool has a gold window, gold file never delivered · `c0` file delivered, 0 gold
bytes covered · `c1` file delivered, span partly covered · `d` every gold byte covered.

**Validation before any loss claim** — rescoring the stored packs reproduces exactly: hits 770 (d50) → 800
(d200); T19 9/62 → 24/62; `items_cap_bound` 7/240 → 8/240; 0 integrity errors in 480 pack scorings, 0
non-empty `gaps`; precision 2.77 / 2.85 % (brief's 2.7 %); T19 gold-window fused rank median **449**,
range 38–1266 (brief's 449); census fragments/files 240/240; `dumps[context_selected]` == depth-200 pack
on 239/240 (H1/HC10 = the known rc −7 truncated dump).

## 1. Stage table (cases; bytes = gold bytes)

| stage | depth 50 | depth 200 |
|---|---|---|
| retrieval — no gold-overlapping candidate in pool | 47 cases (§) | 5: `B64/rust20` file absent; `H1/HR19`,`HR20`,`H2/SC23`,`SR20` file present, span in no window |
| …evidence actually lost after delivery | **9** (`a1` 1 + `a3` 8) | **1** (`a1`) |
| pack admission — gold file never delivered | 3 (`b`) | 10 (`b`) |
| window choice — file delivered, 0 % of span covered | 19 (`c0`) | 13 (`c0`) |
| window choice — file delivered, span partly covered | 38 (`c1`) | 33 (`c1`) |
| delivered & covering 100 % of merged span | 171 | 183 |
| assertion unhit despite full span coverage | 1 (`H3/TC13`) | 1 (`H3/TC13`) |

(§) 47 cases had no gold window in any top-50 route list, but only 8 lost evidence there: 10 still
delivered 100 % of the gold bytes because selection coalesces/expands windows (`H3R01` delivers 0–1024
while the nearest ranked window starts at 1044), and 29 lost the bytes later. Loss must be measured on
*delivered* ranges, never candidate ranges (cf. the E7/E9a mismatch, §5).

## 2. Class table

| class | d200 cases | share | unhit | d50 cases | share | unhit |
|---|---|---|---|---|---|---|
| a1 | 1 | 0.4 % | 1 | 1 | 0.4 % | 1 |
| a3 | — | — | — | 8 | 3.3 % | 8 |
| b | 10 | 4.2 % | 10 | 3 | 1.3 % | 3 |
| c0 | 13 | 5.4 % | 13 | 19 | 7.9 % | 19 |
| c1 | 33 | 13.8 % | 19 | 38 | 15.8 % | 22 |
| d | 183 | 76.3 % | 1 | 171 | 71.3 % | 1 |
| **losing** | **57** | 23.8 % | 44 | **69** | 28.8 % | 54 |

## 3. Size of the loss (gold bytes: in pool → delivered → uncovered)

| class | d200 cases | gold B | pool B | delivered B | uncovered B | median unc | d50 unc B |
|---|---|---|---|---|---|---|---|
| a1 | 1 | 467 | 0 | 0 | 467 | 467 | 467 |
| a3 | — | — | — | — | — | — | 3,812 |
| b | 10 | 5,706 | 5,706 | 262 | 5,444 | 487 | 1,819 |
| c0 | 13 | 8,894 | 5,995 | 744 | 8,150 | 563 | 10,597 |
| c1 | 33 | 62,696 | 62,396 | 30,787 | 31,909 | 369 | 34,221 |
| d | 183 | 134,904 | 134,893 | 134,904 | 0 | 0 | 0 |
| total | 240 | 212,667 | 209,001 | 166,697 (78.4 %) | 45,970 | — | 50,916 (76.1 %) |

**Decisive ratio:** in the losing cases **82 % of the missed gold bytes (64,097 of 77,763) were already in
the depth-200 pool**; only 31,793 were delivered. 33 of 57 losing cases had a gold window at fused rank
≤ 64, 35 at ≤ 100, 5 had none anywhere. Worst 5 by uncovered bytes (d200):

| case | missed | B | class | window rank (items on file) | hits |
|---|---|---|---|---|---|
| `B64/csharp15` | 2403–9934 | 7,531 | c1 | 39 (4) | 3/4 |
| `B64/csharp10` | 979–7788 | 6,809 | c1 | 108 (2) | 2/4 |
| `B64/rust10` | 1923–4578, 7849–8279 | 3,085 | c1 | 39 (3) | 2/4 |
| `v31/H3C11` | 2810–5006 | 2,196 | c1 | 41 (3) | 4/9 |
| `B64/rust2` | 3515–5285 | 1,770 | c1 | 28 (2) | 3/4 |

`c0` is sharper: `v31/H3R10` receives **12 items of the gold file and 0 gold bytes** (window at rank 26,
1/7 hits); `H3/TR24` 24 items, 0 gold bytes. Of the 13 c0 cases at d200, **4 had no gold-overlapping
window anywhere in the pool** (`HR19`, `HR20`, `SC23`, `SR20` — granularity, not choice; 4 of 19 at d50),
the other 9 chose wrong windows. `b` ranks: 38, 67, 104, 148, 180, 305, 433, 556, 630, 858 — file
admission is not always a ranking problem (`rust14` at 38).

## 4. Dominant loss, in cases (ranking)
d200 — of 44 cases losing ≥1 assertion: **c1 window choice 19 (43 %)**, c0 window choice 13 (30 %), b
file admission 10 (23 %), a1 retrieval 1, full-coverage-unhit 1. d50 — of 54: **c1 22 (41 %)**, c0 19
(35 %), a3 depth exhaustion 8 (15 %), b 3, a1 1, other 1. Ranked by cases losing gold *bytes* the order
is identical (c1 58 % / 55 % of losing cases; c0 23 % / 28 %). **Window choice inside an already-delivered
file is the dominant loss at both depths; file admission is third at depth 50, second at 200.** 14 of the
33 c1 cases at d200 still hit every assertion — partial coverage is not automatically a lost hit.

## 5. Agreement with prior measurements

- **Agrees exactly:** 770/800 hits and T19 9→24 (E12); `items_cap_bound` 7 and 8; 0 dedup/verify gaps;
  items/bytes medians 40/39 and ~24,500 B; T19 gold-rank median 449 (E6/E12). But 449 is **T19-only** —
  over all 240 the median gold-window fused rank is **2**, so "gold fragment rank 449" must not be read
  as a population statistic.
- **E12's +30 (T19 +15) is a window-choice recovery, not a retrieval one.** T19 movers: `HR07`,`HC20`,
  `TR17` c0→d (+12), `rust31` c1→d (+1), `rust23` a3→d (+2). All 14 movers: **7 c0→d (+28), 4 c1→d (+8),
  1 a3→d (+2), 2 c1→c1 (+3)**; the 4 losses (`rust9` c1→c0, `HC18` d→c1, `H3R10` c0→c0, `H3R13` d→c1) all
  keep the gold file in the pack. Depth 200 bought "the gold window was in the deeper list" and left c1
  essentially alone (38→33).
- **Partly disagrees:** E7/E9a count 65/240 cases with a gold-bearing *piece* refused at the byte cap
  (125 pieces, 120,214 B). I measure 69 cases with uncovered gold at depth 50 — similar magnitude, sets
  overlap in only **36**: 33 of my losing cases had **zero** gold-bearing refusals (the loss is which
  accepted window was chosen), and 29 of E7's cases still ended 100 % covered (gold also inside another
  accepted window). Different units — neither implies the other.
- **267 clips / 0 gold (E9a) is consistent:** clipping acts on pieces that reach the fitter; my dominant
  class never reaches the fitter with the gold window.

## 6. What these artifacts cannot measure
1. Whether a gold span was ever **fragmented** — pool absence means "not in any route's top-200" and
   conflates "never a fragment" with "ranked below 200" (affects the 5 no-window cases).
2. Whether an **assertion needs two files** — 3 cases have 2 gold files, but no per-assertion provenance.
3. The **depth-50 pool composition** — not dumped; `a3` is inferred from per-route rank > 50 (sound as a
   necessary condition), not from a depth-50 fused list. The fitter's **internal refusals** are likewise
   visible only via E7's skip instrumentation, not in the stage dumps.
4. **Overlay attribution** — TES / answerability / direct-file headers are baked in; `selection_reason`
   labels a row, not a counterfactual.
5. Whether delivering the gold window **would raise hits** — my "covering window rank" is a candidate, not
   a measured fix (no counterfactual arm).
6. Correctness beyond literal matching; `H3/TC13` is a **benchmark artifact** (its assertion runs 15 B past
   its own span end, 1184+64 > 1233: uncreditable even at 100 % coverage).

## 7. Artifacts
`classes.json` (per case: class at both depths, covered/uncovered bytes, hit vectors) + `worst.json`
(per-class ranked losses, remainder ranges); scripts scratch in `/tmp/lossmap/`.
