# Loop state (updated at every verdict)

## Layer 0 — instrument: **closed** (retraction recorded)

- `verify.py` + `checks.jsonl` (18 checks): the single deliberate failure is `writer.emulation.control` (99 vs 240);
  `h1.dose.literal` is pending until the h1 receipt lands.
- Retracted: "+65/+98 span ordering headroom", "the scorer's gain is file memorisation", "depth does not deliver
  evidence". The engine covers **240** spans at depth 50, more than the emulated gold oracle (226).

## Layer 1 — acquisition: measured, not a lever at depth 200

`no-window` 28 spans (d50) → 5 (d200). Depth converts the loss into `outside-slice`, it does not remove it; L2 does not
move (124 → 124).

## Layer 2 — selection/ordering: **h1 ran, verdict ARM_INVALID**

- Control passed (240/240 byte-identical, 770 hits), dose gate failed at **15/16**, so no verdict; the recovery
  (11 066 B, 12/17 spans, P5 +8) is exploratory.
- **Next hypothesis (L2/h1b)**: re-run with the corrected, window-based denominator **16 617 B** and a
  reachability-aware dose gate (denominator = material-residue compounds with a *reachable window*, computed by
  `fate-window.py`). Same controls, same byte rule (POSITIVE ≥ 50 % = 8 309 B), and the answered question for TC22 is
  now classified `no-window`, not orderable.
- At most one more iteration of this mechanism (`LOOP-PROTOCOL.md` §2).

## Layer 3 — delivery/chunking: **a new candidate**

Chunking inside large entities produces spans no delivered window can reach (`H3-TC22` 472 B; `v31/H3C16` same class).
This is not orderable and not a pool-depth problem; it needs a chunk-boundary experiment with the same controls.

## Layer 4 — P5: provisional

κ 0,55 < 0,70; one rater. P5 numbers may inform but cannot accept or reject an arm until a second rater exists.

## Layer 5 — default profile: measured, needs a repeat

add-one from legacy: `add-flow` 663, `add-relevance` 675, `add-both` **775**, full five-flag profile 770. Neither flag is
usable alone (+18 / +30); together +130. The 5-point gap between 775 and 770 is within noise — a repeat of those two arms
is required before any default-profile claim.

## Rules in force

Two CPU jobs · one writer per worktree · scratch in `./.tmp` · controls before results · no post-hoc gate re-basing ·
provenance (file#pointer+sha) on every number · retractions first-class · a check may never point at prose · a classifier
must state the coordinate system it uses (entity range vs fragment window) — that mistake cost one span and one gate.

## Errata (2026-11-30): h1b verdict is **ARM_INVALID**, not INERT

The 16 617 B denominator came from a classifier that used entity `range`, not candidate `content_range` or delivered
pack ranges. Its 8 309 B absolute POSITIVE threshold is therefore invalid. Do **not** re-base the verdict on a corrected
denominator after seeing the run. h1b's 11 066 B, 15/15 dose and P5 +8 are exploratory only. The original h1b POSITIVE
and the later INERT label are both superseded. Correct d50 trace rerun is in `./.tmp/l3-d50/`; L3/h1 remains unresolved.
