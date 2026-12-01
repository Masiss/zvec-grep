# Handoff — end of session, 2026-12-01

Read `docs/rag/AGENTS.md` first (engine build flag, gold coordinates, runner cache bug, headroom rule).
This file is the close-out of 2026-12-01: what is measured, what is closed, what is open, and the one
action that is authorised next. It supersedes no earlier receipt; where a number here disagrees with a
receipt, the receipt wins and the disagreement is named as an open question (§3).

Everything below is either a receipt path, a commit, or a file in this repo. Nothing is from memory.
Unmeasured items are marked **UNKNOWN**, not guessed.

## 1. Verified state — measured, with receipts

Corpus unless stated: the frozen 240-case set, 301 gold spans, 212 667 gold B, depth 50, 24 KiB / 64 items,
fragment profile + the L3 arm trio. Source of the base table: `PIPELINE-LOSS-STATE.md` §1 (trace
`e0ad727c…`, gold `5506e5df…`) and its §9 correction (commit `6cf0ff60`).

| quantity | value | source |
|---|---:|---|
| gold inside owners the pipeline already loaded | **196 255 B (92,3 %)**, 198/240 owner-complete | `PIPELINE-LOSS-STATE.md` §1; `receipts/behavior-query-20261201/RESULT.md` §1 |
| gold delivered in packs | **161 751 B (76,1 %)**, 171/240 complete | `PIPELINE-LOSS-STATE.md` §1 |
| oracle: perfect choice among **loaded** owners, whole owners, 24 KiB | 194 684 (91,5 %), **173** complete | `PIPELINE-LOSS-STATE.md` §9 correction (commit `6cf0ff60`) |
| oracle: perfect choice among **all index** owners, 24 KiB / 64 KiB | 210 866 (99,2 %) / 211 051, **203 / 228** complete | same |
| cases owner-complete but not pack-complete | **27** (= 198 − 171) | arithmetic on the two rows above |
| gold in owners no case loaded | **16 412 B** (= 212 667 − 196 255) | `receipts/owner-nomination-20261201/RESULT.md` |
| loss bands (selector / slice / recall) | 22 582 / 14 447 / 13 887 B | `PIPELINE-LOSS-STATE.md` §1 |

Today's mechanism measurements (all on the 240 set unless the row says pilot):

| experiment | numbers | receipt |
|---|---|---|
| member completion, 512 B | 161 751 → 163 941 B (**+2 190**), 171 → **173** complete, 5 gained / 3 lost, items 9 756 → 8 858 | `receipts/member-complete-20261201/RESULT.md` |
| member completion, 1 024 / 2 048 B | 164 196 (+2 445) / 163 249 (+1 498), both **169** complete | same (dose-response table) |
| declaration gate (≤ 8 KiB entity) on 240 | 161 751 → 164 416 (**+2 665**), 171 → **170**; placebo 126 384 B / 107 complete | `receipts/behavior-query-20261201/RESULT.md` §2 |
| owner nomination (best hit per owner) | 154 152 B (**−7 599**), 171 → **164**; owner gold **identical** 196 255 / 198 | `receipts/owner-nomination-20261201/RESULT.md` |
| behaviour-query rewrite (vector only) | 195 517 B, 198 → **186** owner-complete; `on` and `placebo` **byte-identical** | `receipts/behavior-query-20261201/RESULT.md` §1 |
| behaviour cards, index-side | **`bag_null` = `card` exactly**, Rust 31/40/49, C# 42/61/83; `card_noid` collapses (31→15, 42→5) | `receipts/card-20261201/RESULT.md` |
| identifier lane (off vs on) | 4/4 definition-site tasks both arms; 7 of 8 packs identical; lane reverted | `receipts/dogfood-20261201/RESULT.md` |
| cross-encoder rerank, 60 candidates | 6/22 complete = RRF, 96 358 → 94 407 B; placebo 3/22; 13,5 ms/pair, 116 MiB | `receipts/declaration-unit-20261201/CROSS-ENCODER-RESULT-20261201.md` |
| declaration-unit pilot (C# product / zed) | 200 911 → 207 260 B (`G_lost` 0); 107 818 → 114 105 B; placebo below control | `receipts/declaration-unit-20261201/DECISION-20261201.md` |
| dogfood pilot, 8 tasks, ripgrep | **6/8 lenient**, **2/8 strict** cap-off, **4/8 strict** at a 15 % prose cap | `receipts/dogfood-20261201/RESULT.md`; commits `0c8a104c`, `9def5371` |

Dogfood pilot conditions, so the numbers are not over-read: fresh repo (`BurntSushi/ripgrep`, 173 files,
5 453 entities), one query per task, packs 24,0–24,6 KiB, four blind readers, one extra read allowed,
reader scoring by an LLM, n = 8, one repository.

Verified defect, still open in `--fts` mode: the index tokenizer splits some identifiers in the **document**
but not in the **query**, so `--fts "MemoryMap"` returns **0** results while `--fts "MmapChoice"` returns 16
and `--fts "memory map"` returns 16 (`receipts/dogfood-20261201/RESULT.md`). The hybrid pipeline is
unaffected because the vector route finds the definition when the question names the symbol; the
`--fts`-only mode is not.

## 2. Closed — do not retry

| lever | what was measured | evidence |
|---|---|---|
| cross-encoder rerank (60 candidates) | ties RRF on complete cases (6/22), −2 KB gold, 13,5 ms/pair, 116 MiB; earlier 255 ms/pair was four concurrent processes | `receipts/declaration-unit-20261201/CROSS-ENCODER-RESULT-20261201.md`; `DECISION-20261201.md` |
| budget 32 KiB / 48 KiB | 768 (−2) / 779 (+9) assertions; 67,6 assertions/MiB; M1 pinning the reserve gate makes both **766** | `EXPERIMENT-LEDGER.md` E8 + M1-reserve-gate; `receipts/m1-reserve-gate-20261201/RECEIPT.md` (`e1294e02…`) |
| BM25 + symbol bonus | 763 vs 770 hits, below MDE 11,2; prereg adoptability rule makes it harmful | `EXPERIMENT-LEDGER.md` P-relevance-branch |
| declared windows (question-identifier sidecar) | ceiling **6 spans** (1 under the frozen rule) vs prereg ≥ 8 | `PIPELINE-LOSS-STATE.md` §6; `receipts/e1-declaration-windows-20261130/NOT-RUN.md` |
| enclosing symbol | ≤ 4 KiB: **0** nearest symbol, **1** ancestor container | `PIPELINE-LOSS-STATE.md` §6 |
| depth 200 as default | 800 hits / 240 spans, 0 extra tokens, but no L2 transfer and `GATE_MISSED_ON_LOSS` | `EXPERIMENT-LEDGER.md` E12; `receipts/d200-rerun-20261130/RECEIPT.md` |
| name/symbol lookup as a recall lever | **0 of 13 887 B** of the recall band has a lexical handle in the question; median question↔span token overlap 11 % | `docs/rag/FIVE-MECHANISMS-BRIEF-20261201.md`; `REVIEW-BRIEF-2-20261201.md` (no dedicated receipt) |
| blind widening of every window | 512 B: +2 190 B but only 171 → 173; 1 024 / 2 048 B: **169**; entity-size gate ≥ 8 KiB: **170** | `receipts/member-complete-20261201/RESULT.md`; size-gate figure only in `FIVE-MECHANISMS-BRIEF-20261201.md` (**no artifact retained**) |
| owner nomination | −7 599 B, 171 → 164, owner coverage byte-identical | `receipts/owner-nomination-20261201/RESULT.md` |
| behaviour-query rewrite | 198 → 186 owner-complete; `on` ≡ `placebo` byte-for-byte (mean-pooled embedding) | `receipts/behavior-query-20261201/RESULT.md` |
| behaviour cards | shuffled-token null ties the treatment at every k; identifiers are the whole signal | `receipts/card-20261201/RESULT.md` |
| identifier lane | no coverage gain, 7/8 packs identical, reverted; FTS tokenizer defect stays | `receipts/dogfood-20261201/RESULT.md` |
| prose cap | **measured at n = 8 only — not closed.** 42 % → 18 % prose (83 046 → 34 366 B); strict 2/8 → 4/8; lenient unchanged 6/8; D7/D8 regress | `receipts/dogfood-20261201/RESULT.md` |

Also settled earlier and unchanged by today: writer/expansion is not the bottleneck (gold-first order →
835 / 256 spans at 24 KiB); dynamic depth is `NOT_IDENTIFIABLE`; the A+ holdout is
`INCONCLUSIVE_BY_DESIGN`; L2 is spent. Sources: `docs/rag/pipeline/HANDOFF-20261201-STATE.md` (the morning handoff).

## 3. Open, with the evidence that keeps it open

1. **Prose-cap decision.** Strict first-pack success 2/8 → 4/8 is a real mechanism change at n = 8: one
   repository, one reader per pack, LLM scoring, and two tasks (D7, D8) regressed because the cap evicted
   prose-adjacent items that carried the answer. The lenient metric (6/8 → 6/8) hides both the gain and the
   loss. Source: `receipts/dogfood-20261201/RESULT.md`; commit `9def5371`.
2. **Delivery-unit problem, 27 cases.** 198 owner-complete vs 171 pack-complete; perfect choice among the
   owners already loaded buys only +2 answers (173), so re-ordering the same material cannot close it.
   The two named failures in the pilot (paths are inside the pilot checkout
   `~/.cache/zvec-grep/dogfood-20261201/repo`): `impl Flag for Files` (`crates/core/flags/defs.rs:2137`,
   gold lines covered **0/3** even with the cap) and `default_thread_count`
   (`crates/core/flags/hiargs.rs:1367`, D2 INSUFFICIENT, one follow-up read needed). The heuristic *body* in `hiargs.rs` did improve 7/29 → 21/29
   under the cap, i.e. the cap fixed the prose contest, not the unit boundary.
   Sources: `receipts/dogfood-20261201/RESULT.md`; `PIPELINE-LOSS-STATE.md` §9/§10.
3. **Owner reach, 16 412 B.** Gold sits in owners no case loaded; the all-owner oracle converts 171 → 203
   complete, so this is the only band worth ~30 answers — but it is *reach*, not a method (the oracle knows
   the gold and may load owners another case loaded). Candidate generation, item-cap feasibility and
   fragment offering are still unproven: `PIPELINE-LOSS-STATE.md` §9 correction.
4. **Arithmetic that does not reconcile (§10 open question).** 16 412 B (§3 above) vs the §9 correction's
   "16 182 B in owners the case never loaded" plus its 1 801 B index-gap residue = 17 983 B > 16 412 B; and
   210 866 − 196 255 = 14 611 B, not 16 182 B. Do not cite either §9 figure until it is re-derived.
5. **`--fts` tokenizer defect.** Real and unfixed in the FTS-only mode; a narrow query-side expansion was
   judged sufficient but is not implemented. `receipts/dogfood-20261201/RESULT.md`.
6. **Transfer.** No claim today transfers. The 240 cases are exposed; the pilot's stratum "c" (no loaded
   entity from the gold path) is empty in all 93 pilot cases, so the pilot cannot test acquisition at all;
   L2 is exhausted (`INCONCLUSIVE_BY_DESIGN`). Sources: `receipts/declaration-unit-20261201/REVIEW-GPT62SOL-20261201.md`,
   `REVIEW-BRIEF-2-20261201.md`, `receipts/holdout-aplus-20261130/HOLD-ADDENDUM.md`.
7. **Reproducibility gap.** The behaviour-query dumps were deleted in a disk cleanup (1,7 GB), so
   `on`/`placebo` owner-coverage numbers are analysis output only and are not re-derivable without a re-run
   (`receipts/behavior-query-20261201/RESULT.md`). The entity-size-gate arm (170 complete) has **no**
   retained artifact — UNKNOWN beyond the one brief line.

## 4. Branch / worktree / commit state

| item | state |
|---|---|
| `main` (this repo) | `b1df8e94` (`9def5371` is the last RAG doc commit), **87 commits ahead of `origin/main`, not pushed**. HEAD moved once during close-out (concurrent `chore(research)` commit); pin the SHA, not the branch tip |
| tracked changes uncommitted | 15 files, +224 / −37: 10 files under `docs/rag` (two plans, `LOOP-PROTOCOL.md`, `LOOP-STATE.md`, six receipts) + `AGENTS.md` + the two files this close-out edits (`EXPERIMENT-LEDGER.md`, `PIPELINE-LOSS-STATE.md`), plus the pre-existing 2026-11-27 `rust/crates/zg-engine/src/storage/{mod,zvec}.rs` edits — do not reset, do not call the tree clean |
| untracked | 49 entries: `HANDOFF-20261201-EOD.md`, today's briefs, `UPSTREAM-AUDIT-20261201.md`, and the `docs/rag/receipts/*-20261201/` directories |
| worktrees | **4** (the repo rule allows 2): `zvec-grep` (main); `zvec-grep-owner-nom-20261201` @ `85472fc2`; `zvec-grep-rust-rag-20261126` @ `1ec11a39` (branch `work/recover-rag-evidence-20261126`); `zvec-grep-upstream-audit-20261201` @ `587240d3` (detached) |
| owner-nomination worktree | receipt names branch `work/owner-nominal-20261201`, but the worktree is checked out on `work/behavior-card-20261201`; both refs point at `85472fc2`. **Dirty**: +116 uncommitted lines of the identifier lane in `pipeline.rs` |
| identifier-lane claim | the receipt says "reverted; the code is not kept", yet that uncommitted diff is still in the worktree. Either commit it under a clearly-labelled experiment branch or discard it — today's state is neither |
| upstream audit | detached `587240d3` on `work/upstream-audit-candidate-20261201`; `UPSTREAM-AUDIT-20261201.md` untracked in this repo |

## 5. Disk state

| path | value (re-read at close-out) |
|---|---|
| `/` (`/dev/mapper/cryptroot`) | 436 G used of 460 G — **23 G free, 96 %** |
| `/tmp` | 2,0 G of 7,7 G |
| `~/.cache/zvec-grep` | **17 G** total (21 G earlier in the session) |
| today's run dirs | `cross-encoder-20261201` 220 M, `card-20261201` 206 M, `member-complete-20261201` 71 M, `dogfood-20261201` 44 M, `owner-nom-20261201` 22 M, `behavior-query-20261201` 19 M, `declaration-runner-20261201` 16 M |

Both the filesystem and the cache moved during close-out: an owner-approved `chore(research)` commit (`b1df8e94`)
dropped a 2,2 GB result set and the cache fell from 21 G to 17 G. Treat these numbers as a snapshot, not a state to reason against.

The 1,7 GB behaviour-query dump deletion (§3.7) happened earlier under the same pressure. Before the next
run, record hashes and then prune task-scoped targets; nothing shared may be deleted. `~/.cache/zvec-grep/m1-20261201/`
and `m1-target-20261201/` (variant binary `12078e6a…`) are noted as safe to delete in `HANDOFF-20261201-STATE.md`.

## 6. The one next authorised action

**Replicate the prose cap on a second repository with the strict column.** Same 8 ripgrep tasks, unchanged
packs and flags (binary `~/.cache/zvec-grep/bin-keep-20261201/zg-doccap-5cdbbbb2`, `ZVEC_RAG_DOC_CAP_PCT`
0 vs 15, driver `~/.cache/zvec-grep/dogfood-20261201/pilot.py`), plus a second repository and
`IMPLEMENTATION_IN_PACK` scored for every task; then either a question-type condition or a smaller cap
(25–30 %) judged on the strict column only. Stop rule: if strict success does not exceed the cap-off arm on
the second repository, revert the constant and leave the cap unshipped. Source of the action and of the
stop rule: `receipts/dogfood-20261201/RESULT.md`, last paragraph; commit `9def5371`.

Nothing else is authorised today. Opening a new confirmatory corpus, the D5 follow-up-read prototype,
`--limit 200` as a product knob, and any index change all require an explicit owner decision
(`receipts/declaration-unit-20261201/DECISION-20261201.md`).
