# RAG evidence pipeline — consolidated results (2026-11-29)

Consolidation only: no arm was run and no number is new. Authority: `EXPERIMENT-LEDGER.md` rows → receipts in
`docs/rag/receipts/` → `18-EVIDENCE-CONSOLIDATED-AND-PLAN-20261129.md`, `19-PIPELINE-FIX-PLAN-20261129.md`.
Hits are out of **927 assertions on 240 frozen cases** unless stated; `⚠` = source with no in-repo copy;
`[prior session]` = earlier-round ledger row, kept because the ledger carries it.

## 1. Where the pipeline stands

- **Index plane.** Entity-scoped fragments (4 881 Rust / 15 045 C# entities): windows of ≤**1 894** UTF-16 units (median 271 B / 73 tokens, max 834 tokens, 15 % overlap), embedded as `symbol/scope/signature/doc` prefix + content, mean-pooled by Model2Vec; no pooled fragment exceeds 1 024 tokens.
- **Query plane.** FTS + vector legs (~800 fragments each at `--limit 200`) fused by equal-weight RRF `1/(60+r_fts) + 1/(60+r_vec)`; the fragment-profile selector walks that order; the writer admits an item if it fits and **skips and continues** otherwise.
- **Delivered surface.** 24 576 B / 64 items. Frozen arms: median 24 500 B / 40 items, `items_cap_bound` 7/240; default path: 24 569 B / 34 items, cap bound 0/240.
- **Flag profile.** Every number below except P-fidelity is the *flag* profile: `ZVEC_RAG_` `FRAGMENT_FLOW`, `FRAGMENT_RELEVANCE`, `RANK_RRF_ONLY`, `FRAGMENT_SELECT_RANK_ONLY`, `BUDGET_SELECT`, `BYTE_BUDGET=24576`, `ITEM_BUDGET=64` plus `TARGETED_EVIDENCE`, `ANSWERABILITY_RESERVE`, `DIRECT_FILE_HEADERS`.
- **Product default's measured difference.** With every `ZVEC_RAG_*` removed (resolved `legacy`): **645/927** vs **770/927**, 240/240 packs differ, 36 loss cases vs 1 gain, total **−125**, wall 0.710 vs 1.183 s/case.

## 2. Every experiment, one row each

| id | what changed | verdict | decisive numbers | receipt |
|---|---|---|---|---|
| E1a `[prior session]` | anchored file path for C# (existing code) | DEFECT | `X.cs` compared to bare stems ⇒ unreachable | `receipts/fragment-coordinate-repair-20261126/` |
| E1b `[prior session]` | `file_anchor_stem` | +19 ON EXPOSED, **0 TRANSFER** | +20/−1 on 240; L2 net 0 | `receipts/rag-arch-20261128/REPORT.md` |
| 2a `[prior session]` | `DIRECT_FILE_HEADERS=1` | KEPT AS RESEARCH DEFAULT | header windows for anchored files | `receipts/direct-file-header-v1-20261126/REPORT.md` |
| E2 `[prior session]` | `ZVEC_RAG_ANCHOR_DENSEST` | NEGATIVE (RULE NEVER FIRED) | 0/240 packs changed; reverted | `receipts/rag-arch-20261128/e2-window/` |
| E3 `[prior session]` | `ANCHOR_WINDOW=2048` | +16 ON EXPOSED, **0 TRANSFER** | +16/−0 exposed; L2 net 0 | same dir, `RESULTS-E3.md` |
| E4 `[prior session]` | `ANCHOR_WINDOW=4096` + guard | MIXED, REVERTED | +36/−5; guard variant worse | same dir |
| E5 `[prior session]` | `ZVEC_RAG_DEFINITION_ANCHOR` | NEGATIVE | T19 **0 change**; whole set +14/−10; reverted | `receipts/holdout-l2-20261128/E5-PREREG.md` |
| E6 `[prior session]` | `ZVEC_RAG_SYMBOL_ANCHOR` | NEGATIVE | T19 0; +9/−8; **0 anchors delivered** (identifiers defined in >5 files) | `receipts/e6-symbol-anchor-20261128/RECEIPT.md` |
| E7 | `ZVEC_RAG_ENTITY_UNIT` (whole entity bodies) | **NEGATIVE** | 770 = 770, T19 +0/−0; entity = whole impl/file (10–29 KB) ⇒ 1 061 groups over the 4 KiB cap; `NODRIFT_OK`; reverted | `receipts/e7-entity-unit-20261129/RECEIPT.md` |
| E8 | 32 / 48 KiB budget | NOT ADOPTED (PARTIAL) | 32k: −2 net, T19 +4/−0; 48k: +9 net, T19 +6/−0; assertions/MiB 133.7 → 100.0 → 67.6 | `receipts/e2-window/runs-e8-{32k,48k}` ⚠ |
| P1-6 `[prior session]` | 32 B minimum reserve piece | REVERTED | broke 3 fixtures, gain <500 B | `receipts/rag-arch-20261128/p17-accounting/RESULTS.md` |
| P1-7a `[prior session]` | displacement accounting (sum + overlap credit) | REVERTED | −10 on 4 cases | same |
| P1-7b `[prior session]` | displacement accounting (`max` + clip credit) | REVERTED | −2 | same |
| 2c `[prior session]` | one shared tokeniser (merged `d763b2dd`) | QUALITY-NEUTRAL | packs byte-identical (128 off / 240 on), 773 = 773, 0/240 vectors changed | `receipts/rag-arch-20261128/REPORT.md` |
| L2 `[prior session]` | do exposed gains transfer? (60-case holdout) | NO TRANSFER | base 124/132; stack 120 → **124** after the ambiguity fix; reserve (20 cases) unopened | `receipts/holdout-l2-20261128/` |
| P2-2/P2-3 `[prior session]` | excluded ≠ absent; `format`/`language` on record | VERIFIED, NO FORMAT BREAK | old index opens `compatible v3`, reproduces its pack byte-identically (337 records) | `receipts/p22-verify-20261129/RECEIPT.md` |
| E9c | `FRAGMENT_SELECT_RANK_ONLY=0` (utility selector) | NET −1, NOT ADOPTED *(no capital verdict in ledger)* | 769 vs 770 (+10/−11), T19 +2/−0 ⇒ "the objective, not the switch, is the problem" | `receipts/e2-window/runs-e9c-utility` |
| E9a | `ZVEC_RAG_FIT_BY_CLIP` | **INCONCLUSIVE** BY GATE, **MECHANISM NEGATIVE** | T19 9→11 (+2/−0) from a reserve reshuffle; 267 clips in 174/240 delivered 63 % of refused bytes, **0/267 contained gold**; room at skip p50 7 B, 1.19 % of 80 606 skips ≥384 B | `receipts/e9a-fit-by-clip-20261129/RECEIPT.md` |
| E9b | `ZVEC_RAG_ENTITY_EXCHANGE=1` (2:1 byte-neutral swap) | **DOSE_NULL** BY THRESHOLD, NO-GO | 770 → 758 (total −12); net(T19) 0; 5 losses / 0 gains; 57 exchanges in 51/240 cases vs the frozen 60-case dose floor; CI [−0.104,−0.008], MDE ≈17 | `receipts/e9b-entity-exchange-20261129/RECEIPT.md` |
| E10 | `ZVEC_RAG_PER_FILE_CAP=2` + rank refill | **NO-GO / NEGATIVE** | 770 → **528 (−242, −31 %)**; 75 cases down, 1 up; T19 net +4; cap bound 240/240, bytes kept at 100.28 % ⇒ allocation, not under-fill | `receipts/e10-per-file-cap-20261129/RECEIPT.md` |
| E11 | `ZVEC_RAG_ENTITY_ALLOC` (density swap inside entity) | **NO DETECTABLE EFFECT** | net(T19) 0, loss(221) 1, total −2 (770/768); CI [−0.025,+0.000], MDE ≈5.6, 1 case moved; 84 swaps in 68/240 but **1 221/1 305 eligible swaps refused** by the no-growth invariant | `receipts/e11-entity-alloc-20261129/RECEIPT.md` |
| E12 | `--limit 200` (recall depth, no code change) | **GATE_MISSED_ON_LOSS** | 770 → **800** (+30), net(T19) **+15**, 9 gains/4 losses, `loss 4 > 3`; CI [+0.021,+0.233], MDE 36; L2 **124 → 124** (1 gain +4, 1 loss −4) ⇒ non-transferable, default stays 50; wall 2.28 → 4.53 s contended | `receipts/e12-recall-depth-20261129/RECEIPT.md` |
| E13 / G0 | census of the depth-200 pool (zero arms) | **G0 DONE, D2 NOT AUTHORISED** | pool median 1 468 fragments / **271.5 files** (guard required ≥300 ⇒ fails); gold **file** rank median **2**, ≤100 in 214/239 (89.6 %); busiest file median **102** windows, max 282; 1 error case `H1/HC10` | `receipts/e13-candidate-pruning-20261129/G0-CENSUS.md` |
| E14 | `ZVEC_RAG_WINDOW_COVERAGE=1` (defer ≥80 %-covered windows) | **NEGATIVE** (prereg falsifier fired) | 770 → **766**; net(T19) **0** (needs +5); 0 gains < 1 loss (`v31/H3R10` 5→1, −4); total −4; CI [−0.050,0.000], MDE 11.2; dose **97.5 %** (2 409 deferrals / 234 requests, 78 re-admitted); bytes 99.9 % (not `ARM_INVALID`); reverted `f5a895f3` | `receipts/e14-window-coverage-20261129/RECEIPT.md` |
| E15 | — (never preregistered, never implemented) | **NEVER RUN** | No prereg, receipt, cache directory or ledger row exists for this id (repo + `~/.cache/zvec-grep` searched). The only design on record that was dropped before preregistration is Phase B's earlier "25 % file byte share + within-file density order", replaced by E14 after the loss map — so the arm was skipped, not falsified; that this was E15 is not asserted | none |
| E16 | `legacy_baseline_select` budget break (prereg'd seam) | **INERT** | Cancelled before code: the named function is `#[cfg(test)]`-only and already skip-and-continue, and production `assemble` skips non-fitting snippets too (8 437 admits + **3 563** `snippet_budget_exceeded` gaps; items+gaps = 50 in 240/240). No build, no arm, nothing reverted | `receipts/e16-legacy-budget-20261129/E16-INERT.md` |
| E17 | `ZVEC_RAG_EARLY_STOP=1` (stop on <128 B marginal bytes twice) | **NEGATIVE** | 770 → **764**; net(T19) 0; 2 losses of −4 (`H1/HR16`, `H2/SR15`) vs 2 gains of +1; total −6; median bytes −0.75 % (gate ≥4 %); precision 2.77 → 3.24 %, slivers 2 522 → 1 764; reverted `c7884d4b` | `receipts/e17-early-stop-20261129/RECEIPT.md` |
| E18 | `ZVEC_RAG_EMBED_METADATA=off` (index-time) | **NEGATIVE** | 770 → **748**; net_t19 **0**; **10 losses / 5 gains**; total **−22**; full-span 171 → 170; file presence 228 → 226; cohorts B64 −4, H1 −8, H2 −1, H3 −4, v31 −5; T19 rank gate **not computed** (all decision gates already failed) | `receipts/e18-metadata-lite-20261129/RECEIPT.md` |
| E19 | `ZVEC_RAG_FILE_WINDOW_CAP=8`, after ranking and before the fit walk | **NEGATIVE** (both arms) | `cap8@50` 770 → **733** (13 losses / 2 gains, full-span 161, 45 % packs differ so not inert); `cap8@200` 770 → **773** (total **+3**, `net_t19 +15`, the same five acquisition cases as E12, full-span **176**, candidates **−32.5 %**, wall **1.698 s** vs 4.15 s) but fails the ≥785 threshold. Curve on one binary: d50 **770/171/1.07 s** · d50+cap **733/161/1.08** · d200+cap **773/176/1.70** · d200 **800/183/4.15**. Closed: the cap damages at depth 50 and at depth 200 only buys a middle point that inherits E12's non-transfer | `receipts/e19-file-window-cap-20261129/RECEIPT.md` |
| FIX-1…5 | one size owner · one item cap · skip-not-break fit · per-request diagnostics · durable harness | **KEEPERS** | fmt clean; `zg-engine --lib` **882 pass / 0 fail**; **240/240 packs byte-identical**; **`NODRIFT_OK`** (off 128/128, on 240/240); harness reproduces E12 exactly (800, +15); `items_cap_bound` 7/240 and 8/240 | `receipts/fix-budget-instrumentation-20261129/RECEIPT.md` (`46870624`) |
| P-fidelity | no arm: default profile vs flag profile, same binary | **MEASURED** | 645 vs 770; net_t19 −3; 36 loss / 1 gain; total −125; 240/240 packs differ; full-span 171 → 125; 3 563 gaps vs 0; default@200 670 hits / 130 full-span at +21 % wall | `receipts/profile-baseline-20261129/RECEIPT.md` |
| P-chunking | no arm: is the chunk shape the root cause? | **MEASURED, IDEA REJECTED** | ceiling **1 894** chars (not 3 600); 296/301 spans intersect a dumped fragment; span÷fragment **0.72**; only **0.34 %** (1 span) ≤10 % of its container; container overhead 1 770 B/case = 7.2 % of budget; 0 fragments >1 024 tokens | `receipts/chunk-ceiling-20261129/CEILING.md` |
| P-metadata | no arm: share of the embedded string that is the shared prefix | **MEASURED** | Rust p50 90 vs 306 chars (ratio 0.320; prefix > content in 23.8 % of 5 668 fragments); C# p50 66 vs 43 (ratio **1.517**; 68.7 % of 10 870) | `receipts/metadata-share-20261129/README.md` |
| Loss map | no arm: per-stage attribution of lost gold bytes | **MEASURED** | 57 losing cases at d200 vs 69 at d50; **82 %** of missed gold bytes (64 097/77 763) already in the depth-200 pool; 33/57 losing cases had a gold window at fused rank ≤64 | `receipts/loss-analysis-20261129/LOSS-MAP.md` |
| Pre-pool simulation | no arm: cap k windows/file before selection | **MEASURED** | k = 8: pool −32.9 % (985.5 frags), gold spans 270/301 (89.7 %), 210/240 cases; in-file best gold rank median **1**, p90 7, 91.2 % ≤8; no gold-free trigger (best rule 11 TP / 134 FP; min FP 118 at TP ≥10 vs budget 22) | `receipts/prepool-sim-20261129/SIM.md` |
| Route ablation | no arm: worth of each retrieval leg, offline | **MEASURED** | 239 scored (`H1-HC10` excluded); hits of 923 priced at 24 576 B: FTS **438** · vector **570** · fused **630**; complementarity 0–2 cases, **fusion harm 5**; oracle union of both top-50s 179 vs fused 174 | `~/.cache/zvec-grep/route-ablation-20261129/ABLATION.md` ⚠ |
| Uncovered spans | no arm: are the 17 uncovered spans blind spots? | **MEASURED, 0 BLIND SPOTS** | union over all dumps + full index 17 → 10, BOM correction → **9**; of the 9, 7 are pool-visibility (dump artefacts), 1 BOM offset, 1 window straddle, **0 extraction gaps**; 0.14 % of gold bytes lie outside every entity | `receipts/uncovered-spans-20261129/UNCOVERED.md` |

## 3. What we now know about where evidence is lost

| class (first stage that actually loses gold bytes) | depth 50 | depth 200 |
|---|---|---|
| `c1` file delivered, span partly covered (unhit) | **38** (22) | 33 (19) |
| `c0` file delivered, 0 % of span covered (unhit) | **19** (19) | 13 (13) |
| `b` gold window in pool, gold file never delivered | 3 | **10** |
| `a3` no gold-overlapping window in any top-50 route list | 8 | — |
| `a1` gold file absent from the pool | 1 | 1 |
| `d` all gold bytes delivered (unhit-correction `H3/TC13`) | 171 (1) | 183 (1) |
| losing cases at all | **69** | **57** |

- **The bytes are present, the order is wrong.** In losing cases **82 %** of missed gold bytes (64 097 of 77 763) were already in the depth-200 pool; only 31 793 had been delivered. 33 of 57 losing cases had a gold window at fused rank ≤64, 35 at ≤100, 5 had none anywhere.
- **Corrected framing.** "Gold file rank 2 but gold fragment rank 449" is **T19-only**: the T19 gold-window rank median is **441** (range 38–1 266), while over all 235 cases with gold in the pool the best gold-window rank median is **2** (p75 19, p90 168) and **80 % sit at rank ≤40**. The population is not buried; the hard tail is.
- **Window choice dominates at both depths:** at d200 `c1` is 19 of 44 assertion-losing cases (43 %), `c0` 13 (30 %), `b` 10 (23 %); at d50 `c1` 22 (41 %), `c0` 19 (35 %), `a3` 8 (15 %).
- **`c0` splits two ways at d200:** 4 of 13 had no gold-overlapping window anywhere in the pool (granularity); the other 9 delivered the file and chose wrong (`v31/H3R10`: 12 items of the gold file, 0 gold bytes). `b` file ranks run 38–858, so file admission is not only a ranking problem.
- **Partial coverage is not automatically loss** (14 of 33 `c1` cases at d200 still hit every assertion), and the route ablation adds that 85.1 % of cases have the best gold fragment on both legs — fusion harm happens only where one leg alone retrieved it (5 cases).

## 4. Corrections issued during the session

- **Writer skips non-fitting items; it does not drop a tail** — `0bd13090`; the earlier sentence in `VALIDITY-RECOUNT.md` is wrong, and the 3 563 gaps are refused admits, not truncation.
- **"17 uncovered spans" is 0 real blind spots** — `fe8de69e`; 17 → 10 by union → 9 after BOM correction, all artefacts or benchmark suspects.
- **The chunk ceiling is 1 894, not 3 600** — `4d2d2f40` (correction section in `CEILING.md`); 3 600 is the extractor fallback, and reasoning from it over-estimates headroom ≈2×.
- **449 is T19-only; the T19 median is 441 and the global gold-window median is 2** — `61deb166`; the "file rank 2 vs fragment rank 449" framing is a subset artefact, and E18's mechanism gate was restated as T19-only (441 → ≤349).
- **E16 is INERT, not negative** — `556c4f15`; the prereg's seam is a `#[cfg(test)]` comparator that already has the specified semantics, so nothing was written and nothing reverted.
- Additional errata in the ledger: E12's item medians corrected to 40/39 (`e6c5b358`); E11's absolute totals corrected to off 770 / on 768 (`0d643088`).

## 5. What is measured vs what is assumed

**Measured** (same 240 frozen cases, or same binary and arms): hits 770 / 800 / 748 / 766 / 764 / 645 / 528 / 758; the scorer-free full-span counts 171 / 125 / 130 / 170; per-case loss classes and gold ranks; pool 1 468 fragments / 271.5 files and 102 windows on the busiest file; byte/item medians and both caps; latency 0.710 vs 1.183 s/case on one binary `67e290f8…`; dose counters (2 409 deferrals, 57 exchanges, 267 clips, 84 swaps); 882 lib tests, `NODRIFT_OK`, 240/240 byte identity; chunk geometry (1 894 chars, ratio 0.72, 1 770 B); metadata char shares; the 239-case route-ablation counts; the E19 pre-pool simulation.

**Assumed, estimated, or dropped:** token counts everywhere — the 1 024-token ceiling and "median 73 tokens" rest on 1.85 chars/token, and identifier tokenisation is **UNVERIFIED** (`jieba` not importable); E12's "≈+82 % CPU" is really **wall** 2.28 → 4.53 s on a **contended** host, so the CPU figure is dropped and only the contended wall interval survives; **+736 Rust entities (+15 %)** in the chunk memo is labelled an estimate; the E13 census wall (7.53 s/case) was contaminated by a parallel build + arm and is not a cost measurement; the route ablation's rank-prefix pricing (438/570/630) understates the real selector by ≈200 and is valid only for route-vs-route comparison; CPU share of embedding was never measured.

## 6. Open decisions and their price

**(a) Product default profile.** Needed: keep `legacy`, or ship the flag profile. By: product owner. Price of the measured answer: **+125 hits (645 → 770) for 0.710 → 1.183 s/case** (+66 % wall). Missing input: the delta mixes selector and pool size (305 vs 50 median candidates), so no cost attribution exists; that needs `perf`/RSS capture, not a new arm.

**(b) E19 per-file window cap — MEASURED, NEGATIVE (both arms).** `cap8@50` 770 → 733; `cap8@200` 770 → 773 with candidates −32.5 % and wall 1.698 s (vs 4.15 s at depth 200) but below the ≥785 threshold. Not a lever; see the ledger row.

**(c) One arm on the 5 fusion-harm cases.** Needed: is a fusion rule worth an arm? By: research lead / owner. Price: one arm, but the ceiling is already priced — an oracle union of both top-50s beats fused by 5 cases (179 vs 174), and 3 of the 5 harm cases are fragments the other leg never retrieved (`B64-rust15`, `B64-rust22`: vector absent; `H1-HR02`: FTS absent), so no RRF re-weighting reaches them; only a third route can. Against that, E12's +30 still failed a 4-loss gate.

**(d) P5 answer-level + cost harness before further selection work.** Needed: fund it, or stop making selection claims. By: owner. Price: 1–2 days. Without it, order-shaped changes are byte-identical on the current metric and every "quality" negative rests on assertion coverage alone; with it, either past negatives stand or the metric is in question.

## 7. What is NOT established

- **Answer-level quality.** No judge, no answer harness; coverage is a span-matching proxy and `H3/TC13` is a known benchmark artefact. Nothing here says a model answers better.
- **Transfer of any depth-driven change to the held-out partition.** Only E12 was gated on L2 (124 → 124); the reserve (20 cases) stays closed and rule 3 makes exposed-cohort gains nothing until L2 passes.
- **Whether delivering the gold window would raise hits.** The loss map names a covering candidate per case; no counterfactual arm was run.
- **CPU share of embedding**, and any attribution of the 0.710 → 1.183 s delta to the selector.
- **Whether any of this helps a real user's question.** All but one number is a flag-profile number; the product default is 125 hits behind it.
- Not recoverable from the stored artefacts: span fragmentation (pool absence conflates "never a fragment" with "ranked below 200"), two-file assertions (3 cases, no per-assertion provenance), the depth-50 pool composition, and the fitter's internal refusals outside E7's instrumentation.

**Source conflicts left open.** (1) `19-…md` §2 names E9b as "−12" but §3 names "E9c (−12)"; the ledger's E9c is net **−1** (+10/−11, T19 +2), −12 is E9b's total — §3's label is wrong, §2's statement is right. (2) The T19 gold-window rank median is **449** in the probe/E6/E12/`LOSS-MAP` line and **441** when re-derived from `classes.json`; no receipt rewrites the original 449. (3) The route ablation computes a median fused rank of **4** for the best ≤2 KiB gold fragment over 229 cases, reproducing neither 449 nor 2 — different unit (any overlap, size-classed), left open by its author. (4) `P-chunking`'s 17 blind-spot spans were recorded as a lower bound before `uncovered-spans` reduced them to 0; the ledger carries both, the later is the correction.
