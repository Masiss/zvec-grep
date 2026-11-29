# 19 — Pipeline fix plan, after the L2 transfer check (2026-11-29)

Supersedes the "next steps" ordering in `18-…md` §6 where the two disagree; the evidence base is
`18-…md` §1 plus the new L2 line below. Fixed already and **not** part of this plan: FIX-1…5
(`receipts/fix-budget-instrumentation-20261129/RECEIPT.md`, commit `46870624`, `NODRIFT_OK`,
240/240 delivered packs byte-identical).

## 1. New evidence: E12 does not transfer

E12 (depth 200, same 24 KiB) looked like the first quality win: 770 → 800 on the exposed 240,
`net(T19) +15`, 0 T19 losses. The L2 gate partition (40 cases, untouched by any arm, `FREEZE.json` ids
only, reserve still closed) says:

| L2 gate partition (40 cases) | off (`--limit 50`) | on (`--limit 200`) |
|---|---|---|
| hits | **124** | **124** |
| per-case | — | 38 unchanged, **1 gain (+4)**, **1 loss (−4)** |

Net 0 with one win and one loss. By ledger rule 3 the exposed-cohort gain is **non-transferable**, so:

- **Do not change the depth default.** The 19-case T19 block moved (+15) while the 40-case L2 block did
  not move at all; that is the signature of a cohort-specific effect (T19 is a selected set of hard
  failures), not of a general improvement.
- Depth 200 also costs ≈ +82 % CPU per request. Paying that for a non-transferable gain is a no.
- The useful residue of E12 is diagnostic: **the pack composition changes at depth 200 without changing
  answers**, i.e. the binding constraint is not how many candidates we fetch.

## 2. What that leaves, and why it is narrow

Three facts together:

1. Re-allocation inside 24 KiB has failed four times (E11 0, E10 −242, E9b −12, and the FIXED
   measurements put two of those below their own MDE).
2. More candidates change composition but not answers (E12, L2-neutral).
3. The pool is **file-concentrated**: gold *file* rank median **2** and inside the top 100 files in 89.6 %
   of cases, while the gold *window* sits at fragment rank 449, and the busiest file supplies a median of
   **102** candidate windows (max 282) — `receipts/e13-candidate-pruning-20261129/G0-CENSUS.md`.

So the only untested selection question with a population behind it is **which window of an
already-selected file** is delivered. That is not E10 (which forbade the question with a 2-window cap and
refilled by rank), and not E11 (which asked it with 2 options inside an entity).

## 3. Phases

### Phase A — finish the fix lane's tail (no behaviour change; ~1 h)
1. Make `rust/scripts/rag-arm.py` the only runner in the docs and the receipts (the frozen cache runner
   stays as a historical reference; new arms cite the harness).
2. Record in `18-…md` §1 that the items-cap waste is now measured per request (`items_cap_bound`
   7/240 default, 8/240 at depth 200) and belongs to Phase C.
3. Mirror the L2 exploratory result as an E12 addendum + ledger note "non-transferable".
*Expected:* no delivered byte changes; the next arm starts from a clean, instrumented baseline.

### Phase B — within-file window choice under a file byte share (ONE arm; prereg first)
Hypothesis: a pack that keeps its file set but chooses the **declaration-bearing windows** of each file
beats the fragment-rank prefix inside that file.

Mechanism (single flag, default off, applied where the fit loop accepts candidates —
`fragment_recovery::accept_with_caps` / `select_with_companions`, not in the pack writer):
- **File byte share S**: no file may exceed `S × 24,576 B` of delivered bytes (start `S = 25 %`), which
  bounds the 102-window file from eating the pack — the *census* number, not a borrowed constant.
- **Within-file order**: windows of the same file are ordered by (a) intersects the file's first
  non-blank line, (b) starts inside the first quarter of the entity span, (c) fragment rank; the
  admission loop walks *that* order, and skips a window that would breach the share.
- **No cross-file refill by rank** (E10's error) and **no body coalescing** (E7's): freed bytes are
  simply spent by the next file in the share-respecting walk.
Gates (rule 5 + rule 6): `net(T19) ≥ +5`, `loss(221) ≤ 3`, `gains ≥ losses`, `total ≥ 0`, with CI and MDE
reported; then L2 ≥ 124 **as a required step** (not a formality — E12 taught this).
*Expected:* the file-share cap alone will cost little because gold files are at rank 2; the within-file
density order is the actual bet, and the T19 window-substitution cases (E12's four losses) are its
target. If the arm reproduces E11's null, it is the last local-choice hypothesis and local choice is
closed. *Falsifier:* CI straddling 0 at a dose ≥ 25 % of cases, or L2 < 124.

### Phase C — byte-first fill when the item cap binds (ONE arm; small)
`items_cap_bound` fires in ~3 % of requests (7/240), wasting up to ~14 % of the budget in the worst case
(HR04: 64 items / 20,962 B). Change: when the item cap is reached and ≥ 512 B remain, keep walking the
ranked candidates and admit those that fit the remaining bytes (the byte cap stays the owner; the item
cap becomes a soft target). Gate: non-inferiority (`total ≥ 0`, `loss ≤ 3`) with rule-6 statistics; a
quality gain is not expected and must not be claimed from a sub-MDE move.
*Expected:* +2–5 % delivered bytes on those requests, no measurable quality change.

### Phase D — P5 answer-level + cost harness (owner decision, 1–2 days)
Everything order-shaped is currently unmeasurable: final-list MMR and Gortex-style file diversity are
byte-identical reorderings (verified in `BORROW-CHECK.md`), and the order literature says the effect is
real and large in long contexts but unmeasured in our 6–8k-token regime. P5 is the prerequisite for
Phases D-arm, and for any claim that the RAG "got better" for the product.

### Phase E — retrieval-side hypotheses, only with an L2-first protocol
If Phase B closes local choice, the remaining retrieval ideas (graph expansion from named identifiers,
two-query supplementation) must be judged with the **L2 partition as the primary instrument** from the
start, because two exposed-cohort wins in a row (E1b +19, E12 +15) failed to transfer.

## 4. Explicitly not planned
Depth 200 as a default (non-transferable + 82 % CPU) · another packing rule without a new metric (four
failures) · a per-file *item* cap (E10) · an absolute score threshold or `maxCandidates:100` (both
verified meaningless here: `BORROW-CHECK.md`) · any new model, reranker, LLM pruning, or graph-first
replacement.

## 5. Rollback and hygiene
Every phase is one opt-in flag, default off, on `work/recover-rag-evidence-20261126`, committed then
reverted if not kept (the E7/E9a/E10/E11/E9b pattern), with the patch under `docs/rag/receipts/patches/`.
Disk: freed 4.5 GB this session (stale `target/debug` 3.9 GB, verification clones 0.65 GB) and the census
dumps are now a 145 MB tarball; the 2.4 GB `.tmp/` inside the docs worktree is **past-task work data, not
build output**, and needs an owner decision before deletion.
