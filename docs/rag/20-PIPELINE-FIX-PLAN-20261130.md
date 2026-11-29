# 20 — Plan to fix the RAG pipeline (for review before execution)

2026-11-30. Every number below carries its provenance; numbers marked **[retracted]** must not be quoted. Written to
be reviewed adversarially before any executor touches the engine.

## 1. Goal and its acceptance test

| measure | today | target |
|---|---|---|
| **P5 answer-level** (`level == 2`, rubric v1) on the fragment profile | **188 / 218 gradable** | higher, with the grader calibrated (κ ≥ 0,70) before it accepts anything |
| assertion hits (proxy, reported only) | 770 / 927 | — (never a success criterion on its own) |
| **L2 transfer** | 124 (E12) | **≥ 124** — mandatory for any selection change |
| cost | 24 576 B / 64 items, ~1,5 s/case | unchanged budget; wall may not regress materially |

## 2. What is established (with provenance)

1. **The engine already extracts most of the pool**: at depth 50 it covers **240 of 301** gold spans
   (`receipts/layer0-writer-20261130/RECEIPT.md`), at depth 200 **259** (`fate-classes.json`).
2. **The remaining loss, by mechanism** (same files): `no-window` **27 → 5** spans with depth; `outside-slice`
   **18 → 28**; `in-ceiling` **16 → 9**. So depth moves the loss from "absent" to "beyond the prefix".
3. **The writer is not the problem**: 92,3 % of the 9 756 delivered items are exactly the candidate range; there is no
   entity expansion to fix. Delivery order comes from the selection metric (**only 6/240 cases deliver in rank order**).
4. **Answer-level headroom is real but ~3× smaller than assertion headroom**: gold-only packs give 207 answerable vs
   188 for the fragment arm (+19 cases), while assertions move +156 hits; conversion **0,36** at the ceiling and
   **0,52** for default → fragment (`receipts/p5-answer-level-20261129`, κ 0,55 — provisional).
5. **Flag contributions**: legacy 645 · five-selector-flags-off-but-ARM_ENV-on **672** (+27 = the ARM_ENV trio) ·
   full profile **770**; drop-one: `FRAGMENT_FLOW` −87, `FRAGMENT_RELEVANCE` −112 **but that arm runs `BudgetSelect`,
   not legacy**, `RANK_RRF_ONLY` −7, the other two inert. add-one (running) will say whether each is usable alone.
6. **Seven prior-style arms failed** (E11, E9b, E9c, E14, E17, E19, E21), the last with a measured 5–18× enriched signal
   that still moved **one** span.

## 3. What is retracted and must not appear in any plan claim

- **[retracted]** "+65 spans of ordering headroom at d50 / +98 at d200" — compared a rank strawman (161) with a gold
  oracle (226) inside an emulation that under-credits the engine (193 vs 240). The engine covers **more** than the
  emulated oracle.
- **[retracted]** "the scorer's gain is file memorisation" — that was a harness artefact (control through the old
  stitching path gave 131,4 instead of 161). Corrected file-split R = **0,215** for gradient boosting.
- **[retracted]** "depth does not deliver evidence" — depth delivers **+19** fully covered spans at span level; L2
  simply does not move.

## 4. Diagnosis in one paragraph

The pool holds the evidence, the writer delivers it faithfully, and the engine's own selection already converts 80 % of
gold spans into the pack. The quantified residue is **≤ 34 spans (≤ 11 %)**: 16 candidates ranked inside the prefix but
not delivered, plus part of 18 ranked beyond it. Assertion-level headroom to the gold ceiling is +156 hits, but at
answer level that is **+19 cases**. Therefore **the pipeline's ceiling is not in ordering heuristics** (seven failures,
one of them with a genuinely strong signal) and **not in the pool at depth 200** (5 spans). What remains is: (i) the
**selection metric itself** — a learned score, not a hand prior; (ii) the **budget allocation** between gold-bearing and
filler items; (iii) **P5 calibration**, without which no answer-level claim is decidable.

## 5. Plan — layers, each with a control and a falsifier

### L2/h1 — in-engine oracle (instrument first, product never)
Test-only flag `ZVEC_RAG_ORDER_OVERRIDE=gold` (default off, test builds only) that puts gold-bearing candidates first and
changes nothing else. Control: flag off reproduces **770 / 240 spans**. Deliverable: the first oracle number produced by
the **real** writer, in spans and in P5. Falsifier: if the oracle-through-engine reaches **≥ 270 spans**, the ≤34
estimate is wrong and the loss is in the selection metric → go to L2/h2 immediately.

### L2/h2 — learned scorer, in-engine, gated
Only if h1 shows usable headroom. Features are the ones that survived the file-split test (route membership, route ranks,
in-file rank, size, position, term overlap, query multiplicity), trained **across cases**, evaluated with the
**file-grouped split** and the **L2 gate**. Acceptance: P5 answer-level up with L2 ≥ 124; assertion hits reported but not
gating. Two iterations maximum (`LOOP-PROTOCOL.md`).

### L3 — budget allocation (only if h1 says the residue is in-ceiling)
Measure where the 24 KiB goes: `precision` is **2,77 %** (gold bytes ÷ delivered bytes), so the question is whether the
fill is displacing gold-bearing items. Candidates, each with a falsifier: (a) reserve bytes for the best-ranked
gold-*looking* items (score-based, not hand rules); (b) drop slivers below a size floor (E17 hurt once — re-test only
with P5, since the proxy may have mis-signalled); (c) item cap 64 → variable by size.

### L4 — P5 becomes the acceptance instrument
Second rater on the 60-case sample (design §4), reach **κ ≥ 0,70**; then re-run all arms' verdicts against P5. Until
then every answer-level number is provisional and must be labelled so.

### L5 — default profile
Ship a default change only with: add-one table, P5 gain, L2 ≥ 124, and no cost regression. `FRAGMENT_RELEVANCE` cannot be
enabled alone (it flips `mode` to `Fragment`) — the default must be a named profile, not a set of loose flags.

## 6. Order of work and why

1. L2/h1 (cheap, decisive, needs one flag + one arm).
2. add-one table (already running) → L5 input.
3. L4 second rater (independent of the engine, unblocks every answer-level claim).
4. L2/h2 or L3, chosen by h1's result — not before.
5. L5 last, on evidence.

## 7. Risks

- The ordering override flag must never ship in the product: it is a measurement instrument, guarded by a test-only
  build and `checks.jsonl`.
- A second rater is a human dependency; without it, L4 stays open and every P5 number stays provisional.
- The 240-case set is exposed — any scorer trained on it must be evaluated with the file-grouped split and, if it
  passes, on L2.
