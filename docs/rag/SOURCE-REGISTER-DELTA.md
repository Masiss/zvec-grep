# SOURCE REGISTER DELTA — 2026-11-28

## Evidence rules

Pinned Git/source > executable receipts > design/handoff > dated runtime observation > owner/agent reports. New target requirements are PROPOSED and external design lessons INFERRED. Links to mutable branches are reference pointers, not frozen source snapshots. No independent competitor benchmark or local agent-host receipt inspection was performed for this package. No external private data or repo modification.

## Project foundation

| ID | Source | Supports |
|---|---|---|
| P1 | [Upstream README @ e1f93d257800f8626eb877eaf45573518076ab65](https://github.com/zvec-ai/zvec-grep/blob/e1f93d257800f8626eb877eaf45573518076ab65/README.md); [official zg docs](https://zvec.org/en/docs/zvec-grep/) | Original unified lexical/BM25/vector, human/agent, local-first and multi-format product identity. README directly fetched. |
| P2 | [Fork README @ 7a2d1baf04f7cd39c7a49b1638272651e63dcd6d](https://github.com/Masiss/zvec-grep/blob/7a2d1baf04f7cd39c7a49b1638272651e63dcd6d/README.md) | Canonical main and RC3 lineage at named revision; not live runtime check. Directly fetched. |
| P3 | [Rust architecture @ same SHA](https://github.com/Masiss/zvec-grep/blob/7a2d1baf04f7cd39c7a49b1638272651e63dcd6d/rust/ARCHITECTURE.md) | Typed engine APIs, native storage, embedded grep, scanner, runtime ownership, workspace/transport boundaries. Directly fetched. |
| P4 | [Original RAG README](https://github.com/Masiss/zvec-grep/blob/7a2d1baf04f7cd39c7a49b1638272651e63dcd6d/docs/rag/README.md); existing `05-RAG-ORIGINAL-R0-R6.md` | Original goal, source evidence and candidate/unknown distinction, original multi-turn contract. README directly fetched; existing history read. |
| P5 | [Zvec README](https://github.com/alibaba/zvec/blob/main/README.md); [Zvec docs](https://zvec.org/en/docs/db/); existing `03-NATIVE-DB-INDEX-AND-STORAGE.md` | Native in-process database, 0.8 capabilities in public README; fork-specific storage coupling from historical knowledge base. Pinned native API feasibility not established by upstream README. |
| P6 | [2026-11-26 RAG implementation plan @ 7a2d1ba](https://github.com/Masiss/zvec-grep/blob/7a2d1baf04f7cd39c7a49b1638272651e63dcd6d/docs/rag/rag-implementation-plan-20261126.md) | Historical direct-file experiment plan, limits, no promotion. Not current answerability implementation. Directly fetched. |
| P7 | Existing `00-START-HERE.md`, `01-PRODUCT-AND-ARCHITECTURE.md`, `PROJECT-STATE.md`, `SOURCE-REGISTER.md`, `PROJECT-CHAT-INSTRUCTIONS.md`, `ZVEC-GREP-SESSION-HANDOFF-20261125.md` | Historical evidence hierarchy, decision authority, RC3 handoff. Dated snapshots; newer reports do not retroactively change them. |

## External references (owner list + CodeGraph)

Public repo README/documentation reviewed in conversation; no pinned SHA captured for these mutable branches. Exact implementation and release behavior remain unverified unless separately stated.

| ID | Primary source | Additional reference |
|---|---|---|
| E1 | [Kensaku](https://github.com/yjid/kensaku/blob/master/README.md) | [Benchmarks](https://github.com/yjid/kensaku/blob/master/docs/BENCHMARKS.md) |
| E2 | [Sweet Search README](https://github.com/mrsladoje/sweet-search/blob/main/README.md) | Pipeline description, benchmarks and model footprint in README; [HNSW](https://github.com/mrsladoje/sweet-search/blob/main/docs/HNSW_APPROACH.md), [late-interaction quantization](https://github.com/mrsladoje/sweet-search/blob/main/docs/LI_QUANTIZATION_STRATEGY.md) linked therein (follow-up references, not separately inspected for this supplement). |
| E3 | [Gortex README](https://github.com/zzet/gortex/blob/main/README.md) | [Architecture](https://github.com/zzet/gortex/blob/main/docs/architecture.md), [Semantic search](https://github.com/zzet/gortex/blob/main/docs/semantic-search.md) |
| E4 | [Graphify README](https://github.com/Graphify-Labs/graphify/blob/v8/README.md) | [Benchmarks](https://github.com/Graphify-Labs/graphify/blob/v8/BENCHMARKS.md) |
| E5 | [Archify README](https://github.com/tt-a1i/archify/blob/main/README.md) | Architecture diagnosis and agent diagram workflow |
| E6 | [Utopia README](https://github.com/deeplethe/utopia/blob/main/README.md) | Ontology, fact provenance, bitemporal graph, hybrid retrieval |
| E7 | [Repowise site](https://repowise.dev/); [README](https://github.com/repowise-dev/repowise/blob/main/README.md) | [Architecture, §5.4 Context Assembly](https://github.com/repowise-dev/repowise/blob/main/docs/architecture/ARCHITECTURE.md) |
| E8 | [RAGFlow README](https://github.com/infiniflow/ragflow/blob/main/README.md) | 1.0 and knowledge compilation/agentic retrieval overview |
| E9 | [CodeGraph README](https://github.com/colbymchenry/codegraph/blob/main/README.md) | [Residual context occupancy](https://github.com/colbymchenry/codegraph/blob/main/docs/benchmarks/residual-context-occupancy.md) (linked by README; benchmark claim in README) |

## Agent-reported evidence (not independently fetched)

| ID | Report / location | What it supports |
|---|---|---|
| R1 | Recent project conversation 2026-11-26–28; `~/.cache/zvec-grep/rag-fix-plan-execution-20261127/EXECUTION-SUMMARY.md`, `~/.cache/zvec-grep/rag-fusion-replay-20261128/REPORT.md`; reported TES commit `3178c8f…` | Fragment-flow/TES/holdout v3.1 and stage attrition, previous NO-GO. Historical context, not source re-opened. |
| R2 | Owner-pasted first answerability report 2026-11-28; `~/.cache/zvec-grep/rag-answerability-20261128/REPORT.md`, prereg/freeze files | Offline checkpoint +12/384 on 96 independent questions, oracle opportunity and signal mechanism |
| R3 | Owner-pasted v3 report; same receipt directory `REPORT-2.md`, `PREREG-holdout3.md`, `FREEZE-holdout3.json` | Offline v3 +8 vs checkpoint on H3; G3 failure; residual diagnostics and NO-GO variants |
| R4 | Owner-pasted Rust port report; `PORT-QUALIFICATION.md`, `CLEANUP-PORT.md`, reported `rust/docs/answerability-reserve-20261128.md` | Actual binary report +63/927 net, 2 lost, default-off, 128 parity, test/latency/build details; local receipts unavailable |
| R5 | Owner conversation on target architecture and latest checkpoint | Keep upstream/Zvec, spec first, advisor recommends checkpoint commit; no confirmation of execution |

## Unresolved discrepancies / limitations

- Offline five-cohort assertion denominator **864** vs engine **927**: preserve both reported values, no cross-policy direct comparison until exact benchmark versions and assertion IDs reconcile.
- Offline corpus-IDF vs engine candidate-pool IDF and new loss guard: material policy change; reused holdouts are regression evidence. No exact parity claim.
- Offline v3 G3 failure not waived by port result. Engine language-level precision/independent holdout still to establish.
- Base `088fa23`, local uncommitted diff, ORT/native bundle exact hashes and commit status not independently observed. No inference of deployment.
- No end-to-end agent-benefit result established by these retrieval/pack metrics. No competitor superiority claimed.
- Numerical acceptance targets, schema/API details, and scope semantics remain draft; owner review required.
