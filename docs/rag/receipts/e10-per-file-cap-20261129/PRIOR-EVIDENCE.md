# E10 (`ZVEC_RAG_PER_FILE_CAP`) — prior evidence, measured facts only

Read-only assembly, 2026-11-29. Nothing built, run, or edited outside this file. Numbers are quoted from a
cited doc/receipt, or **`[derived]`** = my recomputation over the existing 240 frozen packs in
`~/.cache/zvec-grep/rag-arch-20261128/e2-window/runs-e5-off/` (no re-run, no gate status).

**Verdict.** A per-file cap / fair-share budget has been measured **twice, both negative**, but on the R4
line (12 C# cases, 25 spans, 822-file corpus), never on the 240-pack cohort, and the code that did it is
absent from the ported engine. The only diversity mechanism alive today (`FILE_DECAY=0.5`) is bypassed on
the pack path and was measured harmful where it applied. `PER_FILE_CAP=2` is therefore a new mechanism —
and a large one: `[derived]` it evicts 13.0 of 40.6 items and 27.3 % of delivered bytes, in 240/240 packs.

## Q1 — Already measured? Yes, on another population; result negative

1. **R4b hybrid round, 11-16 — preregistered P1 FAILED** ("9 → ≥8 selected on the old pool"). Mechanism:
   conditional per-file cap (base 2 spans/file, +2 for distinct declarations) + fair-share byte budget per
   subject `max(max_bytes/3, 8 KiB)` [1 §1; defaults `max_spans_per_file: 2`, `..._extra: 2`,
   `MIN_SUBJECT_BYTES = 8192` in `rag/workflow.rs:116-119`, `:48`]. Measured: **0/4** previously lost gold
   spans recovered; `hybrid_p1` 0.1944 → 0.2778; `r4b` 0.2778 vs `hybrid_baseline` **0.4167** → NO-GO [1 §2,§4].
   Attribution: fair-share "stops one file eating the pack, yet total bytes remain binding"; per-file cap
   "admits a second declaration, but that span then competes for the same scarce bytes" [1 §3].
2. **R4 interactive round, 11-18 — regression.** "Fair-share cap binds a subject's *first* span — regression
   (0.4028/0.2778): some large spans are the gold carriers; capping them deletes evidence" [2 Gate B]. Same
   doc: breadth pass reserving 3 slots = **no-op** ("byte-starved, not slot-starved"); depth pass preferring
   represented files = **no-op** ("pass 0 alone filled all 10 items").
3. **Opposite sign, same line (confound):** oracle over the union pool *under the caps* (per-file ≤4, ≤10
   items, 24 KiB) reaches **19/25 = 0.8472** → "caps are NOT binding … with the right candidates present the
   caps admit all of it" [3 F2]; yet D02's 3 pooled gold spans in one file are blocked by "2+2" [4 Gate 2].
4. **The implemented soft decay was harmful where it applied:** Rust range recall 0.361 → **0.486**, C#
   0.333 → **0.417** with diversity disabled (12 Rust `clap@4201754a` + 12 C# dev cases, top-10 macro at
   limit 50) [5 §3]. "The harmful component is the per-file diversity penalty."
5. **Never measured on the 240 cohort**: no cap row in `EXPERIMENT-LEDGER.md` [6], no receipt naming one; the
   handoff labels E10 "untested; crude proxy" and asks for this restatement [7 §3b,§4.2].

## Q2 — Partly implemented? What would CAP=2 change?

**No hard cap in the current engine.** Grep of `.../zvec-grep-rust-rag-20261126/rust/crates` for
`per_file|fair_share|PER_FILE_CAP` returns only diagnostic examples (`examples/audit_query.rs:76`,
`examples/index_forensics.rs:62`). R4's implementation (`RejectedPerFileCap`, `RejectedSubjectBytes`,
`budget_subject_bytes`) survives only on `origin/work/r4-deep-opt-20261118` (`rag/workflow.rs:356-362`,
`:1551-1562`) and did not survive the port.

| Mechanism | Where | On the pack path? |
|---|---|---|
| Soft decay `FILE_DECAY=0.5`, `1/(1+0.5·count)` | `ranking/mod.rs:18,311-347` | **No.** Zeroed by `ZVEC_RAG_NO_DIVERSITY` **or** `FRAGMENT_FLOW` (`:311-316`); with `FRAGMENT_FLOW=1` the pipeline uses `rank_fragments` (`pipeline.rs:393`) which has no per-file rule (`diversity_factor: 1.0`, `:185`). Frozen harness env sets `FRAGMENT_FLOW=1`. |
| `PATH_FACET_RESERVE` — one reserved candidate whose `(path, source)` is absent, ≤2 KiB | `selection.rs:121`; `fragment_recovery.rs:206,336`, `choose_reserve:712-770` | A **one-slot reserve**, not a limit; off in the frozen env. Measured KEEP offline: held-out C# all-gold **5/8 → 7/8**, no C0 loss [8]. |
| Rank prefix + first-fit-skip (`RANK_ONLY=1`) | `fragment_recovery.rs:461-517,643-662`; ADR 0002 | **This is the pack policy.** No per-file/per-entity accounting at all. |

`[derived]` from `runs-e5-off` (240 packs, current policy): mean 20.5 distinct files, 40.6 items, 24,265 B;
**1.98 items per distinct file**; 4.07 files/pack carry >2 windows. Cap 2 evicts **13.0 items/pack**
(p50 12, max 52) and frees **6,612 B (27.3 %)**, 240/240 packs changed. Dose–response: cap 3 = 8.9 items /
4,346 B (17.9 %); cap 4 = 6.4 / 3,067 B (12.6 %); cap 6 = 3.7 / 1,572 B (6.5 %); cap 8 = 2.3 / 838 B (3.5 %).
The "8 windows on the busiest file" headline [7 §3a] **understates** it: since the mean is already 1.98/file,
the cap bites the tail of many files. Cap 2 is ~1/3 of the pack, not a nudge.
**Refill is not free:** harness runs `--limit 50` (`run_arm.py:45`) and packs hold a median of 40 items, so
≤ ~9 candidates remain to replace 13 evicted. Receipts hold `pack.json` only (no pool trace), so whether
enough distinct files exist past the prefix is **unmeasured** and must be instrumented.

## Q3 — Contradictions / confounds the prereg must carry

1. **Same mechanism, opposite verdicts** (Q1.1 vs Q1.3): "not binding" (oracle, union pool) vs "deletes
   evidence" (greedy, frozen pool). E10 tests greedy eviction on the current prefix, not cap feasibility.
2. **Crude proxy for entity allocation.** A cap changes *how many* windows a file contributes, never
   *which*; the failure it is aimed at (`delivered-but-wrong-span`, 3/11 control cases [7 §3b]) is a
   within-entity choice. A win must be attributed to byte re-allocation, not local choice. Naming collision:
   `17-…md §E10` is a different design ("hybrid as diversity"); the cap is the handoff's E10 [9] vs [7 §3b].
3. **Evicted ≠ refused.** Refused pieces are worthless *because* refusal happens when the pack is already
   full (room at refusal p50 = 7 B; 0/267 clips carried gold) [10 Amdt 2]. Cap evicts the *opposite*
   population (selected items; 2.7 % of delivered bytes are gold). Prior evictions of selected evidence all
   regressed: widest-unit breadth 0.1944/0.0000, fair-share first span 0.4028/0.2778 [11 §7], [2].
4. **Prior no-ops on the same axis:** breadth-first rotation "no change"; 3-slot breadth reserve "no-op
   (byte-starved, not slot-starved)" [11 §7], [2]. E10's only novelty is that it frees *bytes* (6.6 KiB);
   the arm must show those bytes landed on new files.
5. **`PATH_FACET_RESERVE` / path dependence:** the reserve is prepended before fill and keys on
   `(path,source)` absence (`fragment_recovery.rs:718-731`), so a capped file can re-enter through it
   (composition untested); and cap-on-`fragment_flow=0` would stack a hard cap on the soft penalty and is not
   comparable. Keep E11's env (reserve off, `FRAGMENT_FLOW=1`) and pin it [12].
6. **Transfer:** all cap evidence is 12 C# cases / 25 spans / 822-file corpus, one run per arm [1 §2]. ADR
   0003: exposed 240 cannot justify promotion; T19 movement + L2 ≥ 124 + reserve unopened are the gates [13].
7. **Budget precedent:** 32 KiB −2 net (T19 +4/−0), 48 KiB +9 net (T19 +6/−0), assertions/MiB 133.7 → 100.0
   → 67.6 [9 §E8]. Expect the freed 6.6 KiB to be worth few assertions unless the new files are *better*.
8. **Under-fill is a parameter failure, not a negative:** packs are byte-full today (median 24,453 B;
   235/240 ≥ 23,000 B `[derived]`). If the capped pack shrinks, the arm never spent what it freed.

## Q4 — Minimum falsifiable arm; honest negative

Design (mirror E11 so the two stay comparable and unfoldable [12]):
- One knob `ZVEC_RAG_PER_FILE_CAP=<n>` (default off, strict parser `selection.rs:40-…`), at the pack choke
  point only, counting delivered pieces per `relative_path`. Cap **2** preregistered; a gentler dose (cap 4,
  12.6 % of bytes `[derived]`) only if preregistered *before any run*, same binary. No budget change, no
  `--limit` change (50 both arms), no E11/E9b mechanism. Population/harness: 19 T19 + 240 exposed via
  `e2-window/run_arm.py`, 24,576 B / 64 items, frozen base env + `TES=1 ANSWERABILITY_RESERVE=1
  DIRECT_FILE_HEADERS=1`, `--mode direct --refresh off` [12].
- Frozen gates (E11's): `net(19) ≥ +5` **and** `loss(221) ≤ 3`; then `NODRIFT_OK` on the **exact sha256 of
  the arm binary**; then L2 partition `≥ 124`; reserve closed. INERT if packs are byte-identical.
- Instruments (else unreadable): items/bytes delivered both arms; cap refusals (count, bytes, gold-bearing
  via `run_quality.score` span matching); distinct files before/after; **gold-bearing items evicted** vs
  **newly admitted**; post-cap delivered bytes; T19 flips both directions.
- Success is not "more files": pack stays byte-full, evicted gold < newly admitted gold, T19 ≥ +5 with ≤3
  losses on the other 221.

**Honest negative:** the flag fired (240/240 packs differ `[derived]`), the pack stayed byte-full, distinct
files rose, and still `net(19) ≤ 0` or L2 < 124. That closes the per-file/diversity line for this corpus:
*concentration is not the binding constraint here; the rank prefix already carries the gold-bearing windows,
and evicting selected items costs more than resampling gains.* It does **not** falsify E11 and cannot rescue it.
Must not repeat: "breadth-first subject rotation", "widest-unit-per-file breadth pass (0.1944/0.0000)",
"fair-share cap on a subject's first span (0.4028/0.2778)", "fair-share + distinct-declaration cap
(0.2778 vs 0.4167)" [11 §7], [2], [1 §2]. E10 differs only by (i) fragment-level stack, (ii) instrumented
refill of freed bytes, (iii) T19 + L2 gates. Without (ii) it *is* a re-run.

## Coverage status

- **Checked:** `docs/rag/{HANDOFF-20261129-RAG-EVIDENCE.md,17-…,16-…,EXPERIMENT-LEDGER.md,adr/0002,adr/0003}`;
  `receipts/e11-…/E11-PREREG.md`; `receipts/rag-csharp-followup-20261127/{PREREGISTRATION-ARM-C1,REPORT}.md`;
  `receipts/file-facet-discovery-20261126/REPORT.md` (query facets, NO-GO — different mechanism). R4 docs via
  `git show origin/work/r4-deep-opt-20261118` (head `0c9ba7ed`). Code: `…/indexed_search/{ranking/mod.rs,
  ranking/README.md, selection.rs, fragment_recovery.rs, pipeline.rs}` in `zvec-grep-rust-rag-20261126`.
- **Could not verify:** (a) the R4b **prereg document itself** — no `PREREG_D1`, no R4b prereg file on any
  `work/r4-*` branch or in `receipts/`; only the results doc's restatement of the target [1 §1]; (b) whether
  enough *distinct* candidates exist past the prefix to refill a cap-2 pack (no pool traces, `pack.json`
  only); (c) which arm `0.4028` belongs to [2]; (d) `PATH_FACET_RESERVE` × cap composition (never tested);
  (e) `ZVEC_RAG_NO_DIVERSITY` on the 240 cohort (no such receipt).

## Sources

1–4. R4 branch `origin/work/r4-deep-opt-20261118` (head `0c9ba7ed`), `rust/docs/`:
`r4b-hybrid-selection-results-20261116.md` · `r4-interactive-typed-20261118.md` ·
`r4-deep-investigation-20261118.md` · `r4-selection-feasibility-20261118.md` (also `r4-deep-optimization-
20261118.md`, `HANDOFF-20261118-NEXT.md` §7, `rust/crates/zg-engine/src/rag/workflow.rs`).
5. `zvec-grep-rust-rag-20261126/benchmarks/discovery-selection/REPORT.md` §3.
6–13. `docs/rag/`: `EXPERIMENT-LEDGER.md` · `HANDOFF-20261129-RAG-EVIDENCE.md` §3–§4 ·
`17-ENTITY-GRANULARITY-AND-BUDGET-PLAN-20261129.md` · `adr/0002-rank-prefix-selection.md` ·
`adr/0003-no-new-selection-layer.md` · `receipts/e11-entity-alloc-20261129/E11-PREREG.md` ·
`receipts/rag-csharp-followup-20261127/{PREREGISTRATION-ARM-C1.md,REPORT.md}`.
14–17. `.../indexed_search/`: `ranking/mod.rs:18,77-190,311-347` + `ranking/README.md` (no hard per-file cap) ·
`selection.rs:40-210` · `fragment_recovery.rs:461-517,643-662,712-770` · `pipeline.rs:228,393`.
18. `~/.cache/zvec-grep/rag-arch-20261128/e2-window/{run_arm.py:45, runs-e5-off/}`.
