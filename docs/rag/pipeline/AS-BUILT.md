# The query pipeline as built (2026-12-01)

Scope: **query path of `main`**, plus the branch-only stages every measurement in `docs/rag` actually
ran through. Index build is out of scope (deferred by the owner); what it stores is summarised at the end
because it bounds everything the query path can do.

Anchors are `rust/crates/zg-engine/src/pipelines/indexed_search/` unless stated. Constants are quoted
from code, not from prose.

## 1. Stage sequence (`main`)

| # | stage | what it does | anchor | defaults |
|---|---|---|---|---|
| 1 | plan | resolves routes and how many fused candidates to load | `pipeline.rs:227` `rank_limit` | `ZVEC_RAG_RANK_LIMIT` else the `--limit` value |
| 2 | recall | one search per route (rg / FTS / vector), collected into a candidate set with per-route traces | `pipeline.rs:497` `collect_adaptive_recall`, `:540` `build_recall_routes` | target `= max(limit×5, 50)`; depth doubles from that up to **2 000** (`pipeline.rs:42-45`) |
| 3 | fusion | merges routes into one order | `pipeline.rs:661` `fuse_fragment_candidates` (fragment flow) · `:328` `fuse_candidates` (entity flow) | RRF; `ZVEC_RAG_RANK_RRF_ONLY` can drop the other signals |
| 4 | load | fetches the fused candidates' stored entities/fragments | `pipeline.rs:718` / `:339` | `rank_limit` items |
| 5 | context assembly | builds candidate context items, applies caps and the selection policy | `context.rs:534`, `:688` (budgets), `:220-240` (policy switch) | **64 items / 24 576 B**, `../adr/0001-delivery-budget-24kib.md` |
| 6 | pack assembly | renders the pack with ranges and provenance | `context.rs` pack writer (`ZVEC_RAG_EVIDENCE_PACK_FILE` hook at `:240`) | — |
| 7 | verify | checks delivered ranges against the stored content | `context.rs` (verification helpers) | fails closed |

Selection policy is a **switch, not a pipeline**: `QUERY_COVERAGE_SELECT` first, then
`FRAGMENT_RELEVANCE` / `FRAGMENT_SELECT_V2`, then `BUDGET_SELECT`, else the baseline fill. They are
mutually exclusive branches, which is why every added mechanism changed the pack wholesale instead of
nudging it.

## 2. Branch-only stages (present in every measurement, not in `main`)

Measured in `work/behavior-card-20261201`. They exist only as flags; none is shipped.

| stage | flag | effect |
|---|---|---|
| targeted evidence | `ZVEC_RAG_TARGETED_EVIDENCE` | recovers specific missing evidence after the first pass |
| answerability reserve | `ZVEC_RAG_ANSWERABILITY_RESERVE` | reserves budget for answer-bearing items |
| direct file headers | `ZVEC_RAG_DIRECT_FILE_HEADERS` (+`DIRECT_WINDOW_BYTES`) | reads file headers outside the index |
| member completion | `ZVEC_RAG_MEMBER_COMPLETE` (+`_BYTES`, `_MIN_ENTITY`) | extends a delivered fragment to its member boundary |
| declaration unit | `ZVEC_RAG_DECLARATION_UNIT` | delivers the enclosing declaration whole when the entity is ≤ 8 KiB |
| entity continuation / facet completion | `ZVEC_RAG_ENTITY_CONTINUATION`, `ZVEC_RAG_FACET_SOURCE_COMPLETION`, `ZVEC_RAG_PATH_FACET_RESERVE` | recovery passes |
| stage trace | `ZVEC_RAG_STAGE_TRACE` | per-stage instrumented trace (the source of every loss number) |

The trio *targeted evidence + answerability reserve + direct file headers* is the "L3 arm" environment.
Any number in `docs/rag` without an explicit arms column was taken with all three on.

## 3. What the index gives the query path (bounds, not design)

| fact | value | anchor |
|---|---|---|
| code chunking | **3 600 chars**, overlap **540**, hard cut, not structure-aware | `extraction/code.rs:21-22` |
| stored entity record | `{ id, file_id, source_range, content, fragments }` — **no** kind, parent, symbol or call edges | `storage` entity type |
| FTS tokenizer | splits some identifiers in documents and not in the query: `--fts "MemoryMap"` → 0 results, `"MmapChoice"` → 16 | `../receipts/dogfood-20261201/RESULT.md` |
| vector unit | one static mean-pooled embedding per chunk, low dimension; order-invariant (a shuffled-token placebo is byte-identical) | `../receipts/behavior-query-20261201/RESULT.md` §1 |

Consequence: the pipeline cannot deliver "a member" or "a declaration" from stored structure — it can only
deliver **a byte range of a chunk**, which is why the delivery-unit problem
(`PIPELINE-LOSS-STATE.md` §11) has no lever that stays inside the query path.

## 4. Known failure modes, with evidence

| mode | evidence | magnitude |
|---|---|---|
| prose displaces code in the pack | `../receipts/dogfood-20261201/RESULT.md` | 42 % of pack bytes were documentation; two of eight tasks failed with the deciding body absent |
| decision body is not a delivery unit | same receipt, §11 of `PIPELINE-LOSS-STATE.md` | 27 cases owner-complete but not pack-complete |
| ranking, not reach, is the binding constraint | `PIPELINE-LOSS-STATE.md` §9 correction | oracle over **loaded** owners 194 684 B / 173 cases vs 210 866 B / 203 over the whole index |
| prose and code are ranked by the same score | `../receipts/dogfood-20261201/RESULT.md` | 2 answers came from `GUIDE.md` / `CHANGELOG.md` |

## 5. Explicitly UNKNOWN

- Per-stage invariants (what each stage guarantees cannot happen) — not written down anywhere.
- Query RSS scaling with entity count: 534 MiB measured on 600 files / 11 614 entities only.
- Whether the adaptive depth growth (×2 to 2 000) ever binds in practice; it was never traced per case.
- The delivered pack's behaviour under concurrent queries; no measurement exists.
