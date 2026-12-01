# 18 — Consolidated RAG evidence and the next plan (2026-11-29)

This page exists so that no later decision has to be reconstructed from a session transcript. It has two
halves: **what is established, with a source for each claim**, and **the plan, with the number each step
must produce to be believed**. Numbers measured by us are the only ones allowed to become gates; every
external number is labelled as theirs.

Provenance hierarchy used here (highest first): our receipt under `docs/rag/receipts/` → pinned external
source at a named commit → paper with a stable ID → this page. Where they disagree, the higher layer wins
and the disagreement is recorded in §5.

## 1. What we measured ourselves

| # | what | result | source |
|---|---|---|---|
| 1 | Selected set saturates at the head: 24 KiB / 64 items, median 40 items, 19 distinct files, 8 windows on the busiest file (max 43), mean window 613 B, gold at pool rank 38–1266 (median 449), 2.7 % of delivered bytes are gold, p50 7 B of room when a piece is refused | the pack is room-bound and precision-poor | `docs/rag/pipeline/HANDOFF-20261129-RAG-EVIDENCE.md` §2–3; `docs/rag/16-…md` |
| 2 | E8 budget: 24 KiB **770**, 32 KiB 768, 48 KiB 779 hits; T19 +4/+6 with 0 losses; assertions/MiB 133.7 → 100.0 → 67.6 | budget binds for the hard class, marginal bytes inefficient ⇒ 24 KiB stays (ADR 0001) | `receipts/e2-window-cache-only/runs-e8-*` |
| 3 | E11 (1:1 byte-neutral density swap inside an entity) | 0 hits on T19; total −2, 1 case moved; Δ −0.008/case, CI [−0.025, +0.000], σ 0.13, MDE 5.6 ⇒ **no detectable effect**; 93.5 % of eligible swaps refused by the no-growth guard | `receipts/e11-entity-alloc-20261129/RECEIPT.md` |
| 4 | E10 (per-file cap 2 + rank-order refill, constant bytes) | 770 → 528 (**−31 %**), 75 cases down, 53 lost any hit, CI [−1.233, −0.792], σ 1.71, MDE 74, effect 3.3× MDE ⇒ **decisively negative**; cap bound 240/240, median bytes 24,569 (100.28 %) so **not** under-fill | `receipts/e10-per-file-cap-20261129/RECEIPT.md` |
| 5 | E9b (2:1 intra-entity exchange) | net(T19) 0, total 770 → 758, 5 cases down, CI [−0.104, −0.008], σ 0.39, MDE 17 ⇒ real but **sub-MDE** regression; 57 exchanges in 51/240 cases = 21.25 %, below the frozen 60-case dose floor | `receipts/e9b-entity-exchange-20261129/RECEIPT.md` |
| 6 | Statistical re-read of 3–5 | gate "+5 total" is arm-dependent: correct at σ≈0.13, blind at σ≈1.7 | `receipts/statistics-20261129.md` |
| 7 | Candidate pool: depth 50 → 334–383 fragments; depth 200 → 1,367–2,761; delivered 23–64 ⇒ **97–98 % discarded**; `truncated=true` at both depths | pool is not the scarce resource; the ordering is | `/tmp` probe + §3 of `receipts/e13-candidate-pruning-20261129/RESEARCH.md` |
| 8 | Depth 50 → 200 changes 17/18 packs, ≤ 24,576 B delivered, wall/case 2.28 → 4.15 s | deeper list changes delivery at zero token cost, +82 % CPU | `/tmp/depth-probe` + E12 prereg `11112f29…` |
| 9 | E12 (depth 200, same 24 KiB) | 770 → **800** (+30), **net(T19) +15** (5 cases 0→full, 0 T19 loss), other 221 **9 gains / 4 losses**, CI [+0.021, +0.233], σ 0.84, MDE 36 ⇒ **direction positive, total just under MDE**; `loss 4 > 3` ⇒ **GATE_MISSED_ON_LOSS**, not POSITIVE; ≈ +82 % CPU, 0 extra tokens; the 4 losses keep the gold file and change only its window | `receipts/e12-recall-depth-20261129/RECEIPT.md` |
| 10 | The 64-item cap binds before the byte cap in some cases (HR04: 64 items / 20,962 B, 14 % of the budget unused) | a real, cheap-to-fix waste | probe 2026-11-29; `receipts/e12-…` instrumentation |

## 2. Code corrections established today (the diagram review)

Full list with `file:line` in `docs/rag/pipeline/diagrams/README-20261129.md`. The ones that change reasoning:

1. **The 24 KiB is enforced by `SelectionPolicy`, not by `apply_request_budget`** — transports construct
   `ContextOptions{budget: None}` (`api/context.rs:183`), so the "single choke point" is a contract, not the
   live path (`selection.rs:10-11`; the writer only re-checks).
2. **64 items is the selector's cap**; the writer falls back to 10 (`context.rs:1064`, `:894`).
3. **Only `BudgetCursor` breaks**; the selectors (`rag_budget_select`, `coverage_budget_select`,
   `accept_with_caps`) **skip and continue** — so "rank prefix" is true only after the cursor.
4. Under `RANK_RRF_ONLY`, `rank_fragments` computes `rrf + 0.02*coverage` and forces the symbol/definition
   bonus to 0 (`ranking/mod.rs:96-140`); the normalised FTS and vector legs are computed and **unused**.
   The *selector's* coverage is additionally zeroed by `FRAGMENT_SELECT_RANK_ONLY`.
5. Default model is `potion-code-16m-v2` at **256-d**; `CURRENT_INDEX_VERSION = 3` is a constant, not a
   manifest string; WAL belongs to the SQLite code-graph store, not to the RAG store.

## 3. What the nine reference projects do between retrieval and context, and what transfers

Condensed from `receipts/e13-candidate-pruning-20261129/RESEARCH.md` (shallow clone, HEAD SHA recorded per
project; clones were deleted after reading, so re-verification means re-cloning that SHA).

| project (SHA) | stage in their code | signal / limit | transfers to us? |
|---|---|---|---|
| Sweet Search `13b0df8` | `applyMMR` λ=0.9; `maxCandidates:100`, `minRelevance` **relative to top**; `computeAdaptiveK` kMin 3 kMax 20; **top-1 pin** | score gap elbow + file/type weights; with the pin recall@5 0.311→0.328 is *comment-only* and unconfirmed (n and provenance contradict each other in their tree — see BORROW-CHECK *unconfirmed*) | **yes, two ideas**: relative-not-absolute threshold; pin the head when widening |
| Gortex `25b4fd3` | `applyFileDiversity` (xQuAD-lite) | 2 rows/file, +3 positions per extra row, **concept queries only**, identifier/path exempt | partly — a file-diversity rule must exempt identifier/path queries or it will collide with E10's failure |
| Kensaku `9619248` | semantic-only admission | `(limit/10).clamp(1,5)` above floor 0.28–0.35, lexical tier merged regardless | signal shape only; our ranks are RRF-normalised, not cosine |
| RAGFlow `70ed4c9` | rerank pool | `rerank_candidates_count 64`, threshold on the **normalised** fused score, knn_top_k 1024 | pool-size discipline (64 ≈ our item cap) + normalised threshold |
| Repowise `aee873a` | big-result triage | 3-leg RRF, `_TRIAGE_MAX_CANDIDATES=200`, top-3 emitted; explicitly rejects absolute score floors (BM25 unbounded) | **yes**: relative thresholds only; triage before assembly |
| CodeGraph `3343abe` | per-file caps at assembly | `maxPerFile=max(5,ceil(maxNodes*0.2))`, non-prod ≤15 % | only after E10's result: caps at *delivery* lost; a cap at *pool* is untested |
| Utopia `04b5e24`, Graphify `5d962d2`, Archify `b42e7d7` | RRF fuse / trigram prefilter / none | per-channel ranks exposed; IDF-weighted prefilter; no selection algorithm | methodology only |

## 4. What the literature says

From `receipts/e13-rag-pipelines-lit-20261129/LITERATURE.md` (20 sourced entries, IDs kept verbatim):

- **Order matters, largely, in long contexts** — lost-in-the-middle `arXiv:2307.03172`, "found-in-the-middle"
  calibration worth up to 15 pp `arXiv:2406.16008`, position+count+irrelevant-docs `10.1145/3626772.3657834`.
  **No source measures our ~6–8k-token, 64-item regime**, so this is a hypothesis here, and our metric is
  set-based and order-blind by construction.
- **Thresholded admission** is the best-supported cheap pruning family (IGP is *information-gain* pruning,
  `arXiv:2601.17532`, and needs per-candidate generator rollouts — not available offline for us).
- **Evaluation**: assertion coverage + paired bootstrap with CI and McNemar on any-hit is the defensible
  local design; an LLM judge is only a calibration check (MT-Bench `arXiv:2306.05685` reports judge
  agreement ceilings around 80 %).
- Code-retrieval benchmarks (CoIR `arXiv:2407.02883`, RepoBench/CodeRAG-Bench lineage) evaluate
  file/span recall with LLM-free metrics — usable, but they do not settle our answerability question.

## 5. Established / unresolved / contradicted

**Established (can be built on).**
1. Re-allocating the delivered 24 KiB is exhausted: E11 0, E10 −242, E9b −12; two of three are at or below
   their MDE, one is decisively negative.
2. The pack is room-bound, byte-full, and precision-poor; the candidate pool is 30–70× larger than what is
   delivered, so **selection, not acquisition, is the live problem** (the 4a diagnostic's depth finding is
   now measured end-to-end by E12).
3. Budget increases buy a little on the hard class and cost dearly in average efficiency (E8).
4. The statistical floor of our 240-case harness is ≈5.6 hits for a low-variance arm and ≈74 for a
   high-variance one (rule 6).

**Unresolved.** (a) whether a deeper list alone helps (E12, being scored as this page is written);
(b) whether a file-unit pool of ~100 can hold gold (G0 census, running); (c) whether pack **order** changes
agent answers at our size (needs an order-sensitive evaluator); (d) the item-cap/byte-cap interaction's
cost (HR04-class cases).

**Contradicted / corrected.** The "single budget choke point enforces 24 KiB" claim (§2.1); "64 items is the
writer's cap" (§2.2); "selectors are rank prefix" (§2.3); the earlier ledger label `NEGATIVE` for E11 (§1.3);
the assumption that a wider pool without a head pin is harmless (Sweet Search's own regression).

## 6. Plan, with the number each step must produce

Ordered by (information per CPU-minute), not by ambition. Every step names its **falsifier** and its
**expected result**; a step whose result is inside its MDE is reported as "no detectable effect".

**P0 — finish the census (zero arms).** DONE: `receipts/e13-candidate-pruning-20261129/G0-CENSUS.md`. Pool 1,468 fragments over **271 files** (median), gold **file** rank median **2** and ≤100 in 89.6 % of cases, while the gold *fragment* rank is 449; the busiest file carries a median of **102** candidate windows (max 282). The frozen D2 guard **fails its second condition** (pool files ≥300), so D2 is **not authorised**; the census instead motivates a file-first allocator with a within-file window rule (new prereg). From `ZVEC_DISCOVERY_TRACE_FILE` `ranked`/`fragment_fused`
dumps at `--limit 200`: distinct files in pool, windows/file, rank of the gold **file**, pool fragments.
*Proceed to P2 only if* gold-file rank ≤ 100 in ≥16/18 gold-in-pool cases **and** pool files ≥ 300.
*Expected:* ~300–700 pool files, gold-file rank well below the gold-fragment rank (8–43 windows on the
busiest file implies a file-rank compression of roughly one order of magnitude). *If pool files < 300*, D2
is inert and the finding is recorded as "pool ≈100 is unsupported by the measured rank distribution".

**P1 — score E12 (run; result in §1 row 9).** Outcome: `GATE_MISSED_ON_LOSS` — the T19 criterion is met with +15 and no T19 loss, the loss criterion is missed by one case (4 vs 3). The four losses are window-level, not coverage-level, so a top-1 pin would not address them. Next check: the **L2 gate partition as an explicitly exploratory transfer test**; promotion still needs the reserve, which stays closed. `--limit 200`, same 24 KiB. *Expected:* between 0 and +6 T19; the dispersion
that matters is E10's (σ≈1.7) if it churns packs, so MDE ≈ 74 ⇒ **a result under ~70 hits must be called
"no detectable effect", not "kept"**. *Falsifier of the depth hypothesis:* CI straddling 0 with ≥95 % of packs
changed — that would mean depth changes the evidence but not the answer, and the bottleneck is ordering.

**P2 — E13-D2: file-unit pool, target 100 files (1 arm, ~10 min).** Score each file by its best window's
fused rank, keep the top 100 files, admit their windows in rank order; no per-file cap, no reordering.
*Expected:* 0 ±2 on T19 if the gold file is admitted at all, and the real claim is **cost** (pool ≤ 100
files / ≤ 600 fragments on every case, wall ≤ E12's arm) with non-inferiority `total ≥ 0`,
`loss(221) ≤ 3`, `gains ≥ losses`, `net(T19) ≥ 0`. Promotion still needs `net(T19) ≥ +5` (rule 5).
*Falsifier:* `total < 0` beyond its own MDE ⇒ pool shaping stops as a quality lever.

**P3 — relative threshold with a head pin (1 arm, only if P2 shows the pool can be cut safely).**
Admission cut at `minRelevance = α × top score` with α ∈ {0.01, 0.05} and an explicit **top-1 pin**, i.e.
Sweet Search's measured correction. *Expected:* pool 1.4k → 100–300 fragments; hits unchanged within MDE;
the deliverable is CPU, not quality. *Falsifier:* any loss > MDE, or the pin turning out to be the only
thing that keeps the result non-negative (in which case the threshold is not doing work — report the pin
alone as the mechanism).

**P4 — order/position arm (blocked until an order-sensitive evaluator exists).** Byte-identical pack,
permuted order (head-loaded vs rank order vs reversed tail). *Expected:* literature says up to double-digit
percentage points in long contexts; ours is 6–8k tokens so expect a smaller, possibly zero effect.
*Falsifier:* a measured zero on an order-sensitive evaluator ends the order hypothesis here.
This step **cannot** be judged by assertion coverage — it must not be run on the current metric.

**P5 — answer-level + token-cost harness (1–2 days, owner decision).** Primary metric: per-case assertion
coverage with paired bootstrap and McNemar; secondaries: gold-byte fraction, MRR, delivered tokens, cost per
answered question; an LLM judge only on 40 cases as calibration. *Expected:* it will either show that our
assertion metric tracks answers (then all past negatives stand) or that it does not (then past "quality"
conclusions must be restated).

**P6 — cheap instrumentation debt (DONE, commit `46870624`).** `receipts/fix-budget-instrumentation-20261129/RECEIPT.md`: one delivery-size owner (the writer no longer re-reads the env), one item cap, `BudgetCursor` skips instead of dropping the tail, per-request `delivered_items/bytes`, `distinct_files`, `items_cap_bound` (fires 7/240 default, 8/240 at depth 200), and a durable harness `rust/scripts/rag-arm.py` that reproduces the E12 rescore exactly. Verified `NODRIFT_OK` and 240/240 packs byte-identical, so nothing on the recorded path moved. The item-cap/byte-cap **policy** fix is still deliberately deferred to an arm. Persist
`candidates/selected/depth/truncated/items_cap_bound` per case; fix the item-cap-before-byte-cap waste
(HR04 class). *Expected:* 2–5 % more delivered bytes on the affected cases at zero risk; no quality claim.

**Explicitly not planned.** New embedding/reranker model, LLM query rewriting, iterative agentic retrieval,
cross-encoder rerank (dependency not authorized and the CPU/latency budget is already 4.15 s/case at depth
200), graph-first retrieval replacement (no relation extractor emits records; see `11-PRODUCT-…md`).

## 6b. Borrow guardrails — verified against the call graph, not the docs

`receipts/e13-candidate-pruning-20261129/BORROW-CHECK.md` re-read four projects' call graphs at the pinned
SHAs (sweet-search `13b0df8`, gortex `25b4fd3`, repowise `aee873a`, ragflow `70ed4c9`) and found **11
misreadings in the first pass**. The verdicts that matter for us:

| idea | verified mechanics | verdict for us |
|---|---|---|
| relative floor `minRelevance × top` | correct arithmetic, applied to the set **entering** MMR, not to delivery; `0.01×max` on a max-normalised RRF sits at ≈ rank 6040 | **inert at 1.4k candidates** — borrowing it would measure nothing |
| `maxCandidates: 100` | never binds in their pipeline (their pool arrives at ~100: lexical 50 + semantic 50) | **do not borrow** — a 100-item cap on a 1.4k pool is our question, not their safety valve |
| greedy MMR select | keeps only `k`, drops the rest before rerank; similarity is file/type/package (their `_embedding` leg is never populated outside tests) | **do not borrow** — on fragments-in-entities, same-file sibling windows are near-duplicate, so it prunes exactly the later windows of a busy entity |
| final-list MMR (λ=0.8, span overlap) | pure **reordering** inside the final *k*, drops nothing, byte-identical | safe, but it is an **order** rule: our metric is order-blind, so it belongs after P5, not before |
| "top-1 pin" | `pinNarrowTop1` re-injects the **narrow pool's** head into the **wide pool's** result; it is not an exemption from a cut, and it needs both acquisitions to run | **borrow with change** — this is exactly an "acquire narrow + acquire wide" design, i.e. a **budget-split arm**, not a flag |
| `computeAdaptiveK` | sizes the **cross-encoder batch**; unrelated to pruning | do not borrow (no reranker here) |
| Gortex file diversity | purely **positional** on `FilePath`, drops nothing, changes no score, runs after per-channel fetch and before `[:limit]`; gated on a **lexical** query-class fallthrough (concept = "not identifier/path/signature/soup") | borrowable as ordering only; **no** delivered-byte effect, so again a P5-era rule |
| "raw FTS/vector ranks as separate signals" | they are `1/(60+rank+1)` RRF kernels, max-normalised — the arithmetic we already run | misreading; nothing new |
| Repowise 200-candidate pre-cut / 3-leg RRF | a pre-cut **before** index lookups ordered by match count; the fusion compares ordinals only, no scores; one leg is PageRank (no analogue here) | borrow the **pattern** (bound the pool with a signal cheaper than the score), not the number or the legs |
| "Repowise bans score floors" | the quote belongs to the **zero-result rescue** gate, not the triage | borrow the *reason* (cross-engine constants are meaningless), not the claim |
| RAGFlow `rerank_candidates_count = 64`, `similarity_threshold 0.2` | 64 is the engine **page size** (rerank input *and* first-pass output); default chat path has **no** rerank model; the fused score is never min-maxed and gets PageRank added after the blend, so it can exceed 1 | 2nd is **do not borrow** (absolute floor on an unbounded composite: on our scale 0.2 ≈ top 245 ranks); the first has no analogue because we have no expensive stage to cap |

Consequences for the plan: the only borrowable mechanisms that could change **quality** are (a) the
narrow+wide re-injection (a budget-split arm), and (b) order-only rules — and (b) cannot be judged before
P5. Everything else that survives is either inert at our scale or already what we do.

## 7. Source register

**Our receipts (durable, in-repo).** `receipts/e11-entity-alloc-20261129/`,
`receipts/e10-per-file-cap-20261129/`, `receipts/e9b-entity-exchange-20261129/`,
`receipts/e12-recall-depth-20261129/`, `receipts/statistics-20261129.md`,
`receipts/e13-candidate-pruning-20261129/RESEARCH.md` (`33433abb…`),
`receipts/e13-rag-pipelines-lit-20261129/LITERATURE.md` (`a32fda48…`),
`diagrams/README-20261129.md` + the two HTML artifacts, `EXPERIMENT-LEDGER.md` (rules 1–6).

**External source, pinned.** sweet-search `13b0df8`, gortex `25b4fd3`, kensaku `9619248`, ragflow `70ed4c9`,
repowise `aee873a`, codegraph `3343abe`, utopia `04b5e24`, graphify `5d962d2`, archify `b42e7d7` — file
paths per claim are in the RESEARCH memo; the clones were deleted after reading, so re-verification means
re-cloning that SHA. **Limitation to state plainly:** these are one reader's notes at those SHAs, not a
frozen snapshot in this repo.

**Papers.** `arXiv:2307.03172`, `arXiv:2406.16008`, `10.1145/3626772.3657834`, `arXiv:2601.17532`
(preprint, 2026), `arXiv:2407.02883`, `arXiv:2306.05685` — full list with title/author/year in the
LITERATURE memo.
