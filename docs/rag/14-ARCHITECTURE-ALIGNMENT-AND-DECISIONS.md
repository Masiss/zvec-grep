# 14 — Architecture alignment & decisions

> **Project knowledge — RAG design/research evidence (not standalone canonical specification).** This document records ZVEC-GREP work accumulated during development; it is not obsolete merely because dated. Current canonical contracts are in [`PRODUCT.md`](../../PRODUCT.md), [`ARCHITECTURE.md`](../../ARCHITECTURE.md), [`ENGINEERING.md`](../../ENGINEERING.md), [`docs/specifications/`](../../docs/specifications/README.md), and product-wide [`docs/decisions/`](../../docs/decisions/README.md). Specific proposals/statuses/paths here may be dated or superseded by later decisions/current source; technical rationale, constraints, measurements, and rejected approaches remain project knowledge and may be cited by canonical specs.

**Status:** PROPOSED; no implementation authorization. See [spec](11-PRODUCT-ARCHITECTURE-SPEC.md), [external references](12-EXTERNAL-TOOLS-REFERENCE.md), [research checkpoint](13-RAG-ANSWERABILITY-20261128.md).

## 1. Decision record

| ID | Direction | State / authority |
|---|---|---|
| D-A1 | Preserve upstream idea/technology, native Zvec central | Owner explicitly stated 2026-11-28 |
| D-A2 | Define product goal & architecture before continued development | Owner requested spec |
| D-A3 | Engine-driven context, one request, external agent reasoning | Owner direction from recent discussions; supersedes older investigation preference, not historical R4 definition |
| D-A4 | Retain Potion/index/discovery foundation during current research | Existing constraint; no new change approved |
| D-A5 | Research checkpoint commit for reported Rust candidate | Committed locally as `be466fd` (2026-11-28); **not pushed** |
| D-A6 | Separate matching from assembly responsibilities; one budget owner | Proposed architecture, not mandatory module rewrite |
| D-A7 | No more benchmark-specific heuristic tuning by default | Advisor recommendation based on repeated NO-GO and user concern |
| D-A8 | No default-on promotion | Reported agent NO-GO; no owner approval for promotion |

## 2. Alignment matrix

| Existing/reported capability | Target responsibility | Action to consider after spec approval |
|---|---|---|
| Scanner, scan rules, watcher | Discovery/lifecycle | Preserve; exclusions observable, no broad rewrite |
| Tree-sitter and metadata extractors | Common source model | Reuse actual extraction, confirm coverage not merely schema |
| Zvec native fragment collections | Search storage | Preserve physical schema; native API feasibility if need arises |
| Embedded regex, FTS, Potion vector, exact symbol | Retrieval | Preserve modes and shared workspace |
| Route signals, RRF | Retrieval/fusion | Maintain fragment-level identity; avoid mixed rank claims |
| Graph sidecar, typed facts | Source facts / bounded structural lookup | Store exists, no producer, no data; do not infer existing capability |
| Anchors, IDF, cov, decl, mention | Interpretation / matching | Declare IDF scope; preserve query vs source responsibilities |
| cov_new, TES, reserve, displacement guard | Context assembly | One budget authority; keep research comparator; don't automatically stack selectors |
| `accept_actions`, byte clipping/dedupe | Assembly budget enforcement | Reuse semantics; verify actual ranges/bytes |
| Existing source verification | Verification | Preserve fail-closed, freshness, exact source |
| `ZvecGrep::context`, CLI/MCP/daemon | Public contract | Typed engine boundary, transport-only DTOs; flag-off parity |

Mapping is logical, based on pinned core docs and reported experimental code; no exact module relocation decision. Current default ranking and research RRF-only ranking are distinct. Do not conflate entity metadata representation with entity-level scoring policy.

## 3. Transition without rewrite

1. Preserve the reported checkpoint and original receipts. Owner/agent verifies worktree, base, diff and commit scope; no merge/push/deploy implied. Keep TES and engine-native answerability as controls.
2. Approve or revise [spec](11-PRODUCT-ARCHITECTURE-SPEC.md), especially product success and hard resource bounds. Reconcile terminology with R0–R6 historical plan; do not declare R4/R5/R6 done.
3. Map only relevant implementation seams against the contracts using actual source, identify where responsibilities already separate and where they overlap. No broad archaeology or new benchmark campaign by default.
4. Choose the smallest change, if any, needed to express the agreed architecture. A unified assembler may retain internal reserve logic; no reason to remove a working policy for diagram purity. If unchanged behavior is possible, verify parity. If behavior changes, use frozen controls and new independent tests; report losses.
5. Qualify product usefulness and release gates before considering promotion. Owner sets cost/quality thresholds, platform scope and privacy permissions.

These are sequencing recommendations, not a new roadmap with authorized phases. No implementation step is required merely because a competitor implements it.

## 4. Open questions to resolve before implementation or promotion

| Question | Why it matters | Boundary |
|---|---|---|
| Exact query scope semantics: path mention vs explicit scope? | Hard file eligibility can suppress cross-file evidence | Architecture/API decision before changing policy |
| Corpus DF availability in pinned Zvec API? | Corpus vs pool IDF different; changes may affect format | Read-only targeted feasibility; no schema authorization |
| Actual relation coverage and confidence? | Graph schema ≠ accurate source facts | Use existing data only where reliable; no graph platform |
| How to account for multiple displaced spans, metadata and output bytes? | Reserve margin may not capture full pack utility | Assembly contract, not ad hoc loss patch |
| Why offline 864 vs binary 927 assertions? | **Resolved**: 864 was a stale line in `REPORT-2.md:67`; the frozen benchmark files declare 159 + 192×4 = 927 and every `RESULTS.json` agrees | No reconciliation needed; corrected in doc 13 |
| Engine overhead and release binary identity? | Latency estimates not SLA, ORT workaround not release | Instrumentation and packaging qualification if approved |
| End-to-end agent benefit on hard real tasks? | Retrieval coverage not final answer correctness | Same-agent paired evaluation, explicit source permissions |
| Thresholds and scope for acceptance? | Avoid post-hoc moving gates | Owner freeze before new evaluation |

## 5. Documentation integration

Suggested filenames match the existing 00–10 series. Add links to canonical entrypoint and source register, and a dated changelog entry; keep historical snapshots intact. Do not rewrite old plans or rename experimental phases. Do not mark this draft as approved without owner action. No production source, schema, model, release, runtime, remote or private corpus change is authorized by this supplement.

[15 — RAG architecture audit and implementation plan](15-RAG-ARCHITECTURE-AUDIT-AND-IMPLEMENTATION-PLAN.md) maps this matrix to actual code and sequences the work. The 00–10 series referenced above is not in this tree; it lives only on branch `origin/docs/project-history-20261115` (as `docs/project-history/00-START-HERE.md` … `10-REVIEW-AND-VERIFICATION.md`).
