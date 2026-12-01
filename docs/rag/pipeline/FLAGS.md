# `ZVEC_RAG_*` registry

Two lists, because the repository has two states. Every number quoted anywhere in `docs/rag` comes from
the **branch** column, not from `main`.

## Branch provenance

| branch | RAG flags | note |
|---|---:|---|
| `main` (this worktree) | **13** | the shipped surface; unset means the upstream code path |
| `work/behavior-card-20261201` (`zvec-grep-owner-nom-20261201`) | **30** | every 240-case and dogfood measurement in `docs/rag` was taken on this build |

Unmerged work is not shipped behaviour. Before citing a flag as product behaviour, check which branch it
lives on.

## Shipped surface — 13 flags on `main`

All are read from the process environment; **unset is the upstream path**. Defaults are the values in
code when the variable is absent.

| flag | kind | default | effect | anchor |
|---|---|---|---|---|
| `ZVEC_RAG_RANK_LIMIT` | int | `--limit` value | how many fused candidates are loaded | `pipelines/indexed_search/pipeline.rs:227` |
| `ZVEC_RAG_FRAGMENT_FLOW` | presence | off | fuse **fragments** instead of entities before loading | `pipeline.rs:293`, `context.rs:950` |
| `ZVEC_RAG_FRAGMENT_RELEVANCE` | presence | off | relevance-based fragment selection (implies no pruning) | `context.rs:228`, `:774` |
| `ZVEC_RAG_FRAGMENT_SELECT_V2` | presence | off | fragment selection v2 (same branch as above) | `context.rs:228` |
| `ZVEC_RAG_FRAGMENT_SELECT_RANK_ONLY` | presence | off | selection uses rank only, ignores score | `context.rs:558` |
| `ZVEC_RAG_BUDGET_SELECT` | presence | off | budget-aware selection pass | `context.rs:232` |
| `ZVEC_RAG_QUERY_COVERAGE_SELECT` | presence | off | coverage-driven selection | `context.rs:220` |
| `ZVEC_RAG_SELECT_BYTE_CAP` | int | — | byte cap for the coverage selector | `context.rs:222` |
| `ZVEC_RAG_ITEM_BUDGET` | int | **64** | item cap of the pack | `context.rs:534`, `:688` |
| `ZVEC_RAG_BYTE_BUDGET` | int | **24 576** | byte cap of the pack | `context.rs:780` |
| `ZVEC_RAG_EVIDENCE_PACK_FILE` | path | — | write the pack JSON (measurement hook) | `context.rs:240` |
| `ZVEC_RAG_NO_DIVERSITY` | presence | off | disable the diversity penalty | see `context.rs` (`no_prune` block) |
| `ZVEC_RAG_RANK_RRF_ONLY` | presence | off | rank by RRF only, drop the other signals | see ranking module |

`24 KiB / 64 items` is a product decision, not a natural constant:
`../adr/0001-delivery-budget-24kib.md` — 24 KiB → 770 assertions, 32 KiB → 768, 48 KiB → 779, with
assertions/MiB falling 133,7 → 100,0 → 67,6.

## Branch-only — 17 further flags, none shipped

| flag | status | what it does |
|---|---|---|
| `ZVEC_RAG_DECLARATION_UNIT` | experimental, default off | deliver the enclosing declaration whole when the entity is ≤ 8 KiB. +2 665 B on 240 cases, 171 → 170 complete; placebo −35 367 B → `../receipts/behavior-query-20261201/RESULT.md` §2 |
| `ZVEC_RAG_MEMBER_COMPLETE` (+`_BYTES`, `_MIN_ENTITY`) | experimental, default off | extend a delivered fragment to the member boundary; 512 B is the only dose that gains (171 → 173), 1 024/2 048 lose → `../receipts/member-complete-20261201/RESULT.md` |
| `ZVEC_RAG_OWNER_NOMINATION` | **negative, reverted from use** | one slot per owner. −7 599 B, 171 → 164, owner gold unchanged → `../receipts/owner-nomination-20261201/RESULT.md` |
| `ZVEC_RAG_BEHAVIOR_QUERY` | **negative** | embed behaviour-only text. `on` ≡ `placebo`, 198 → 186 owner-complete → `../receipts/behavior-query-20261201/RESULT.md` §1 |
| `ZVEC_RAG_IDENTIFIER_LANE` | **negative, code not kept** | extra FTS route with sub-token spellings. 4/4 definition-site tasks both arms, 7 of 8 packs byte-identical → `../receipts/dogfood-20261201/RESULT.md` |
| `ZVEC_RAG_DOC_CAP_PCT` | **measured, code not kept** | prose share of the byte budget. 42 % → 18 % prose, strict first-pack success 2/8 → 4/8, D7/D8 regress → `../receipts/dogfood-20261201/RESULT.md` |
| `ZVEC_RAG_TARGETED_EVIDENCE`, `ZVEC_RAG_ANSWERABILITY_RESERVE`, `ZVEC_RAG_DIRECT_FILE_HEADERS` | L3 arm trio | the environment every 240-case number was measured in |
| `ZVEC_RAG_DIRECT_WINDOW_BYTES`, `ZVEC_RAG_ENTITY_CONTINUATION`, `ZVEC_RAG_FACET_SOURCE_COMPLETION`, `ZVEC_RAG_FILE_SCOPED_FTS`, `ZVEC_RAG_PATH_FACET_RESERVE`, `ZVEC_RAG_STAGE_TRACE`, `ZVEC_RAG_CACHE` | mixed | recovery/trace/instrumentation switches; `FILE_SCOPED_FTS` was rejected as redundant with the overlay |

Rule for adding one: a flag is either shipped with a default that preserves upstream behaviour, or it
lives on a branch as evidence. A flag with no receipt should not exist.
