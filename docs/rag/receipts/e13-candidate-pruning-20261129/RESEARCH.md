# E13 — candidate pruning before the pool (1.4k → ~100) — RESEARCH

Parent probe 2026-11-29 (ours, cited as such): pool at `--limit 50` = 334–383 fragments, at `--limit 200` =
1367–2761 (rust2 1420, HR04 1373, HC23 2761); delivered 23–64 items ≈ 24 KiB; gold at pool rank 38–1266
(median 449); 2.7 % of delivered bytes are gold; 19 files/pack, 8 windows on the busiest file (max 43).
Frozen env `FRAGMENT_FLOW=1 FRAGMENT_RELEVANCE=1 RANK_RRF_ONLY=1 FRAGMENT_SELECT_RANK_ONLY=1`, 24 576 B /
64 items. Our engine @ `fb79547a` unless stated.

## 1. What our code already computes but throws away [source]

`rank_fragments` (`ranking/mod.rs:96-140`) builds `fts/fts_max`, `vector/vector_max`, `coverage`, then under
`RANK_RRF_ONLY` scores `relevance = rrf + 0.02*coverage` — both per-leg normalised scores are **computed and
multiplied by 0**. `fuse_fragment_candidates` (`pipeline.rs:661-716`) already holds per fragment: `entity_id`,
`file_id`, `signals{fts,vector}`, `sources:{Fts,Vector}`, `recall[].route_id/query`. A candidate rule is thus one
O(n log n) pass over in-memory data — no model, no index, no I/O; and `dump_stage("fragment_fused",…)` behind
`ZVEC_DISCOVERY_TRACE_FILE` (`pipeline.rs:164-180`) emits exactly those fields, so rules replay **offline, zero arms**.

## 2. Source-read appendix — the stage between retrieval and final context (shallow clone, SHA = HEAD)

| Project | Stage (name in code) | Signal | Hard limits / defaults | CPU-only | Proof |
|---|---|---|---|---|---|
| Sweet Search `13b0df8` | `applyMMR` (diversity rerank) | file/type/package weights + optional cosine; λ=0.9 | `maxCandidates:100`, `minRelevance:0.01` **relative to top**, k=2×k final | yes | `core/ranking/mmr.js:28-48,155-175` [source] |
| Sweet Search | `computeAdaptiveK`; `applyResultDemotions`; `capToFinalK` | score-gap elbow / file-kind / rank | kMin=3,kMax=20 (flat if range<0.01); demotion window 100; agent pool max(k,15) — *without* a top-1 pin a wider pool lost 3 top-1s (0.321→0.299); with the pin recall@5 0.311→0.328 (their r3 DEV, n=137) | yes | `cascaded-scorer.js:64-92`, `search-hybrid.js:181-186`, `final-k.js:26-45` [source] |
| Gortex `25b4fd3` | `applyFileDiversity` (xQuAD-lite) | file identity + position | keep 2 rows/file, then +3 positions each extra; **concept queries only**, identifier/path exempt; tuned `allowed=2, step=3` | yes | `internal/search/rerank/pipeline.go:164-207` [source] |
| Gortex | over-fetch + per-channel signals | raw FTS rank + raw vector rank kept as separate rerank signals, not collapsed into RRF | `limit*2` per channel | yes | `hybrid.go:107,170`; `context_backend.go:257-301` [source] |
| Kensaku `9619248` | semantic-only admission | per-leg membership + cosine | admit semantic-only ≤ `(limit/10).clamp(1,5)` above floor 0.28/0.30/0.35; lexical-tier candidates merged regardless; 4-tier RRF k=60, `limit*3` over-fetch | yes | `src-tauri/src/search/mod.rs:1266-1295,1658-1676` [source] |
| RAGFlow `70ed4c9` | rerank pool | fused score `tk*w+vt*w+rank_features` (pagerank_fea 10.0), threshold on the **normalised** fused score | knn_top_k 1024, num_candidates 2048, similarity_threshold 0.2, **rerank_candidates_count 64** (100 in dataset/chunk search), post-threshold forced 0 when vector-only | yes | `internal/service/nlp/retrieval.go:174-340` [source] |
| Repowise `aee873a` | big-result triage | 3-leg RRF k=60: grep match count, **name-token coverage**, PageRank | `_TRIAGE_MAX_CANDIDATES=200`, top-3 emitted; "it cannot be a score floor: SQLite BM25 is unbounded while ts_rank is ~0-1 … any constant is wrong on one dialect" | yes | `cli/commands/augment_cmd/search.py:49-76,933-1000` [source] |
| CodeGraph `3343abe` | per-file / non-prod caps at assembly | file path, node kind, root-set | `maxPerFile=max(5,ceil(maxNodes*0.2))`, non-prod ≤15 % of budget, entry points capped to `searchLimit` ("36 entry points and maxNodes=120 → 3 nodes each, useless"); capping keeps roots/classes first, not rank order | yes | `src/context/index.ts:1117-1123,1289-1330` [source] |
| Utopia `04b5e24` | `rrf_fuse_scored` | BM25 rank + vector rank, K=60, tie by id | per-channel recall + `top_k`; exposes `bm25_rank`/`vector_rank` on every hit; no relevance pruning | yes | `crates/utopia-search/src/lib.rs:222-246`, `crates/utopia-server/src/retrieval.rs:44-212` [source] |
| Graphify `5d962d2` | `_trigram_candidates` prefilter → `_score_query` | IDF-weighted term score over a trigram blocking index; degree tie-break | scores only nodes whose text could match (whole-graph IDF) | yes | `graphify/serve.py:663-680,911-1000` [source] |
| Archify `b42e7d7` | — | no candidate-selection algorithm found beyond diagnosis/diagram assembly | — | — | repo scan only [unverified] |

## 3. What the source read changes (vs. the README-level doc 12)

1. **Everyone prunes with a *quota + relative floor*, never an absolute score floor.** Kensaku's cosine floor
   is *bounded by a count* because "a few hundred units can clear any absolute floor" (`mod.rs:1668-1676`);
   Repowise refuses a score floor because BM25 vs ts_rank scales differ per engine; RAGFlow thresholds only a
   normalised score in [0,1] [all source]. → our `rrf = score/maximum_rrf` is already in [0,1]: a floor on it
   is defensible, a floor on raw BM25 is not.
2. **Their pruning targets are 64–200 candidates** — one to three times delivery width, the same order as our 23–64 items; nobody runs a 1.4k pool into a 64-slot pack [source, four projects].
3. **Diversity is a bounded positional demotion conditioned on query class**, not a cap (Gortex: 2 free rows,
   +3 positions, concept queries only) [source]. Our E10 was a hard cap with rank-order refill (−242);
   Gortex's in-code tuning claims the soft form lifted file-hit "without moving any exact-identifier metric"
   [self-reported in code, not our gate].
4. **Widening a pool without pinning the head loses top-1** (Sweet Search: 0.321→0.299 on r3 DEV when only
   the pool widened) [source] — a warning for E12 and for any rule that reorders. **Hence E13 is in tension
   with E12**: if deeper recall helps, pruning subtracts it; E13 must read E12's verdict first and set its
   target ≥ E12's winning depth, or argue the compression is lossless.

## 4. Literature (mechanism / reported effect / dependency cost)

| Source | Mechanism (one line) | Reported effect, benchmark | Dependency cost for us |
|---|---|---|---|
| Li, Zhang, Xin, Zhang, Lin, EMNLP 2022, *Certified Error Control of Candidate Set Pruning* — [aclanthology 2022.emnlp-main.23](https://aclanthology.org/2022.emnlp-main.23/), [code](https://github.com/alexlimh/CEC-Ranking) | prune the stage-1 set until the estimated post-prune test error hits a user-specified bound (density-ratio estimate from the second-stage scorer) | MS MARCO Passage v1: candidates 1000→27, rerank ~37× faster, MRR@10 ≥ 0.38 at ~90 % coverage [documented] | needs a second-stage scorer to calibrate the bound; we have none → only the *procedure* (prune against a measured gold-retention budget) transfers |
| Peng et al., *AdaGReS*, [arXiv:2512.25052](https://arxiv.org/abs/2512.25052) | greedy token-budget selection on marginal gain of (relevance − redundancy), closed-form adaptive λ, ε-approximate submodular | "consistent improvements in redundancy control and context quality" on NQ + a redundancy-heavy biomedical corpus; abstract carries no hit-rate numbers [documented] | per-chunk embeddings + O(k·n) similarity; our windows are not embedded (only retrieval units are) |
| Carbonell & Goldstein, SIGIR 1998, MMR — [doi:10.1145/290941.291025](https://doi.org/10.1145/290941.291025) | λ·rel − (1−λ)·max-sim to already-selected | canonical; 1888 citations [documented] | pairwise similarity; can be exact span/file overlap (no model) |
| Song et al., *IGP: Less is More for RAG*, [arXiv:2601.17532](https://arxiv.org/abs/2601.17532) | generator-aligned utility filters weak/harmful passages before truncation | +12–20 % rel. avg F1, −76–79 % final-stage tokens, 5 open-domain QA sets [documented] | requires the generator in the loop (LLM) → excluded |
| *cAST*, EMNLP 2025 Findings — [2025.findings-emnlp.430](https://aclanthology.org/2025.findings-emnlp.430/) | AST-aware recursive chunk/merge instead of line windows | Recall@5 +4.3 RepoEval retrieval, Pass@1 +2.67 SWE-bench [documented] | re-index/representation change; out of scope for E13 |
| Aider repo map — [aider.chat/docs/repomap.html](https://aider.chat/docs/repomap.html) | graph ranking (PageRank family) over a file dependency graph, then select to fit `--map-tokens` (default 1k) | no isolated effect published on that page [documented] | needs a dependency graph we do not build (and E6 showed identifier anchoring is unreliable here) |
| FlashRank — [github.com/PrithivirajDamodaran/FlashRank](https://github.com/prithivirajdamodaran/flashrank), also shipped in Sweet Search as `core/ranking/flashrank.js` (TinyBERT-L2-v2, ONNX) | cross-encoder second stage over a small candidate list | "~15 ms for 50 documents" (their design target) [documented] | ONNX model + tokenizer → excluded |

## 5. Designs for us (signals we already have; pool built before window expansion and byte fitting)

**D1 — leg-quota admission (Kensaku port).** *Signal:* `sources`/`signals{fts,vector}` per fragment [source,
our code]. *Rule:* admit every FTS-legged fragment in fused-rank order; admit vector-only fragments only up to
`Q = max(8, target/10)` by vector score above `0.5 × max vector score`; cut at `target`. *CPU:* one sort + one
filter, removing most `load_fragment_candidates`/`rank_fragments` work — where E12's 2.28 s → 4.15 s lives.
*Addresses:* the vector tail Kensaku calls "vaguely related". *Cannot:* FTS-leg ordering error, or a gold window
whose only evidence is vector. *Expected:* 0 to +2 on T19, only if vector-only rows sit *above* gold — deleting
rows behind gold at median 449 rescues nothing; CPU −30–50 % at target 200. *Falsifier (zero arms):* replay
`fragment_fused` dumps for the 18 gold-in-pool cases; kill if gold is vector-only in ≥3/18.

**D2 — file-unit pool (rank compression by windows-per-file).** *Signal:* `file_id` + fused rank, nothing else.
*Rule:* score each file by its best window's fused rank; keep the top `target` **files**; admit all their
windows in rank order. No per-file cap (so not E10), no reordering inside a file (so not E11). *CPU:* one
`group_by`, ~0. *Addresses:* rank deflation from fragmentation — the one distributional fact supporting 3–7×
compression is 8 windows on the busiest file (max 43), so a fragment at rank 449 can sit in a file whose best
window ranks ~56–150. *Cannot:* a gold file below `target` files, nor the delivery item cap (64 items/24 KiB,
which binds first at HR04) — the flood returns at delivery, not at the pool. *Expected:* 0 ±2 if gold's file
is admitted, −N otherwise. *Cheapest falsifier (zero arms):* same dumps → distinct files in pool, windows/file,
gold's **file** rank; if the pool holds <300 files D2 is INERT (E7's 770=770) and a 100-pool is impossible
without reordering.

**D3 — group-consensus head.** *Signal:* `query_groups` per fragment (and `recall[].route_id` at pool time).
*Rule:* fragments matched by ≥2 groups ahead of single-group fragments, RRF within each class, cut at `target`.
*CPU:* trivial. *Addresses:* one marginal reformulation flooding the head. *Cannot:* single-group requests
(inert) or gold matching one group. *Expected:* +0 to +3 T19, sign unknown. *Falsifier:* offline — if <6 of the
18 gold fragments are multi-group, drop D3.

Deliberately **not** proposed: MMR/AdaGReS-style greedy. E9c (`score + 0.25cov − 0.35overlap − 0.05size`,
769 vs 770) is already the closest arm to MMR and it was null; a greedy redundancy pass re-tests it with a
bigger constant.

## 6. Exclusions

- **New cross-encoder / learned reranker** (FlashRank, Sweet Search's MaxSim/CE cascade, CEC's second stage): violates docs/rag/12 §1/§4; Sweet Search notes their CE cost 3× without beating MaxSim [documented].
- **LLM-based pruning** (IGP, EcoRank [2024.findings-acl.773](https://aclanthology.org/2024.findings-acl.773/)): needs a generator in the loop; our contract is one engine call, no mandatory LLM.
- **New vector store / re-embedding windows** (AdaGReS, cAST, Aider's dependency graph): representation change, unauthorized, not reversible inside one arm.
- **Absolute score floors on raw BM25** (Repowise's per-dialect argument); **hard per-file caps with rank refill** (our E10, −242).

## 7. Recommendation

**Preregister D2 (file-unit pool, target 100 files) — but only after a zero-arm census, and only if the census
clears it.** D2 is the only design whose compression is justified by a measured distribution (8–43 windows on
one file), needs no new signal, and is orthogonal to the four nulled packing arms. Target **100 files** (not
100 fragments): delivery takes 23–64 items across 19 files, so 100 files leaves room for window expansion; if
E12 gains at depth 200, the target must rise to that file count.

Gate (in order): **G0 offline, zero arms** — replay `ZVEC_DISCOVERY_TRACE_FILE` `fragment_fused` dumps at
`--limit 200`: (a) distinct files in pool, (b) windows/file, (c) gold **file** rank. Proceed iff gold file
rank ≤ 100 in ≥16/18 gold-in-pool cases and pool files ≥ 300; if pool files < 300 D2 is inert → fall back to
D1 at target 200 and record that **pool ≈100 is unsupported by the measured rank distribution** (gold median
449). **G1** `NODRIFT_OK` on the arm binary's own sha256. **G2 non-inferiority** at unchanged 24 576 B /
64 items over the 240-case pack: `total ≥ 0`, `loss(221) ≤ 3`, `gains ≥ losses`, `net(T19) ≥ 0`.
**G3 mechanical claim**: pool ≤ 100 files / ≤ 600 fragments on every case, wall/case ≤ the E12 on-arm.
**Rule 5 is not lowered**: `net(T19) ≥ +5` stays the bar to *promote* a quality change; E13 registers as a
cost/non-inferiority candidate, promotable only if it incidentally reaches +5.

**A null result means** the pool's size is not the binding constraint — the ordering is — so pool shaping
stops; with E7/E9b/E9c/E10/E11 all null the packing side is exhausted and the next lever is the *head
ordering* signal, or accepting 24 KiB/64 items as the product contract.

## 8. Coverage status

Read in code (SHAs above): our `pipeline.rs`/`ranking/mod.rs`/`context.rs`; Sweet Search, Gortex, Kensaku,
RAGFlow (Go rewrite at `70ed4c9` — not the historical Python `rag/nlp/search.py`), Repowise, CodeGraph,
Utopia, Graphify; Archify scanned only. Clones deleted after reading (1.1 GB; provenance = SHA + path,
re-clonable `--depth 1`). Uncertain: whether Sweet Search's/Gortex's in-code tuning transfers (different
corpora, metrics) — cited as design evidence, never as our gate. Not done: no arm, no build, no reindex; the
G0 census is specified but **not executed**.

## Sources

1. Li et al., *Certified Error Control of Candidate Set Pruning for Two-Stage Relevance Ranking*, EMNLP 2022 — https://aclanthology.org/2022.emnlp-main.23/
2. Peng et al., *AdaGReS* — https://arxiv.org/abs/2512.25052
3. Carbonell & Goldstein, *MMR*, SIGIR 1998 — https://doi.org/10.1145/290941.291025
4. Song et al., *Less is More for RAG (IGP)* — https://arxiv.org/abs/2601.17532
5. *cAST*, Findings of EMNLP 2025 — https://aclanthology.org/2025.findings-emnlp.430/
6. Aider, *Repository map* — https://aider.chat/docs/repomap.html
7. FlashRank — https://github.com/prithivirajdamodaran/flashrank
8. Sweet Search @ 13b0df8 — https://github.com/mrsladoje/sweet-search (`core/ranking/mmr.js`, `cascaded-scorer.js`, `core/search/search-hybrid.js`, `final-k.js`)
9. Gortex @ 25b4fd3 — https://github.com/zzet/gortex (`internal/search/rerank/pipeline.go`, `internal/search/hybrid.go`)
10. Kensaku @ 9619248 — https://github.com/yjid/kensaku (`src-tauri/src/search/mod.rs`)
11. RAGFlow @ 70ed4c9 — https://github.com/infiniflow/ragflow (`internal/service/nlp/retrieval.go`)
12. Repowise @ aee873a — https://github.com/repowise-dev/repowise (`cli/commands/augment_cmd/search.py`)
13. CodeGraph @ 3343abe — https://github.com/colbymchenry/codegraph (`src/context/index.ts`)
14. Utopia @ 04b5e24 — https://github.com/deeplethe/utopia (`crates/utopia-search/src/lib.rs`)
15. Graphify @ 5d962d2 — https://github.com/Graphify-Labs/graphify (`graphify/serve.py`)
16. Our engine @ fb79547a — `rust/crates/zg-engine/src/pipelines/indexed_search/{pipeline.rs,ranking/mod.rs,context.rs}`
17. E12 prereg (pool depth) — `~/.cache/zvec-grep/e12-recall-depth-20261129/E12-PREREG.md`