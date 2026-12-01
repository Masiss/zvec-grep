# Pilot log — declaration-unit (stage 3→4)

Running record of pilot batches. Numbers here are measured; the prereg's gates still apply.

## Batch 1 (easy) — SATURATED, cannot test the mechanism

Corpora: product C# (`product-corpus-20261201`, pilot split) and zed (`zed-corpus-20261201`, pilot split).
Questions were written per file naming a symbol, targeting the declaration that answers them.

| measurement | value |
|---|---|
| C# cases run, both arms | 60, 0 errors each (76 s / 152 s wall) |
| gold bytes in the case spans | 55 217 |
| delivered by control | **54 382 (98,5 %)** |
| cases with zero missed bytes | **59 / 60** |
| median target span | **755 B** |
| packs differing between arms | **60 / 60** (the gate fires) |
| items, control → declaration arm | 3 281 → 2 286 |
| gold bytes gained (`G_new`) | **0** |

Diagnosis: the engine slices a loaded entity into ~1,5–2 KB fragments, so a sub-kilobyte declaration is
already delivered whole; there is nothing for a declaration-sized delivery to recover. A run on this
batch would report "no effect" for a reason that has nothing to do with the mechanism.

Zed batch 1 reached 37 cases before being stopped for the same reason (its two arms were also run
against different case-file revisions, so its numbers are not used at all — a case file must be frozen
before the first arm runs).

## Lesson applied to batch 2

Target declarations of **4 000–8 192 B**, where one fragment slice cannot cover the span, and record a
predicted headroom per case (`span_bytes − 2048`) so predicted and measured can be compared. Freeze the
case file with a sha256 before running any arm, and run every arm against that same frozen file.

## Batch 2 (hard) — MEASURED (control vs declaration arm)

Frozen case files: `~/.cache/zvec-grep/pilot-frozen-20261201/` (product `8cb006f4…`, zed `b4b61dae…`).
Targets are the largest declaration per pilot file in the 4 000–8 192 B band. Arms: C (gate off), D
(declaration), same binary `zg-declaration-3way-aa51d7f8`, 0 errors in all four runs.

| corpus | cases | gold B | control | declaration | `G_new` | `G_lost` | cases changed |
|---|---:|---:|---:|---:|---:|---:|---:|
| product C# | 40 | 208 209 | 200 911 (96,5 %) | **207 260 (99,6 %)** | **6 349** | **0** | 10 / 40 |
| zed Rust | 20 | 114 105 | 107 818 (94,5 %) | **114 105 (100 %)** | **6 287** | **0** | 3 / 20 |

Caps held: max 59 items (declaration) vs 64 (control), max 24 576 B in every arm. Largest single gains:
`PH35` +1 286, `PH06` +1 216, `PH14` +1 079, `ZH09` +2 682, `ZH04` +2 501.

### Placebo arm (same binary `zg-declaration-3way-b5bd2655`, same frozen cases)

The placebo delivers a window of the **same length** taken from the **file**, outside the declaration,
so it spends the same budget on the wrong bytes. Control and declaration arms were re-run on the same
binary as the placebo before this table was read.

| corpus | control C | declaration D | placebo P | D − C | **D − P** |
|---|---:|---:|---:|---:|---:|
| product C# | 200 911 | 207 260 | 198 619 | +6 349 | **+8 641** |
| zed Rust | 107 818 | 114 105 | 94 379 | +6 287 | **+19 726** |

The placebo lands **below** control on both corpora (−2 292 and −13 439), which is what a wrong-range
arm spending the same bytes should do. So the gain is not "more budget spent"; the prereg's placebo
gate (`D − P ≥ 1 000 B`) passes on both corpora, and `G_lost` for the declaration arm stays 0.

**Two caveats that must not be dropped when this is quoted:**
1. Placebo is measured now, so the budget-versus-choice confound is closed. What is still open is the
   metric: see caveat 2.
2. The metric is unit-aligned: the gold span *is* the declaration the rule delivers, so D covers it
   almost by construction. A third batch (`cases-*-cross.json`) asks for answers that need 2–3
   declarations, with gold as the union of those spans, so the treatment cannot win by construction.
   Until that batch runs, this table sizes the mechanism, not the product.

## Loss structure on the pilot, all three arms

Same bands as `PIPELINE-LOSS-STATE.md`, recomputed on the pilot cases from their own traces
(`declaration-runner-20261201/pilot_loss.py`). This answers "does the bigger item unit steal budget
from somewhere else".

| corpus | arm | gold | written | selector cut | slice not retrieved | no entity |
|---|---|---:|---:|---:|---:|---:|
| product | C | 208 209 | 200 911 | 4 701 | 2 597 | 0 |
| product | **D** | 208 209 | **207 260** | **949** | **0** | 0 |
| product | P | 208 209 | 198 619 | 1 900 | 7 684 | 6 |
| zed | C | 114 105 | 107 818 | 6 287 | 0 | 0 |
| zed | **D** | 114 105 | **114 105** | **0** | 0 | 0 |
| zed | P | 114 105 | 94 379 | 5 151 | 14 575 | 0 |

On this pilot the declaration arm **reduces** the selector band (4 701 → 949 and 6 287 → 0) instead of
eating it, because one declaration-sized item covers what several fragments used to split, and because
the delivered unit coincides with the span being scored. That second reason is exactly why this table
cannot be extrapolated: with an answer that spans two declarations the same budget must cover both.
The cross-declaration batch tests that; until it runs, treat the selector improvement as **pilot-local**.

## Batch 3 (cross-declaration) — the unit-aligned gain does NOT survive

Frozen: `cases-product-cross.json` `ca006e24…` (13 cases, 26 spans), `cases-zed-cross.json`
`d4cfbf12…` (20 cases, 41 spans). Gold is the union of 2–3 declarations per case, so the delivered
unit no longer coincides with the scored span. Same binary `b5bd2655`, all three arms.

| corpus | cases | gold B | C | D | P | D − C | **D − P** |
|---|---:|---:|---:|---:|---:|---:|---:|
| product | 13 | 57 058 | 50 662 (88,8 %) | 52 110 (91,3 %) | 51 835 (90,8 %) | +1 448 | **+275** |
| zed | 20 | 99 744 | 96 852 (97,1 %) | 96 852 (97,1 %) | 71 541 (71,7 %) | **0** | +25 311 |

Reading:
- **Product:** the whole gain sits in one case (`PX10`, +1 448 B), and the placebo recovers 1 309 of it.
  D − P is 275 B, far below the prereg's 1 000 B floor.
- **Zed:** the gate fires in all 20 cases (packs differ) yet coverage is byte-identical to control —
  delivering the *enclosing* declaration cannot cover the *second* declaration the answer needs.
- The placebo is far worse on zed (71 541) only because wrong-range windows displace good bytes; that
  is a sanity check, not evidence for the rule.

**Conclusion.** The declaration unit solves a unit-aligned read (the answer lives in the declaration
that was retrieved): +6 349 / +6 287 B, placebo-separated, `G_lost = 0`. It does **not** solve answers
that need a second declaration, because those bytes are never retrieved in the first place — that is a
stage-1/3 acquisition problem (fetch the sibling declaration), not a delivery-size problem. The prereg
gate fails on this batch; the product claim is therefore **not** established.
