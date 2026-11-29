# ADR 0002 — delivery is a rank prefix with first-fit-skip

**Status:** accepted (2026-11-29). Open to revision by E9 (fit-by-clip / evict-tail).

## Context

`fragment_recovery::baseline_select` supports a utility selector (score + 0.25 coverage − 0.35 overlap −
0.05 size ratio). The measured configuration sets `ZVEC_RAG_FRAGMENT_SELECT_RANK_ONLY=1`, which collapses
that utility to `-(rank)`. Acceptance (`accept_with_caps`) then **skips** any item that does not fit the
remaining bytes (`continue`, `fragment_recovery.rs:655`) and continues with later, smaller items.

## Decision

The measured and default behaviour is a **rank prefix cut at the byte/item caps, with first-fit-skip**.
Only two small buckets are genuinely chosen: the TES and answerability reserves, which are prepended and
share the same caps.

## Consequences

- A correct-but-large item can be dropped and its bytes backfilled with later, smaller, usually irrelevant
  fragments. This is a known defect, not a design goal; E7 (entity bodies) increases exposure to it, which
  is why E7 measures skipped-for-bytes items, their bytes and their gold content.
- Any claim that "selection failed" must first distinguish rank position from fit: an item at rank 449 is
  never reached, and an item that does not fit is skipped even at rank 5.
- Turning `RANK_ONLY` off is an experiment, not a config change.

## Amendment 2026-11-29 — E9c: the utility selector was re-tested on the current stack

Env-only arm with `ZVEC_RAG_FRAGMENT_SELECT_RANK_ONLY=0`, same binary, 240 cases: **769 vs 770** (net −1,
+10/−11), **T19 +2/−0**. Inconclusive by the gate, and no reason to switch. Two things follow:

- The *switch* is not the problem, so "turn selection on" is not a fix.
- The *objective* is the problem: `score` duplicates the ranker's own position, `coverage` is counted over a
  fragment window rather than a body, and the `overlap`/`size` penalties are hand-tuned constants. A
  selection objective worth testing must be evidence-shaped (coverage of the entity body, definition/aspect
  signal) and expressed per byte, with the ability to displace a weaker item — that is E9b, and it is a
  different hypothesis from E9c, not a re-run of it.

## Amendment 2026-11-29 (2) — E9a: clipping cannot help, arithmetically

`ZVEC_RAG_FIT_BY_CLIP` delivers the largest fitting prefix instead of skipping a piece. Measured: the flag
fires (267 clips, 174/240 cases, 63 % of refused bytes delivered) and recovers **nothing** — 0/267 clipped
pieces contained gold and 0 prefixes kept a gold span. The reason is structural: the room left at a skip is
**p50 = 7 B, p90 = 44 B**, and only 1.19 % of the 80,606 skips ever had ≥ 384 B free.

So the skip rule is not a precision leak; it fires exactly when the pack is already full. Rescuing a refused
piece therefore requires **evicting** something already selected (E9b), not trimming the newcomer.
Consequence for the pipeline: keep first-fit-skip, drop the clipping branch, and treat "who gets in" as the
only open question.

## Evidence

`fragment_recovery.rs:472` (rank-only utility) and `:655` (skip, not clip); rank-prefix replay showing the
24 KiB budget exhausted before the gold fragment's rank in 7/7 anchorless cases
(`anchorless-analysis-20261128/RECEIPT.md`).
