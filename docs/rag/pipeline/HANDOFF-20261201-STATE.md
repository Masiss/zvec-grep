# Handoff — RAG state at 2026-12-01

Read `docs/rag/AGENTS.md` first: it carries the traps (ORT build flag, gold coordinates, the
runner's cache bug, the headroom rule). This file is the resumable state.

> Later decision: [Selector bottleneck audit](SELECTOR-BOTTLENECK-AUDIT-20261201.md) supersedes the
> M2 next-experiment recommendation below for the rank-only profile. The size penalty is unreachable
> in that profile; the audit proposes an offline 1:1 substitution diagnosis, not a product change.

## Where the numbers stand

Frozen binary `5acec01629c756d112e7ab2094c0a921226d27801360385fc8e1b09d25571133`, 240 frozen
cases, 927 assertions, 301 gold spans. Fragment profile + ARM_ENV trio unless stated. **One row is
not on that binary**: the 645 product default was measured on `67e290f8…` (`P-fidelity`,
2026-11-29) and has never been rescored with the frozen scorer.

| configuration | hits / 927 | full spans / 301 | tokens |
|---|---:|---:|---|
| product default (no `ZVEC_RAG_*`) | 645 | not scored with the frozen scorer | 24 KiB, 3 563 budget gaps |
| **fragment profile, depth 50, 24 KiB** (what the ledger has always measured) | **770** | 229 | 24 KiB |
| **fragment profile, depth 200, 24 KiB** | **800** | **240** | **0 extra** |
| depth 50 / 32 KiB | 768 | 229 | 32 KiB |
| **depth 200 / 32 KiB** | **814** | **248** | 32 KiB |
| depth 50 / 48 KiB | 776 | 234 | 48 KiB |
| oracle, gold-first ordering, depth-50 pool, 24 KiB | 835 | 256 | writer/ordering ceiling only |
| oracle, depth-200 pool (O2) | 908 | — | selection ceiling with a bigger pool |
| oracle, gold spans only (O1) | 926 | — | absolute ceiling, not a method |

CPU: depth 50 ≈ 2,3 s/case in the harness; depth 200 ≈ 7,6 s/case (pool 1 268–2 371 fragments
against ~372). Product CLI latency is ≈1,0 s of which 0,45–0,63 s is startup — see
`~/.cache/zvec-grep/latency-probe-20261130/RESULT.md`.

## What is settled

- **Writer/expansion is not the bottleneck**: gold-first ordering through the real writer reaches
  835 at the unchanged 24 KiB (the depth-50 pool). It is not "the" ceiling — depth 200 lifts it to
  908 and gold-spans-only to 926 — so the ordering headroom is +65 and the remaining +138…+156 is
  acquisition, not ordering.
- **Depth works and is free in tokens**: 800 at 24 KiB, replicated on the frozen binary with 0
  integrity errors.
- **BM25 / symbol bonus is closed**: 763 hits (−7), +2 spans, `RELEVANCE_NULL` +
  `REGRESSION_FLAG`.
- **Declarative windows are closed**: a question-identifier sidecar has a ceiling of 6 spans; the
  enclosing-symbol ceiling is **0** usable (≤4 KiB) over the 17 in-pool spans.
- **Dynamic depth is not identifiable**: 14 help / 4 hurt / 222 unchanged, best signal AUROC 0,64
  at permutation p = 0,071 across 20 examined signals.
- **The reserve-gate hypothesis for budget non-monotonicity is refuted** (M1): pinning the gate
  keeps 24 KiB byte-identical but makes 32/48 KiB worse (766/766).
- **The fragment profile's CPU cost is +0,40 s wall / +0,30 s user** over the default on one query
  (0,85 → 1,20 s), i.e. +41 % of a base that is mostly startup the two configurations share. It is
  not a "+40 % product regression", and it is not "+0,35 s" either.

## What is open

1. **Budget monotonicity.** A bigger budget currently loses evidence: 160/240 cases drop items
   going 24 → 32 KiB. M1 closed the reserve-gate explanation. The surviving suspect is
   `fragment_recovery.rs:564` — `baseline_select` normalises the size penalty by `byte_budget`, so
   a bigger cap re-solves the baseline. **Next experiment**: replace `byte_budget` there with a
   fixed 24 KiB reference. Acceptance is mechanical: at 24 KiB the 240 `pack_sha256` must stay
   identical, and at 32/48 KiB the pack must become a superset. ~2 min build (with
   `ORT_DYLIB_PATH`), ~10 min for three arms. No prereg yet — write one first.
2. **Accuracy at fixed 24 KiB.** The oracle's +65 hits are still unreached. Requires a better
   selection policy (marginal-coverage packing), not more data. Untested.
3. **Transfer.** Nothing generalises yet. Two of the three transfer measurements were unusable:
   the L2 gate (124/132 = 93,9 %, saturated) and the 60-case holdout (57/60, saturated). The third,
   `l2-h1b` (oracle override, dose 15/15, 11 066 B recovered), is **not** saturated — it is
   `ARM_INVALID` for a different reason: its denominator came from the invalid entity-range
   classifier. Any accuracy claim needs a headroom-selected, frozen test partition.
4. **Answer-level accuracy.** The P5 prereg exists and is now internally consistent: at 216 units
   an unqualified pass is a ≈2:1 bet (67 %). Power is reachable only by buying units, and the corpus
   does own them — the **198 unused dev cases give 396 units ⇒ 86,8 % power** — but that partition's
   wording was tuned, so the prereg calls it biased. Decide: accept 67 % on the unbiased 216, or 87 %
   on the biased 396.
5. **Product decision, not a measurement**: ship `--limit 200` (free in tokens), and whether to
   ship the fragment profile at all (645 → 770 for **+0,40 s wall / +0,30 s user**, on a base where ≈0,63 s is startup both configurations pay).

## Working tree

- repo `/home/masis/src/zvec-grep`: uncommitted docs work (ledger, receipts, this handoff,
  `AGENTS.md`). No source change from this session.
- engine worktree also carries **pre-existing** unrelated storage edits (`storage/mod.rs`,
  `storage/zvec.rs`, dated 2026-11-27) — do not reset them, and do not describe the tree as clean.
- engine worktree `/home/masis/src/zvec-grep-rust-rag-20261126` @ `c5051e38`: the M1 patch was
  restored; `answerability.rs` sha256 `ccd0fec7…` matches the pre-patch copy in
  `~/.cache/zvec-grep/m1-20261201/`. Variant binary `12078e6a…` remains in
  `~/.cache/zvec-grep/m1-target-20261201/` (safe to delete once the next experiment is built).

## Artifacts

| what | where |
|---|---|
| depth 200 + budget variants | `docs/rag/receipts/d200-rerun-20261130/RECEIPT.md` (`024414c6…`) |
| M1 refutation | `docs/rag/receipts/m1-reserve-gate-20261201/` (`bb5b7a54…` prereg, **`e1294e02…`** receipt — the earlier `860acbc9…` was a pre-edit hash) |
| P5 design | `docs/rag/receipts/p5-answer-level-20261130/PREREG.md` (`f95d9ae3…`) |
| P5 rubric v2 (grades, split, scripts) | `docs/rag/receipts/p5-rubric-v2-20261130/` |
| oracle ceilings O1/O2 (926 / 908) | `docs/rag/receipts/oracle-ceiling-20261129/ORACLE.md` |
| relevance branch | `docs/rag/receipts/relevance-branch-20261130/` |
| holdout addendum | `docs/rag/receipts/holdout-aplus-20261130/HOLD-ADDENDUM.md` (`e4ec16e5…`) |
| depth-dynamic, latency probe | `docs/rag/receipts/{depth-dynamic,latency-probe}-20261130/RESULT.md` |
| audit trail (5 passes) | `docs/rag/receipts/audit-20261130/` |
| raw runs | `~/.cache/zvec-grep/{d200-profile,d200-byte32,byte32,byte48,m1-24k,m1-32k,m1-48k}-2026*/compact/` |
| scoring helpers | `~/.cache/zvec-grep/variants-20261130/{score_compact,tiers,check_invariance,run_variant}.py` |
