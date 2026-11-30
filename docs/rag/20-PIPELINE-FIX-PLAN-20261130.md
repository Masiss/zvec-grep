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

---

# Revision 2 — after adversarial review `2c208a22` (APPROVE-WITH-CHANGES)

Supersedes §5/L2/h1 and the residue framing in §4. The review found three blockers; all three are accepted after
verification, and the numbers below were recomputed from `fate-classes.json`.

## R2.1 Residue restated in gold bytes, near-miss split out (blocker 2)

My "≤34 spans" counted **spans**, which hid the fact that most of them are numerically trivial. Per-span loss, depth 50:

| slice | spans | gold bytes lost | orderable? |
|---|---|---|---|
| `in-ceiling` **near-miss** (≤ 26 B missing) | 12 | **58 B** | not a target — noise |
| `outside-slice` near-miss (≤ 26 B) | 5 | ~26 B | noise |
| `in-ceiling` **material** (> 26 B) | 4 | **4 876 B** | target |
| `outside-slice` **material** | 13 | **12 213 B** | target |
| `no-window` (any size) | 27 | 13 218 B | **not orderable** — pool only |

So the orderable residue is **17 spans / 17 089 B of material loss** plus 17 near-miss spans worth 84 B, and the
"16 in-ceiling spans" I quoted earlier are mostly spans already delivered to within a few dozen bytes. **h1 must be
decided in gold bytes, not spans**, and the near-miss split must be declared in the prereg.

Depth 200 for the same split: near-miss 11 spans / 68 B; material 26 spans / 21 538 B, of which `outside-slice` is 24.

## R2.2 h1's acceptance rule, corrected (blocker 1)

The old falsifier (`oracle ≥ 270 spans`) sat **inside its own bound** (240 + 34 = 274), so a bound-confirming run would
have read as a refutation. Corrected rule:

```
control   flag off     : 770 hits, 240 full spans, packs identical to arm-fragment (byte-level)
dose      flag on      : packs differ on ≥ 95 % of cases with material residue, and gold-bearing candidates' median
                         delivered position moves to the front — otherwise ARM_INVALID (the override did not take)
decide    in gold bytes: orderable residue today = 17 089 B (d50)
          POSITIVE if the oracle recovers ≥ 50 % of that residue (≥ 8 544 B) in material spans,
          NEGATIVE if < 25 % (< 4 272 B), INERT between — and INERT is reported as "ordering exhausted"
guard     the run must also report P5 answer-level through the same packs (the answer-level ceiling has never been
          measured through the real writer; quoting O1/oracle.py for it repeats the error this project keeps making)
```

## R2.3 Injection point, corrected (blocker 3)

Sorting the candidate list is a **no-op**: `baseline_select` (`fragment_recovery.rs:461`) re-picks the maximum of

```
utility = score + 0,25·coverage − 0,35·overlap − 0,05·(size / byte_budget)
```

on **every** iteration, and `accept_actions` (line 526) re-orders the reserve path afterwards. The override must
therefore enter **inside the utility closure**, not before it:

- `ZVEC_RAG_ORACLE_SPANS` = path to a per-case JSON of `[[start, end], …]`, read only when set;
- inside the utility closure, if a candidate's path matches and it overlaps a span, add a large constant (e.g. `1e6`);
- everything else unchanged — same budgets, same clipping, same reserve path;
- **test builds only**: the variable is rejected outside `cfg!(test)` or a `--features oracle-override` build, and
  `checks.jsonl` records that the arm binary's sha is not the product binary.

The harness sets the variable per case (one process per case in `rag-arm.py`), so no case lookup is needed inside the
engine.

## R2.4 What the review also caught, and I accept

- §4 of this plan quoted **O1 (`oracle.py`, in-memory packer)** as the answer-level ceiling. That is the same error class
  as the retracted +65: a number from an instrument the `checks.jsonl` entry itself marks as "NOT the engine writer".
  O1 numbers may be quoted only as an emulation bound, never as the pipeline's ceiling.
- §5 said "add-one (already running)": at that moment the sweep had aborted on its own 672 control and no `add-*` arm
  existed. It is running now under a corrected driver (`driver6.log`), and no result is claimed until its three controls
  (645 / 672 / 770) pass.

---

# Revision 3 — the residue is 16 spans / 16 617 B, and L2/h1 is ARM_INVALID

**Two corrections, both from evidence produced after Revision 2.**

## R3.1 The fate classifier used the wrong coordinate system (found by the h1 worker)

`context_group_items`'s `range` is the **entity** range; the selector acts on the **fragment window**, which inside a
large entity is only a chunk (H3-TC22: entity 284–4438, delivered window 287–2087, gold span 3482–3954 — the entity
covers the span, the window never does). My classifier therefore counted spans as "reachable" when no delivered window
could reach them.

Recomputed on fragment windows (`receipts/fate-trace-20261129/fate-window.py`, `fate-classes.json`):

| depth | full | outside-slice | in-ceiling | no-window |
|---|---|---|---|---|
| 50 | 240 | **17** | 16 | **28** |
| 200 | 259 | 28 | 9 | 5 |

One span (H3-TC22, 472 B) moves from `outside-slice` to `no-window`: it is a **chunking artifact**, not orderable.

**Corrected residue at depth 50**: orderable **33 spans / 16 701 B**, of which near-miss (≤26 B missing) 17 spans /
**84 B** and **material 16 spans / 16 617 B** (12 outside-slice + 4 in-ceiling). At depth 200: material 26 spans /
18 172 B. The h1 byte rule's denominator is therefore **16 617 B**, not 17 089.

**Layer-3 finding**: chunking inside large entities creates spans that **no delivered window can cover** at this pool
configuration. That is a candidate layer-3 item (chunk boundaries), and it is not reachable by ordering.

## R3.2 L2/h1 — verdict **ARM_INVALID** (dose gate), measurements kept as exploratory

| item | value |
|---|---|
| control (flag off) | 240/240 packs byte-identical, **770 hits / 927**, 0 errors ✓ |
| dose (registered) | **15/16 = 93,75 %**, gate **FAILED** |
| exploratory recovery | **11 066 B**, **12/17** material spans, P5 188 → **196** of 218 (κ 0,55) |
| code | reverted, `l2-h1-oracle.patch` kept, product binary `5acec016…` untouched |

The worker proposed excluding the failing case on a dedupe mechanism; I checked the fragment ids and **refuted it** —
the two windows have different ids, so `fragment:{fragment_id}` cannot have dropped either. The real cause was R3.1.
No errata re-bases a gate on a mechanism that could not be demonstrated; the run stays invalid and the numbers stay
labelled exploratory.

**What h1 nevertheless establishes**: the oracle override **does** act when a reachable window exists (15 of 16 cases),
the flag-in-utility-closure design works, and the recovered bytes are of the order of two thirds of the material
residue. That is enough to justify **one** re-run with the corrected denominator and a reachability-aware dose gate
(L2/h1b) — not enough to claim a gain.

---

# Revision 4 — the loss is 20,5 KB of clipping + 37 KB of non-selection + 13,8 KB of pool

**Trigger**: while verifying h1b I recomputed delivered coverage from `pack.json` instead of `context_selected`. The pack
clips later items against earlier ones, so the pre-clip ranges overstate delivery.

| loss channel (depth 50, 301 spans) | gold bytes | spans | mechanism |
|---|---|---|---|
| **overlap clipping** (pre-clip → post-clip) | **20 525** | — | `clip_fragment_overlap` removes bytes already covered by earlier items |
| **not selected but orderable** (`outside-slice` 27 + `in-ceiling` 16) | **37 123** | 43 | rank/budget/selection metric |
| **not in the pool** (`no-window`) | **13 793** | 29 | acquisition / chunking |
| total lost | **50 916** | 72 | of 301 spans; **229 fully covered** |

Recovered by the gold oracle through the real writer: **11 066 B** (h1b) = **21,7 % of the 50 916 B**, and 29,9 % of the
material orderable residue. So **ordering knowledge is not the biggest lever** — it recovers a fifth of the loss.

## Revised layer order (supersedes §6)

| # | hypothesis | control | falsifier |
|---|---|---|---|
| **L3/h1** | overlap clipping removes gold: measure, for the 20 525 clipped bytes, **which earlier item caused the clip** and whether that item is itself gold-bearing. If most gold is clipped against **non-gold** items, clipping policy is the lever | the measured 20 525 B and the 229 full spans must be reproduced by `fate-v3.py` | if ≥ 80 % of clipped gold is clipped against **gold-bearing** items, clipping is not wasteful (it removes redundancy) and the channel closes |
| L3/h2 | budget allocation: 24 KiB is spent at precision 2,77 %; test a size-aware admission (slivers cost an item slot) **with P5 as the measure** | flag off reproduces 770 / 229 spans / P5 188 | P5 must move; a hits-only gain does not count |
| L2/h2 | learned scorer in-engine, file-grouped split, L2 gate | — | at most two iterations |
| L4 | P5 second rater, κ ≥ 0,70 | — | blocks every answer-level claim until done |

L2/h1b is closed as INERT: the instrument is proven (control byte-identical, dose 15/15) but ordering recovers 29,9 % of
the orderable residue, not half.

---

# Revision 5 — withdraw the initial L3/h1 attribution; correct measurement is running

The claims in Revision 4 that the loss was 20 525 B of overlap clipping, 20 545 B of budget narrowing, and that L3/h1
was positive are **withdrawn**. Both numbers were produced by comparing `context_selected.range` (entity range) with
pack item ranges, not `content_range`. The reported "narrowed item" count mostly reflects ordinary fragment windows
inside entities. The previous `lost_to_budget` split was tautological, not causal. See
`receipts/l3-h1-delivery-20261130/ERRATA.md`.

The new depth-50 dump (`.tmp/l3-d50/`) is retaining both candidate and selected `content_range`, alongside packs. No
L3 verdict is valid until candidate → selected → pack transitions are joined on fragment/source identity and the
20 525 B aggregate is independently reproduced in the correct coordinate system. The question remains: among gold bytes
inside offered candidate windows but absent from packs, how many were removed by overlap clipping, budget rejection, or
never selected? No product change is authorized or implied by the withdrawn measurement.
