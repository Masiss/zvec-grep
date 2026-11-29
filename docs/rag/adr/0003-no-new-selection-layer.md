# ADR 0003 — no new selection layer without a reserve-checked gain

**Status:** accepted (2026-11-29).

## Context

Seven selection-side changes were measured on the exposed 240-case set (TES, answerability reserve,
densest window, anchored windows 2/4 KiB, definition anchor, symbol anchor, displacement accounting
variants). The best exposed-cohort gain was +19; on a fresh corpus (L2 holdout) the stack is **neutral**
(124 = 124 against base), and every gain was produced by exposing or fixing, not by adding a layer.

## Decision

A new selection/ranking layer is not merged on exposed-cohort evidence alone. It must (a) move the 19
all-or-nothing targets, (b) survive the L2 gate partition, and (c) not regress the untouched 20-case
reserve. Layers that fail are reverted, with the patch and receipt kept.

## Consequences

- Effort moves to the two confirmed constraints: rank position (features, not layers) and the delivery
  unit (entity bodies, fit rule).
- The exposed 240 cases are regression evidence only; they can no longer justify a promotion.
- The reserve stays closed until a candidate passes the gate partition, so the final check remains
  unspent.

## Evidence

`docs/rag/16-ROOT-CAUSE-AUDIT-AND-NEXT-20261128.md` §2 (ledger) and §3 (root cause); L2 numbers in
`~/.cache/zvec-grep/holdout-l2-20261128/EVAL-RESULTS.md`.
