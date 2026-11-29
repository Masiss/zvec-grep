# 16 — Root-cause audit of the RAG head, and the next moves (2026-11-28)

Scope: this document answers one question with measurements — *why does a 24 KiB pack carry so little
answering evidence, and what can actually change that?* It records what was tried, what failed and why,
and ranks the remaining moves. It is not a plan to keep trying selector tweaks.

## 1. The measured chain

| link | evidence | verdict |
|---|---|---|
| Corpus admission | rust 302/302 `.rs` indexed (L2 holdout, `--no-ignore=true`); H3R10 corpus 335/337 with the two omissions named | adequate, but silent without P2-2 |
| Recall (pool) | 18/19 wrong-file cases have a gold fragment in the depth-200 pool; 1/19 (`rust20`) appears at rank 1297 at depth 800 | adequate for 18/19 |
| **Rank position** | gold fragments sit at pool rank **38–1266, median 449**; a 24 KiB pack holds **23–64 fragments** | **binding constraint** |
| Byte precision | 2.7 % of delivered bytes are gold bytes (p50 2.0 %) | consequence of the above |
| Selection | 7 selection-side changes measured (below); best transferable result 0 | bounded by rank position |
| Budget | 24 KiB is full in 19/19 target packs (24.4–24.6 KB) | a hard ceiling given low precision |

Rank-prefix replay over the real pools (anchorless analysis) shows the budget is **spent before the gold
fragment's rank in 7/7 pool cases** (room left 0–85 bytes when gold's turn comes). So "the selector
ignored an available candidate" is false; "the budget ended before the candidate's position" is what
happens.

## 2. Experiment ledger (all measured, same 240 exposed cases unless stated)

| # | Change | Result | Verdict |
|---|---|---|---|
| E1a | Anchored path existed but compared `X.cs` to bare stems | **0/240 changed** — unreachable code path | defect found |
| E1b | Fix anchoring form (`file_anchor_stem`) | +20/−1 = **+19**; 9/19 targets delivered the gold file | positive, but see L2 |
| E2 | Densest-identifier window inside the anchored file | **0/240** changed (rule never fired: questions name one identifier) | inert, reverted |
| E3 | Anchored window 2 KiB / 4 KiB | +16 (0 lost) / +36 (−5) | positive on exposed, see L2 |
| E4 | Displacement guard for widened windows | +13 (worse than 2 KiB without the guard) | dominated, reverted |
| E5 | Definition/aspect rank bonus (`ZVEC_RAG_DEFINITION_ANCHOR`) | on the 19 targets **0 change**; whole set +14/−10 = +4 | negative, reverted |
| E6 | Symbol-anchored acquisition (`ZVEC_RAG_SYMBOL_ANCHOR`) | on the 19 targets **0 change**; whole set +9/−8 = +1; zero anchors delivered on the anchorless targets (`unwrap`, `fmt`, `main`, `arg` are defined in >5 files, so the ambiguity rule rejects them) | negative, reverted |
| P1-6 | Minimum useful reserve piece (32 B) | broke 3 clipping tests; expected gain < 500 B across 165 cases | reverted |
| P1-7a | Displacement: `sum` + partial-overlap credit + reserve protection | −10 (four cases) | negative, reverted |
| P1-7b | Displacement: `max` + clip credit + reserve protection | −2 | negative, reverted |
| 2c | One shared tokeniser | packs byte-identical; 773 = 773; 0/240 vectors changed | neutral, branch only |
| E7 | Entity bodies instead of sub-entity fragments (`ZVEC_RAG_ENTITY_UNIT`) | 770 = 770, T19 +0/−0; the index entity is the whole impl/file (10–29 KB), so groups either exceed a 4 KiB cap (1,061) or re-deliver what was already whole | negative, reverted |
| E9c | The existing utility selector (`SELECT_RANK_ONLY=0`) | 769 vs 770, T19 +2/−0 | inconclusive, no switch |
| E9a | Fit by clipping instead of skipping (`ZVEC_RAG_FIT_BY_CLIP`) | 267 clips, 63 % of refused bytes delivered, **0/267 contained gold**; room at skip p50 7 B / p90 44 B | negative (mechanism), reverted |
| **L2** | Fresh corpus (`zvec-grep@7a2d1ba`), 40 gate cases | stack 120 vs base 124 → after the ambiguity fix **124 = 124** | **no transfer** |

L2 is the decisive one: the +19/+16/+36 measured on exposed cohorts **do not generalise**; the only L2
deficit was a defect (ambiguous file stems) that also cost 3 assertions on the exposed set (773 → 770).

## 3. Root cause

Within the current architecture the pack is filled in **rank order** up to 24 KiB. The ranker's features
are (a) RRF fusion position, (b) per-route scores, (c) query-term coverage of a fragment, (d) symbol and
definition bonuses computed from entity metadata. For a question without a file name, thousands of
fragments share the same query terms, so the *feature space cannot separate* the one fragment that
contains the answer from its neighbours: measured, gold lands at rank 449 (median) among ≤2,785 pool
fragments, and the delivered head stops at ~rank 60.

Two candidate causes are **eliminated by measurement**:

- *Not* acquisition: the gold fragment is in the pool in 18/19 cases (7/8 anchorless).
- *Not* selector policy: removing the answerability reserve, replaying rank-prefix with plain caps, and
  seven policy variants all fail to deliver gold where the rank is deep; the budget is already spent.

Two are **confirmed**:

1. **Rank quality**: no feature expresses "this fragment is the definition/body of the thing being asked
   about". A bounded additive bonus (E5) cannot lift rank 449 past a crowd of term-sharing fragments.
2. **Delivery granularity**: the unit is a sub-entity fragment (23–64 per pack, single-digit precision),
   so even a correct file rarely contributes its answering span (`delivered-but-wrong-span` in 3/11
   control cases).

## 4. What this means for the product goal

The product goal is one engine call returning enough cited evidence, at 24 KiB. With 2.7 % byte
precision, 24 KiB delivers ~650 B of answering evidence; that is the arithmetic behind the ceiling. No
amount of *selection* work changes it, because selection cannot invent precision the ranker does not
have. Only three things can: better rank features, a larger budget, or a different delivery unit.

### Consequences for the proposals below

P1 (rank bonus) and the symbol-anchor variant are **closed by measurement** (E5, E6). P2 (entity
granularity) is **closed** (E7): the index's entity is not a delivery-sized unit. Clipping refused pieces is
**closed** (E9a): the pack is full to ~7 bytes when a piece is refused, so the only way to admit it is to
evict something. That leaves eviction by evidence density as the single selection lever with a mechanism —
and it is a policy change, not a knob.

## 5. Proposals, ranked by expected value per cost

**P1 — Direct definition/body acquisition for named symbols — TRIED AS E6, NEGATIVE.** The mechanism
works but never fires for the cases that matter: the identifiers that the anchorless questions name
(`unwrap`, `fmt`, `main`, `arg`, `of`, `Cb`) are defined in more files than any uniqueness rule can
accept, and guessing (as file anchoring proved in `8990446`) costs more than it gains. Below is the
original rationale, kept because a *disambiguated* variant is still the best remaining idea.
For a question naming an identifier (`unwrap`, `Cb`, `IndexWriteStats`), resolve the *entity* whose
declaration matches it and deliver its body, instead of relying on term-matching to surface it. This is a
bounded internal lookup over the existing index (no new store, no model), the pattern that already exists
for files (`direct_file`) but keyed on symbols. Coverage measured on the anchorless failures:
definition-site unique in corpus 2/8, ≤5 files 3/8, plus aspect-density fallback 4/8 — overlapping, so
expect 3–5 of 8 targets (≈12–20 assertions, +1.3–2.2 pp) with an explicit ambiguity rule (common names
like `main`, `arg` must not be guessed). Cost: 1–2 days + measurement; risk: precision on common names.

**P2 — Entity-granularity delivery.** Deliver whole entities (function/class/config block) up to the
budget instead of arbitrary sub-entity windows. Attacks `delivered-but-wrong-span` directly. Cost: 2–3
days; risk: fewer items per pack (needs a per-entity size cap).

**P3 — Budget decision (owner).** 24 KiB → 32/48 KiB is a product/token-cost decision, not an engine
tuning knob; it needs the cost harness from P5 before any claim. Measured dial (existing packs): 4 KiB
517, 8 KiB 672, 12 KiB 709, 16 KiB 728, 24 KiB 754 assertions — diminishing but positive.

**P4 — Auditability (in progress).** P2-2/P2-3 (admission ledger + `FileRecord.format/language`) make
"absent vs excluded" answerable; this does not raise quality but it makes every future measurement
trustworthy (H3R10 was a 2-file silent exclusion).

**P5 — Answer-level and cost harness.** Assertion coverage is a proxy. Without delivered-token counts,
LLM cost and answer correctness, "RAG improved" cannot be claimed for the product goal. Cost: 1–2 days.

## 6. Decision rules for the next round

- A rank/acquisition change is **positive** only if it moves the 19 all-or-nothing targets (not the whole
  set) and survives the L2 gate partition; promotion additionally requires the untouched 20-case reserve.
- Any change whose exposed-cohort gain does not reproduce on L2 is recorded as **non-transferable** and
  reverted, as with E3/E4.
- No default flips, no budget change, and no promotion without the reserve check and an owner decision.

## 7. Reproduction

Preregs and receipts: `~/.cache/zvec-grep/rag-arch-20261128/{e1-anchored,e2-window,p17-accounting,REPORT.md}`,
`~/.cache/zvec-grep/holdout-l2-20261128/{FREEZE.json,EVAL-RESULTS.md,E5-PREREG.md}`,
`~/.cache/zvec-grep/anchorless-analysis-20261128/RECEIPT.md`. Code state: branch
`work/recover-rag-evidence-20261126` (9 local commits, not pushed) plus branch
`experiment/rag-single-tokenizer` (2c, quality-neutral by measurement).
