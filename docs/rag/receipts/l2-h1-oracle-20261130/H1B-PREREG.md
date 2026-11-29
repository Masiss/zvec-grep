# L2/h1b — oracle override, second run with the corrected instrument (PREREG, frozen before the run)

Written 2026-11-30 after h1's ARM_INVALID verdict and after the coordinate-system defect was found and fixed. Nothing
below is changed after seeing h1b's numbers; the h1 numbers are already known and are **not** used as a threshold.

## What changes relative to h1

1. **Denominator** is the window-based residue, not the entity-range one: material residue at depth 50 is
   **16 spans / 16 617 B** (`receipts/fate-trace-20261129/fate-classes.json` → `d50.residue.material_bytes`). The
   entity-range figure (17 089 B) is superseded and must not be quoted.
2. **Dose denominator** is reachability-aware **by construction, not by hand**: a material-residue case enters the dose
   denominator only if `fate-window.py` classifies it `in-ceiling` or `outside-slice`, i.e. some offered candidate's
   **content window** overlaps the span. `H3-TC22` (472 B) is class `no-window` under the window classifier and is
   therefore excluded by the classifier, not by a post-hoc judgement. Expected denominator: **15**.
3. Everything else is identical to h1: same instrument (`ZVEC_RAG_ORACLE_SPANS` inside the utility closure of
   `baseline_select`), same feature-gated build, same binary isolation check.

## Frozen gates

| gate | rule |
|---|---|
| control | flag off reproduces **770 hits / 927 assertions** and **240/240 packs byte-identical** to `arm-fragment` |
| dose | **≥ 95 %** of the reachability-aware material cases must differ (expected 15/15); below ⇒ **ARM_INVALID**, no interpretation |
| decision | **gold bytes**: POSITIVE if ≥ **50 %** of 16 617 B (≥ **8 309 B**) is recovered; NEGATIVE if < 25 % (< 4 154 B); INERT between, and INERT is reported as "ordering exhausted at this pool configuration" |
| P5 | reported through the same packs, labelled provisional (κ 0,55); never used to accept the arm |
| cost | wall and delivered bytes reported; a wall regression > 10 % blocks promotion even if the byte gate passes |

## Falsifier

If h1b recovers ≥ 8 309 B but P5 does not move beyond its own noise (baseline 188 of 218 with κ 0,55), the conclusion
is that **answer-level quality is not limited by gold-byte coverage** — which would move the loop to L4 (P5 calibration
and a second rater) before any further selection work.

## What h1b cannot settle

Whether a *learnable* rule can reproduce the oracle's ordering (h1 uses gold knowledge). That is L2/h2 and needs the
file-grouped split plus the L2 gate.
