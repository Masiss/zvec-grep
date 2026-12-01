# 19 — Pipeline fix plan, after the L2 transfer check (2026-11-29)

> **2026-12-01 note.** This plan's statements that depth 200 is "non-transferable" predate the
> discovery that the L2 gate partition has only **8 assertions of headroom** (control 124/132).
> The transfer claim is **unverified**, not established — see the amended E12 row in
> `EXPERIMENT-LEDGER.md` and `docs/rag/AGENTS.md` §4. Read "non-transferable"
> below as "not demonstrated on a saturated instrument".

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

### Phase A — finish the fix lane's tail (no behaviour change) — DONE
1. Make `rust/scripts/rag-arm.py` the only runner in the docs and the receipts (the frozen cache runner
   stays as a historical reference; new arms cite the harness).
2. Record in `18-…md` §1 that the items-cap waste is now measured per request (`items_cap_bound`
   7/240 default, 8/240 at depth 200) and belongs to Phase C.
3. Mirror the L2 exploratory result as an E12 addendum + ledger note "non-transferable".
*Expected:* no delivered byte changes; the next arm starts from a clean, instrumented baseline.

### Phase B — window choice inside a delivered file (ONE arm; prereg frozen as E14)

**Rewritten after the loss map** (`receipts/loss-analysis-20261129/LOSS-MAP.md`, 240 cases, validated
against the frozen numbers). The earlier design here was a 25 % file byte share plus a within-file density
order; the measurement says the failure is not "one file eats the pack" but "the pack spends its bytes on
**overlapping windows of the same file**", so the cap is dropped and only the admission order changes.

Per-case loss classes (first stage that actually loses gold bytes):

| class | depth 50 | depth 200 |
|---|---|---|
| `c1` file delivered, span only partly covered | **38 (22 lose assertions)** | 33 (19) |
| `c0` file delivered, 0 % of span covered | **19 (19)** | 13 (13) |
| `b` gold file never delivered | 3 | 10 |
| `a3`/`a1` retrieval | 9 | 1 |
| `d` all gold bytes delivered | 171 | 183 |

82 % of the missed gold bytes (64,097 of 77,763 B) were already in the depth-200 pool and 33 of the 57
losing cases had a gold window at fused rank ≤ 64 — the bytes are present, the order is wrong. E12's +30
was `c0→d` (28) + `c1→d` (8): the same class bought with a wider pool, which is why it did not transfer.

**Mechanism (single flag `ZVEC_RAG_WINDOW_COVERAGE`, default off, in the fit loop only):** a candidate whose
byte range is **≥ 80 % covered** by an already-delivered window of the same file is **deferred**; deferred
candidates are admitted after the ranked walk only if byte/item budget remains. No per-file cap, no
cross-file refill by rank, no density swap, no clipping, no ranker, no coalescing — i.e. none of E10/E11/E9a/E7.

Gates (rule 5 + rule 6): `net(T19) ≥ +5`, `loss(221) ≤ 3`, `gains ≥ losses`, `total ≥ 0`, with CI and MDE
reported; `DOSE_NULL` if fewer than 60 requests defer anything; `ARM_INVALID` if median delivered bytes fall
below 99 % of the off arm; then **L2 ≥ 124 as a required step**, reserve closed.
*Expected:* +4…+12 T19 with a handful of losses, because the target class is 57 of the 69 losing cases and
the dose (39 candidate windows on the busiest file, median) is real. *Falsifier:* `net(19) ≤ 0` at a
deferral rate above 25 % ⇒ overlapping windows are not what the budget is spent on, and local choice is
closed for good.

**Result (E14, `860bb892`): NEGATIVE, and the falsifier fired.** 770 → 766, `net(T19) 0`, gains 0 < losses 1
(`v31/H3R10` 5→1, −4), `total −4`, dose **97.5 %** (2 409 deferrals over 234/240 requests), 140/240 packs differ.
So the budget is not spent on overlap a deferral rule can reclaim. With E11 (0), E9b (−12) and E9c (−1) this closes **local
window choice inside a delivered file** as a lever: three different signals (density, overlap-utility,
overlap-admission) all fail to move assertions. **Phase B is closed negative; C and the default-vs-profile
measurement are next.**

### Phase C — byte-first fill / early stop (ONE arm; prereg frozen as E17) — **CLOSED NEGATIVE**

`ZVEC_RAG_EARLY_STOP` (stop admitting when the clip-surviving bytes of two consecutive candidates fall below
128 B) was measured on the 240 frozen cases: 770 → **764** hits, **two cases lose −4 each** while two gain +1,
median delivered bytes only −0.75 % (the gate required ≥ 4 %), `net_t19` 0, full-span 171 → 170, **precision
2.77 % → 3.24 %** (+17 % relative), slivers 2 522 → 1 764. Reverted (`bcfffbce` → `c7884d4b`), receipt
`docs/rag/receipts/e17-early-stop-20261129/`.

What it taught, which outlives the arm: the pack's last bytes are **low-precision but not dead** — in `H1/HR16`
and `H2/SR15` the tail holds all the hits, so no tail-trimming rule can be safe, and "7 B free at p50" is a
*consequence* of admitting everything that fits, not a defect to fix. Any future efficiency rule must be
per-case adaptive (it may only trim where the pack is already fully covering), which this arm did not attempt.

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
