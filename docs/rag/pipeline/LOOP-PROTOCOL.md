# RAG pipeline fix — loop protocol (plan → review → implement → verify → re-plan)

Written 2026-11-30 after the owner clarified that the fix effort is a **loop**, not a checklist: a failed layer is
investigated, the failure is classified, the plan is revised, re-reviewed and re-implemented, until the layer passes —
and then the next layer starts. This document is the operating contract for that loop.

## 0. Goal (what "done" means)

The pipeline must deliver, for the frozen 240-case set, evidence that **answers** the question, not merely evidence
that covers assertions — and that improvement must **survive transfer to L2**.

| measure | where | role |
|---|---|---|
| P5 answer-level (`level == 2`, rubric v1) | 240 cases, three pack sets | primary quality measure |
| assertion hits | frozen `run_quality.py` | proxy, reported alongside only |
| L2 (≥ 124) | held-out partition | **transfer gate**: a gain that does not transfer does not count — but this partition is at 124/132 = 93,9 %, so it cannot *demonstrate* a transfer either; see `AGENTS.md` §4 |
| wall / items / bytes | per case | cost is a constraint, never a reason to call an arm positive |

A layer is "achieved" only when its acceptance test passes **and** the L2 gate holds if the layer touches selection.

## 1. Layers, in order, each with its own acceptance

| # | layer | acceptance | status before the loop starts |
|---|---|---|---|
| 0 | **instrument validity** — controls reproduce known numbers; writer emulation matches the engine; claims carry provenance | every control in `checks.jsonl` passes | **failing**: writer emulation gives 99 spans where the engine gives 240 |
| 1 | acquisition / pool (recall at depth) | gold window present in the pool for the cases the layer claims | measured: `no-window` **29 spans** at d50 under the corrected counter (`pack window + content`; 27 came from the superseded coordinate family — which counter produced it is **unresolved**, see ledger `P-stage-loss`) → the d200 split has **not** been recomputed under the corrected counter, so do not quote it |
| 2 | selection / ordering (what enters the pack) | answer-level gain with the L2 gate | **open**: 7 heuristic priors failed; learned cheap features reach R≈0.05–0.21 of an **uncalibrated** headroom |
| 3 | delivery / writer (budget, clipping, expansion) | no gold window lost inside the delivered prefix beyond a stated budget | **open**: `outside-slice` **27 spans** at d50 under the corrected counter (18 was the superseded coordinate); d200 not recomputed; displacement cost unknown until layer 0 passes |
| 4 | answer-level + transfer | P5 improves and L2 ≥ 124 | **open**: P5 κ 0.55 < 0.70 gate; the single rater is a **worker agent, non-blind, non-independent**, so κ is checker consistency, not agreement |
| 5 | product default | default profile change has an evidence table and no regression | **open**: flags are not independent (`mode` flips to `BudgetSelect` when `FRAGMENT_RELEVANCE` is dropped) |

**A layer may not be "passed" using a number produced by a layer-0 instrument that has not passed its own control.**
That rule alone would have blocked three wrong conclusions in the previous session.

## 2. The loop, per layer

```
1. HYPOTHESIS      one sentence, falsifiable, with the mechanism named
2. PREREG          concept · operational definition (function) · artifact (file#pointer + sha)
                   · control (number that must reproduce) · unit + n · expected effect · falsifier
                   · cost ceiling (wall, bytes, jobs)
3. IMPLEMENT       one writer; smallest change; unit tests for the invariant the rule claims
4. RUN             controls first, then the arm; scratch in ./.tmp/, never /tmp
5. VERIFY          verify.py over the layer's checks; any FAIL ⇒ the run is INVALID, do not interpret
6. VERDICT         POSITIVE / NEGATIVE / INERT / UNSTABLE, decided by the prereg's own bands
7. IF NOT POSITIVE → FAILURE TRIAGE (below) → revise the hypothesis → back to 2
8. IF POSITIVE     → L2 gate; if L2 fails ⇒ triage as class T; if it passes ⇒ freeze the result, next layer
```

Loop rule: **no more than two iterations of the same hypothesis.** After two failures of the same mechanism, the
mechanism is closed and the layer must change (not the parameter).

## 3. Failure triage — what the loop must decide before re-planning

| class | signature | what to do |
|---|---|---|
| **I — instrument** | a control does not reproduce; the emulation and the engine disagree on a number that a conclusion depends on | fix the instrument first; **no verdict** on the hypothesis; the earlier verdict is marked retracted |
| **H — hypothesis** | instrument valid, effect absent or reversed | close the mechanism; move to a different mechanism, not a different constant |
| **M — implementation** | instrument valid, unit test of the claimed invariant fails | fix the code; the hypothesis is untested, not refuted |
| **T — transfer** | effect present on the exposed set, absent on L2 **and the L2 control had headroom** | record as non-transferable; **if the control was already at ≥90 % on that partition the label is `TRANSFER_UNVERIFIED`, not non-transferable** — check headroom first (`docs/rag/AGENTS.md` §4); the amended E12 row is the worked example |
| **E — metric** | assertion and P5 disagree in the same direction across arms | the metric is the subject; P5 calibration comes before more arms |

Every triage ends with one written sentence: *"the failure is class X because evidence Y; the next hypothesis changes
Z, not W."* A verdict without that sentence does not close.

## 4. Operating rules (learned the hard way this session)

- **Two CPU-bound jobs at most.** Six subagent timeouts happened because four to five heavy jobs ran together on a
  15 GB machine with swap in use. Light analysis may run beside one heavy job.
- **One writer per worktree**; a second writer resets instead of committing a tree that never existed.
- **Scratch is `./.tmp/` in the working directory**, never `/tmp` (tmpfs, 7.7 GB, filled twice; EDQUOT killed a runner).
- **Controls precede results** in every run and are named in the receipt.
- **Thresholds may not be changed after a result** except as a dated errata that states it is post hoc and whether it
  tightens or loosens.
- **Provenance is part of the number**: file, JSON pointer, sha. A number without provenance is a rumour.
- **Retractions are first-class**: when an instrument is fixed, the earlier verdict is amended in place, not deleted.

## 5. Where the artefacts live

| artefact | path |
|---|---|
| claims + invariants (machine) | `docs/rag/checks.jsonl`, checked by `rust/scripts/verify.py` |
| run receipts | `docs/rag/receipts/<task>-<date>/RECEIPT.md` |
| pre-registrations and errata | same directory as the receipt, `*-PREREG.md`, `*-ERRATA*.md` |
| raw runs, packs, dumps | `~/.cache/zvec-grep/<task>-<date>/` (receipts reference them by sha) |
| loop state | `docs/rag/pipeline/LOOP-STATE.md` — current layer, open hypotheses, last verdict, exact next action |
