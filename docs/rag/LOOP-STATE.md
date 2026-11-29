# Loop state (updated at every verdict)

## Current layer: 0 — instrument validity. Status: **closed with a retraction, next layer unblocked**

### L0/h1 — "a faithful offline writer emulation is required" → **FAILED (class I), then dissolved**

The emulation reached 193 spans against the engine's 240 even when given the engine's own delivery order. Cause found
(not a geometry bug): the engine delivers the **candidate range** 92,3 % of the time, and orders by its own selection
metric — **only 6 of 240 cases deliver in candidate rank order**. So the emulation was never modelling the engine's
order.

**Retracted**: the "+65 spans of ordering headroom at depth 50 / +98 at depth 200". It compared a rank-order strawman
(161) with a gold-oracle order (226) inside a writer that under-credits the engine; the engine's real pack covers
**240**, more than the emulated oracle. Recoverable ordering residue is **≤ 34 spans (≤ 11 %)**: 16 in-ceiling plus
part of 18 outside-slice. (`receipts/layer0-writer-20261130/RECEIPT.md`, retraction recorded in `checks.jsonl`.)

### L0/h2 — "claims can be machine-checked" → **PASSED**

`rust/scripts/verify.py` (200 lines, stdlib, <1 s) over `docs/rag/checks.jsonl`: **14 pass / 1 fail, exit 1**, where the
single failure is the deliberate known-broken fixture (`writer.emulation.control` 99 vs 240). Backtest performed on real
artifacts: 672 ≠ 645 (ARM_ENV trio +27), oracle 908 with its "in-memory packer, not the engine writer" caveat,
fate classes per bucket for both depths, P5 cross-tabs recomputed from the JSONL, binary sha. Two gaps fixed after the
first pass: the depth-200 fate table became machine-readable (`fate-classes.json`) and the layer-0 numbers became
`layer0.json` — a check may never point at prose.

## Next hypothesis (layer 2, needs the layer-3 instrument)

**L2/h1 — the gold oracle must run through the real writer.** Add a test-only ordering override
(`ZVEC_RAG_ORDER_OVERRIDE=gold`, default **off**, test builds only) that puts gold-bearing candidates first and leaves
everything else unchanged.

- Control (flag off): must reproduce **770 hits / 240 full spans** at depth 50.
- With the flag on: the delta is the **true** ordering headroom, in spans **and** in P5 answer-level.
- Expected on current evidence: **small** (≤ 34 spans, i.e. ≤ 11 %), because the engine already covers 240 of 301.
- Falsifier: if the oracle-through-engine reaches ≥ 270 spans, the ≤34 estimate is wrong and the loss is in the
  selection metric, not in the pool.
- Cost: one flag + one arm; the L2 gate applies if the delta looks usable.

## Open measurements (not hypotheses)

- add-one from legacy for `FRAGMENT_FLOW` / `FRAGMENT_RELEVANCE` + the ARM_ENV trio's +27 — subagent `5b1b025c`.
- P5 grader κ 0,55 < 0,70 gate; a second rater is required before P5 numbers are used to accept or reject an arm.

## Rules in force

Two CPU jobs at most · one writer per worktree · scratch in `./.tmp/` · controls before results · no post-hoc threshold
change without a dated errata · provenance (file#pointer+sha) part of every number · retractions first-class ·
**a check may never point at prose**.
