# 15 — RAG architecture audit and implementation plan

> Historical research snapshot. For current work on `main`, use the [Pipeline v2 implementation plan](implementation-plan.md) and its [decision gates](implementation-plan.md#decision-gates).

**Date:** 2026-11-28 · **Status:** PROPOSED — audit complete, **no implementation authorized**
**Inputs:** [11 spec](11-PRODUCT-ARCHITECTURE-SPEC.md), [12 external refs](12-EXTERNAL-TOOLS-REFERENCE.md), [13 answerability](13-RAG-ANSWERABILITY-20261128.md), [14 alignment](14-ARCHITECTURE-ALIGNMENT-AND-DECISIONS.md), `SOURCE-REGISTER-DELTA.md`.

Audited code: `/home/masis/src/zvec-grep-rust-rag-20261126` @ `be466fd` (branch `work/recover-rag-evidence-20261126`, not pushed) and `main` @ `7a2d1ba` for docs/contracts.
Measured baseline: `~/.cache/zvec-grep/rag-answerability-20261128/` (240 cases / 927 assertions).
Lane evidence: `~/.cache/zvec-grep/rag-arch-audit-20261128/lane{A,B,C}-*.md`.

## 0. Method, and what this document is not

Three read-only audit lanes (acquisition/storage, query/matching, assembly/delivery) ran against the code; every claim below was re-checked by the planner unless marked **[lane]**. No build, test run, benchmark, reindex, model or index change was performed. One lane claim was rejected and one corrected on re-check (§7).

This document is a **plan**, not authorization. Adoption of any phase requires the owner decision in §8; the spec direction itself (docs 11/14) is still PROPOSED.

## 1. Why the current RAG is not good enough — measured

Recomputed from `port/runs-on-*/RESULTS.json` + `semantic_hit_vector` (240 cases, profile `v3.1`, A0 = same binary with the reserve off):

| Metric | Value | Reading |
|---|---|---|
| Assertion coverage | 754/927 = 81.3 % | 173 assertions still missed |
| Sufficient cases | 183/240 = 76.3 % | 57 cases fail the "enough evidence" bar |
| Byte precision (gold∩ ÷ delivered) | **2.7 %** aggregate, **2.0 %** p50 | packs are ~97 % unrelated bytes |
| Median pack | 41 items / 24 544 B for a **593 B** gold payload | budget spent on filler |
| Cases delivering **zero** gold bytes | **34/240 (14 %)** — 27 Rust, 7 C# | *acquisition* failure, not ranking |
| Rust vs C# coverage | **72.2 %** (suff 77/120) vs **90.1 %** (suff 106/120) | C# is roughly solved; Rust is the hole |
| Residual in-pool assertions | 64: 35 `cov_floor_only`, 27 `rank_beyond_reserves`, 2 already covered | only ~56 % of the residual is selection-recoverable |

Consequences for planning: **the next gain is not another selector heuristic.** At the qualification depth (fused pool ~348–398 fragments) ~44 % of the residual is absent from the candidate pool, and one in seven packs is entirely wrong-language/wrong-file evidence.

**Phase-4a diagnostic (run during implementation, 19 wrong-file cases, read-only):** all 19 gold files exist on disk, use supported formats and **are indexed with fragments** (0 missing, 0 unsupported, 0 not-indexed). At the qualification depth only 7/19 even had a gold-file fragment in the fused pool and 0 were delivered; at `--limit 200` 18/19 do (fused best rank 38–1266, median 441), 5 of them with rank ≤ 200 that were still not delivered, 2 lack any span-carrying fragment (granularity), 1 is a genuine retrieval hole (`rust20`, fused 1297 at limit 800). C# shows the same signature (5/5). So the acquisition gap is **recall depth/route + selection**, not admission, language coverage or extraction. Receipt: `~/.cache/zvec-grep/rag-arch-20261128/phase4a-diagnostic.md`.

## 2. Current-state map (verified)

| Responsibility (doc 11) | State | Evidence |
|---|---|---|
| Discovery/admission | PARTIAL | scan rules persisted `zg-engine/src/domain/workspace.rs:360-372`; skips are a 20-sample run diagnostic (`pipelines/indexing/pipeline.rs:57,2625-2735`), never registered |
| Extraction | PARTIAL | 9 tree-sitter adapters (`extraction/code/adapter.rs:185-194`) vs **57** code formats (`domain/source/format/catalog.rs`); plain-text fallback is silent |
| Common source model | PARTIAL | File/Entity/Fragment exist (`domain/source/file.rs:9-15` = path+snapshot+status only); **no Relation producer anywhere** (`extraction/*`: every `graph: None`); no persisted Statistics (`api/info.rs:207-222` recomputes) |
| Native persistence/lifecycle | PARTIAL | Zvec 0.8 / FP16 present; incremental publication mutates the live index then rewrites the manifest (`pipelines/indexing/service.rs:593-619`); generation swap exists for rebuild only |
| Query interpretation | **MISSING** | no `InterpretedQuery`; anchors re-derived by 5 consumers (`ranking/query.rs:23-85`, `fragment_recovery.rs:916-957`, `fragment_recovery/answerability.rs:236-290`, `fragment_recovery/targeted.rs:350-404`, `context.rs:638-648`) |
| Candidate retrieval | PARTIAL | FTS/vector/hybrid/exact-symbol/path pushdown present; adaptive depth 200→2000 default-on with no ledger (`pipeline.rs:40-46,526-567`); `saturated` discarded |
| Fusion/ranking | PARTIAL | RRF + `maximum_rrf = routes/(K+1)` (`pipeline.rs:388-391`); `rank()` clamps (`ranking/mod.rs:105`) but `rank_fragments()` does not (`:281`); facet hits injected later can exceed 1.0 |
| Matching vs assembly boundary | **VIOLATED** | file-decay + sibling support bonuses and final `rank` assigned inside ranking (`ranking/mod.rs:266-276,312-360`); budget/selection layers live in `fragment_recovery.rs` |
| Context assembly | PARTIAL | 5 independent cap families (`context.rs:597-606,698-706,791-812`; `answerability.rs:29-30`; `targeted.rs:20-22`; `fragment_recovery.rs:25-29`; `direct_file.rs:19-22`); no request-scoped budget field in `ContextOptions` |
| Verification at delivery | **PARTIAL / opt-in** | real hash+range+root verify only for `ZVEC_RAG_EVIDENCE_PACK_FILE` (`context.rs:755-827` → `api/evidence.rs:133-256`) or `ZVEC_RAG_DIRECT_FILE_HEADERS`; delivered bytes are index-sourced |
| Status contract (OK/PARTIAL/ERROR) | **MISSING as an enum** | `ContextResult` carries `freshness`, `coverage`, `diagnostics` but no status (`api/context.rs:413-427`); `Partial` exists only inside the pack file (`api/evidence.rs:83-99`) |
| Transport parity | PARTIAL | all transports call `engine.context()` once and MCP reuses the CLI renderer (`zg-transport-mcp/src/search_format.rs:20-52`), so freshness/status text matches; gaps are per-item integrity identity (sha/range) and the over-claiming description |
| Bounded/observable work | PARTIAL | `timings` cover search only (`context.rs:337-341`); per-item `stat`/BOM open/hash read unmeasured; no per-layer candidate/byte ledger |

## 3. Defects, ranked

### P0 — default path: contract (shipped behavior, no flags)

| ID | Defect | Evidence | Impact |
|---|---|---|---|
| P0-1 | **The spec'd bounded-pack capability is not reachable without research flags.** `select_and_rank_context_items` fills 6 priority items then appends *every* leftover (`context.rs:870-890`); no byte budget is consulted. Group limits 10/group, 30 total (`context.rs:32-34`) are the only bound, and 24 KiB / 64 items exist only when `ZVEC_RAG_FRAGMENT_RELEVANCE` (or `_SELECT_V2`) is set (`context.rs:251-253,608-628`). Three conflicting defaults exist for one concept: 64 items/24 KiB (selector), 10 items (pack file, `context.rs:803-812`), 30 items (group total). | `context.rs:243-262,834-890` | doc 11 §8 / A8 describes a capability a user cannot get without env flags; the budget concept has no single definition |
| P0-2 | **Delivered bytes are not re-verified.** Items are copied from storage (`context.rs:400-441`); freshness = size+mtime equal ⇒ `Fresh` without re-hash (`context.rs:1148-1160`). Missing source ⇒ `PossiblyStale` (correct); non-`NotFound` IO error ⇒ `Fresh` (documented trade-off, `:1126-1137`). | same | §6.5 "validate range and bytes before delivery" holds only in opt-in paths |
| P0-3 | **Freshness signalling conflates index activity with source drift.** `write_context_status` prints `status: possibly_stale` whenever a background indexing job exists, even if every item is `Fresh` (`zg-cli/src/render.rs:210-215`); MCP derives its `freshness:` line from that diagnostics buffer (`zg-transport-mcp/src/search_format.rs:26-31`). Conservative, not unsafe, but imprecise — and it is the only staleness signal an agent sees. | `zg-cli/src/render.rs:205-239`; `zg-transport-mcp/src/search_format.rs:20-52` | over-signals staleness; still no per-item sha/range identity in transport text |
| P0-4 | **No explicit result status.** Caller cannot distinguish complete / partial / errored: `coverage` + `diagnostics` carry it implicitly, and the only `Partial` marker is written to an optional file with `let _ = fs::write(..)` (silent failure). | `api/context.rs:413-427`; `api/evidence.rs:83-99`; `context.rs:289-296,818-827` | doc 11 §7 status concept not in the public contract; pack-write failure is invisible |
| P0-5 | **Transport over-claims capability.** MCP `zvec_grep_search` description promises "relational, cross-file, multi-hop … call chains, dependencies, lifecycle"; `ContextItem` carries no relation, and graph extraction is disabled (`storage/store/mod.rs:231-235,288`). | `zg-transport-mcp/src/lib.rs:353-364` | agents plan around evidence that cannot exist; violates A5/A6 |

### P1 — architecture seams (block the target architecture, behavior mostly behind research flags)

| ID | Defect | Evidence |
|---|---|---|
| P1-1 | Selection inside matching: per-file decay and cross-sibling support bonuses mutate `hit.score` and assign final `rank` in the ranking stage | `ranking/mod.rs:266-276,312-360` |
| P1-2 | Incommensurable bases: cross-group merge fuses *group ranks* while per-group scores use a route-count-dependent normalization; `maximum_rrf` is an assumed maximum, and `rank_fragments` divides without clamping, so facet-injected hits can exceed 1.0 [lane, not executed] | `context.rs:163,882-890`; `pipeline.rs:388-391`; `ranking/mod.rs:281`; `facet_recovery.rs:430-500` |
| P1-3 | Recall depth/truncation is neither recorded nor reported; `saturated` dropped; adaptive depth is default-on | `pipeline.rs:526-567,551`; `context.rs:338` |
| P1-4 | Five divergent query tokenizers/anchor sets (different stopwords, substring vs split, different extension whitelists) — the same query means different things in ranking, IDF, TES and answerability | `ranking/mod.rs:204-222`; `ranking/query.rs:352-391`; `fragment_recovery.rs:800-870,936-942`; `answerability.rs:39-42,164-215`; `targeted.rs:365-368` |
| P1-5 | Flag ladder: 5 cap families, hidden prerequisites, presence-only parsing. `ZVEC_RAG_FRAGMENT_FLOW=0` **enables** fragment flow; answerability is a silent no-op without `FRAGMENT_RELEVANCE`; enabling TES silently drops entity/facet layers | `context.rs:243-262,611,791-792,980`; `fragment_recovery.rs:155-196`; `pipeline.rs:238` |
| P1-6 | Caps bound **actions**, not delivered items: a reserve clipped by earlier content is emitted as N labeled pieces. Measured on receipts: 369 `answerability:*` pieces over 165 cases, up to **5** in one case, **15 pieces < 32 B** (min 2 B) | `answerability.rs:29-30`; `fragment_recovery.rs:657-676`; measurement in §1 receipts |
| P1-7 | Displacement guard is partial: `max` instead of `sum` over evicted A0 items; a clipped A0 item counts as fully displaced (over-charge); evicted bytes/slots unmeasured; accepted reserves are inserted as `GlobalFill` in the trial so reserve-vs-reserve eviction is unguarded | `answerability.rs:526-563` |
| P1-8 | Provenance collapsed at `finish`: `selection_reason` is always `GlobalFill`; the real layer goes into free-form `coverage_group`, which is also the renderer's "selected surface" switch (one field, two meanings) | `fragment_recovery.rs:680-706`; `api/context.rs:556-561`; `zg-cli/src/render/context.rs:59-65` |

### P2 — acquisition/evidence debt (limits the ceiling; needs index work, not selector work)

| ID | Defect | Evidence |
|---|---|---|
| P2-1 | No Relation producer: every extractor returns `graph: None`; graph store is opened with `graph_enabled=false`; `FileGraphResult::default()` is the only writer input | `extraction/spi.rs:66-70`; `storage/store/mod.rs:231-235,513` |
| P2-2 | Excluded/unsupported is indistinguishable from absent: skipped paths get no `FileRecord`, manifest has no admission ledger, skip samples truncated at 20 | `pipelines/indexing/pipeline.rs:57,2625-2735`; `workspace/manifest.rs:15-23` |
| P2-3 | `FileRecord` lacks format/language and admission status (doc 11 §5.3 requires both) | `domain/source/file.rs:9-15` |
| P2-4 | Coverage is 9/57 code formats; the other 48 fall back to plain text with no symbols, silently | `extraction/code/adapter.rs:185-194`; `domain/source/format/catalog.rs` |
| P2-5 | No persisted Statistics record; tokenizer identity is a const `"jieba"` absent from the manifest; IDF exists only over the candidate pool and the scope is not labelled in output | `domain/index.rs:257-265`; `answerability.rs:458-483` |
| P2-6 | Incremental publication is in-place (mutate live index → rewrite manifest), not a generation swap; A7 holds for rebuild only | `pipelines/indexing/service.rs:593-619` |
| P2-7 | Hygiene: dead image path (`extraction/image.rs` vs text-only rejection `pipeline.rs:1301-1306`); ungated `eprintln!` on a budget path (`fragment_recovery.rs:648-651`); `direct_file` overlay runs *after* the budget authority with its own caps (`context.rs:265-287`); pack path resolved against process CWD (`context.rs:289`) so daemon/MCP can write different files; `DiffPlan` materializes all changed files | as cited |

## 4. Target contracts (the minimum set that makes doc 11 true)

Map each to a cut line in the existing pipeline (lane B §3): cut A after `normalize_context_request`, B after `collect_adaptive_recall`, C after fusion, D after ranking, E at `search_plan_to_context_items`, F at `select_*`.

- **C1 `InterpretedQuery`** (cut A): one tokenizer/stopword/anchor implementation; fields `original, hard_constraints, hints, aspects[], relation_intents[]`; explicit scope semantics decision (§8 Q1). Consumers receive it; nobody re-parses.
- **C2 `CandidateSet`** (cuts B/C): route provenance, per-route score, achieved depth, truncation flag, identity/range, **no budgets, no final rank**.
- **C3 `MatchSignals`** (cut D/E): relevance + aspect/anchor/declaration signals, fragment-level, no set-level displacement terms; ranking returns a *relevance-ordered* candidate list and nothing else.
- **C4 `AssemblyPlan`** (cut F): one budget owner for the whole request; layers declared as ordered rules over `CandidateSet` with explicit caps derived from the request budget (not from module constants); item/byte accounting measured **post-clip**; displacement accounting defined over bytes+slots, summed, with partial-overlap handling; minimum useful piece size to kill slivers.
- **C5 `Delivery`** (after F): `status ∈ {ok, partial, error}`, per-item `verification ∈ {verified, index_only, stale}`, gaps, truncation; transport renders only these fields — no transport-side filtering or silent field dropping.
- **C6 `Statistics`/admission ledger** (index side): persisted statistics record with `scope: corpus|pool`, tokenizer/version, generation; persisted bounded admission ledger (path, reason, generation) so excluded ≠ absent.

Design rules: no new model, no new datastore, no schema change in phase 1–3; if a field like corpus-DF is needed it is a separate, explicit format decision (doc 11 §5.4).

## 5. Phased plan

Estimates are rough engineering effort, **not** measured. Every phase ends at a gate; a failed gate stops the phase, it is not reinterpreted.

### Phase 0 — truth and freeze (docs only, no code) — ~0.5 day

1. Fix stale statements: doc 13 §4/§7 and doc 14 D-A5 (`be466fd` committed, not pushed); `REPORT-2.md:67` 864→927; answerability doc gains the flag prerequisite (P1-5).
2. Correct doc 11/14 claims that the code contradicts: graph sidecar is empty (P2-1); "existing 00–10 series" lives on `origin/docs/project-history-20261115` only; MCP capability description (P0-5).
3. Freeze this audit's measured baseline (§1) as the comparison point; keep it in the receipt root.

**Gate G0:** diff of docs contains no claim unsupported by code/receipt; baseline table reproduced by one command.

### Phase 1 — default-path contract hardening (behavior change → owner gate) — ~3–5 days

Scope: P0-1…P0-4, implemented additively.

1. Add explicit `budget: {max_bytes, max_items}` and `status` to the request/result DTOs; defaults preserve today's behavior (`budget: None` = current group limits).
2. Route the default selector through the same single budget owner used by the research path; keep `None` default until a measured decision.
3. Make the evidence-pack write path report failure (status + gap), not `let _`.
4. Add per-item integrity identity (sha/range) to transport text; separate "index activity" from "source drift" in the freshness line (P0-3).
5. Fix the MCP tool description to what the engine can deliver.

**Gate G1:** flag-off byte parity on the frozen 128 packs still holds when `budget: None`; new unit tests for budget accounting and status propagation; MCP/CLI snapshots updated; no default pack changes without an explicit owner-approved flag day.

### Phase 2 — contract extraction (pure refactor, zero behavior change) — ~1–2 weeks

Scope: C1–C3, P1-1/P1-2/P1-4/P1-8. Move file-decay/support bonuses out of ranking into assembly; one tokenizer module; ranking returns relevance + signals only; replace the env ladder with a resolved `SelectionPolicy` struct built once per request (env parsing stays as the *source*, with strict parsing and a warning on unknown combinations, so `=0` no longer enables anything).

**Gate G2:** 128-pack flag-off parity byte-identical; all 5 on-arms byte-identical to the current receipts (or every difference explained by a declared, pre-registered semantic change); `cargo test -p zg-engine --lib` green (currently 843/0/28, needs a cold rebuild first — see Gate A1 in the handoff).

### Phase 3 — observability, then re-measure (no behavior change) — ~3–4 days + 1 measurement run

Emit per request: per-layer `{candidates, accepted, bytes_pre/post_clip, rejected_reason}`, per-stage timings (including per-item stat/BOM/hash), pool depth and truncation, tokenizer id. Then one measurement run on the existing 240-case regression set to establish the post-refactor baseline.

**Gate G3:** overhead within noise on the existing paired-latency method; no pack changes.

### Phase 4 — quality work, split by bottleneck (research, evidence-gated)

Do **not** start more selector heuristics. Order:

- **4a Recall depth and selection (Rust and C#, 19 wrong-file cases).** The diagnostic above rules out admission/format/extraction and points at (i) the fused pool at the qualification depth, (ii) delivery under the 24 KiB cap, (iii) two granularity cases. Cheap first experiment: re-run only the 5 cases whose gold fragment had fused rank ≤ 200 with the *same* depth but a larger pack budget, to separate "not selected" from "selected but evicted". Any depth increase is a budget decision under §8 and needs its own measurement (the recorded `--limit 200` probe cost 4.1× wall for +4 assertions across 96 cases — do not generalize that to a targeted depth policy).
- **4b Assembly residual.** Two named causes only: `cov_floor_only` (35) and `rank_beyond_reserves` (27) in the receipt's 64-row listing (four non-H3 cohorts); the receipt's stage-level count is 131 in-pool opportunities with 74 recovered (≈57 left) — state which population a change targets before measuring. Add the sliver rule (P1-6) and the completed displacement accounting (P1-7) as *preconditions*, not as new score terms.
- **4c The two B64 losses.** `rust2` is cross-file; `csharp30` is same-file displacement of the fragment that carried the gold span — so the "reserve must share a file with gold" guard would not have prevented it. Redefine the guard as "never evict the only delivered fragment covering an asserted span region", then evaluate.

**Gate G4:** each change gets a frozen prereg, the 5 exposed cohorts as regression, and a **new** independent holdout before any promotion claim. Losses reported, never netted away.

### Phase 5 — promotion (owner) — not scheduled

Fresh holdout ≥ the size of holdout-3, resource envelope (RSS/PSS, indexing peak, cache), packaging/ABI/rollback, and a single-request agent-benefit evaluation (same agent, fair grep/read baseline). Doc 11 §10 gates.

## 5.1 Execution log — 2026-11-28 (Phase 0 + Phase 1)

Receipt: `~/.cache/zvec-grep/rag-arch-20261128/REPORT.md`; lane evidence in the same directory.

| Gate | Result | Evidence |
|---|---|---|
| A1 cold build of `be466fd` | PASS — exit 0, 14m18s, peak RSS 1.1 GB, release binary `59e99aa6…` | `parity_gate_a1.py`, `parity/SUMMARY.json` |
| A1 flag-off parity | PASS — **128/128** packs byte-identical (v3.1 32, H1 48, H3 48) | same |
| A1 lib suite | PASS — **843 passed / 0 failed / 28 ignored** (isolated `TMPDIR` outside `$HOME`) | test log |
| G0 docs truth | DONE — docs 11/13/14/15, `HANDOFF`, `REPORT-2.md:67` corrected | `phase0-docs-report.md` |
| Phase 4a diagnostic | DONE — 0 admission/format/index causes; recall depth + selection dominate | `phase4a-diagnostic.md` |
| G1 Phase 1 implementation | DONE — additive `budget`/`status`/`gaps`, one delivery choke point, pack-write gaps, MCP description corrected | `REPORT.md` §4 |
| G1 no-drift | PASS — `budget: None` keeps flag-off **128/128** and flag-on **240/240** packs byte-identical | `nodrift/SUMMARY.json` |
| G1 tests | PASS — engine 848/0/28, CLI 180+6, MCP 61 | test logs |

Known pre-existing flake: two `config::tests` fail when the lib suite runs in parallel because the temp workspace under `$HOME` meets the `~/.zvec-grep` symlink; reproduced on pristine `be466fd`, passes with `--test-threads=1`.

Deferred and why: P0-3 freshness text split (40 test occurrences, needs its own review), transport flag for the budget (owner Q2), and the Phase 2 contract extraction. No reindex, model change, default-flag change, push or deploy was performed.

### Phase 2a (done, uncommitted) — one resolved `SelectionPolicy`

`indexed_search/selection.rs`: every `ZVEC_RAG_*` switch is read once per request by `SelectionPolicy::from_env()`; values are parsed strictly (`1/true/yes/on` enable, `0/false/no/off/empty` disable, anything else disables with a warning), so `ZVEC_RAG_FRAGMENT_FLOW=0` can no longer *enable* fragment flow. Layer prerequisites and exclusive combinations are reported as warnings instead of silent no-ops (answerability without fragment relevance, facet source without fragment flow, TES exclusivity). The mode ladder, budgets, coverage cap and recovery options now come from the policy; `rank_rrf_only`, `no_diversity`, `facet_source_completion` and `direct_file_headers` use the same strict parser. Four unit tests cover strict values, mode precedence, prerequisites and budget clamping.

Gate (final source, binary `332826d0`): engine **853 passed / 0 failed / 28 ignored** (single-threaded); no-drift **off 128/128, on 240/240** byte-identical (`NODRIFT_OK`) — the refactor is behaviour-preserving.

### E1 — anchored acquisition (preregistered in `e1-anchored/PREREG.md`)

| Arm | 19 all-or-nothing cases | 240-case regression |
|---|---|---|
| A0 (frozen env + TES + answerability) | 0 assertions | 754 (reference) |
| D = A0 + `ZVEC_RAG_DIRECT_FILE_HEADERS=1` | **+11**, 9/19 gold files delivered (was 0) | **+19 net** (gained 20, lost 1) |

Only **8 of 240** hit vectors changed (7 gain, 1 loss: `B64-csharp15` −1). E1a, the first execution, returned exactly 0 on all 240 because `direct_windows` compared `X.cs` from the question against a bare-stem map; the unit tests only used bare stems. Fix (opt-in path only): `file_anchor_stem` strips a path prefix and a known source extension; a unit test now covers `Primary`, `Primary.cs`, `src/Primary.cs`.

Interpretation limits: exposed cohorts (regression evidence, not fresh validation); the gain is concentrated in questions that name a file (8/19 targets name none and are untouched); 6 of the 9 delivered files still hit zero assertions because the 1 KiB anchored window does not cover the asserted lines. Wall time was not measured validly (two jobs ran concurrently). No default changed.

### E2 — anchored window selection (negative, reverted)

Prereg: `e2-window/PREREG.md`; arms were the declaration window (E1b binary) vs a densest-identifier window inside the anchored file. Result: **773 = 773** assertions, 230 = 230 gold files, **0/240** changed hit vectors. The rule never fired — the question names a single identifier (the file/class) and the declaration region already covers it. Code and test reverted; the rejected diff is kept at `/tmp/e2-window.patch`. Conclusion: for the 6 "file delivered, zero asserted lines" cases the missing lever is *how much* of the anchored file is delivered (entity span or several windows) and what it displaces, not where a single 1 KiB window starts.

Follow-up fix (`3e63622`): `flag()` warned on unset variables (one warning per item in the dedupe path) and `context_item_dedupe_key` re-read the environment per item; unset is now silent and the flag is passed from a single read per selector.

### E3/E4 — anchored delivery size (opt-in `ZVEC_RAG_DIRECT_WINDOW_BYTES`, default 1024)

| Window | Hits (240) | Gained | Lost | Net |
|---|---:|---:|---:|---:|
| 2048 | 789 | 16 | 0 | +16 |
| 4096 | 809 | 41 | 5 | +36 |
| 4096 + displacement guard | 786 | 13 | 0 | +13 |

2048 passes the gate with zero losses; 4096 buys +20 more assertions for one 5-assertion loss
(`v31/H3C04`, pure budget displacement — the anchored file already had three delivered regions). The
"shrink when the file already has a delivered region" guard is dominated and was reverted. Default stays
1024; nothing here is promoted.

### Phase 2b/3 — selection diagnostics (done, `e8ae221`)

`ContextDiagnostics.selection` now carries the resolved mode, budgets, `candidates`, `selected`,
per-group `recall_depth`, `depth_truncated`, the enabled `layers` and the policy `warnings`; `--trace`
prints one `selection:` footer line. Gates: engine 854/0/28, CLI 180, MCP 61, no-drift off 128/128 and
on 240/240 byte-identical. Additive only — pack bytes and defaults unchanged.

Remaining: Phase 2c (single tokenizer/anchor module) is a behaviour-sensitive refactor across five
tokenizers and is left for a dedicated change with its own parity evidence; Phase 5 promotion needs a
fresh holdout and an owner decision.

### Phase 2c — shared tokeniser (experiment branch, not merged)

Branch `experiment/rag-single-tokenizer` @ `3b79c87` (descendant of `e8ae221`, local only). Three
byte-identical `query_terms` copies and two identifier scanners now live in `indexed_search::text`, with
thin wrappers left at each call site. Two tokenisers stay separate on purpose and are documented:
`facet_recovery` keeps `-` inside words, and `answerability::tokens` expands ASCII runs into a set of
whole-token plus snake/camel parts.

Evidence: packs byte-identical on the full gate (off 128/128, on 240/240), engine 859/0/28 (five new
tests for the shared tokeniser), CLI 180, MCP 61. Merge with `git merge --ff-only
experiment/rag-single-tokenizer` once reviewed; no behaviour change is expected.

### P2-7 and P1-7 — done and measured (`5958f9d`, receipt `p17-accounting/RESULTS.md`)

P2-7: relative `ZVEC_RAG_EVIDENCE_PACK_FILE` resolves against the workspace root (not the process CWD),
and the ungated `eprintln!` on the companion budget path is now `tracing::debug!`. No-drift 128/128 and
240/240 byte-identical.

P1-7 measured twice and **reverted both times**: charging evicted A0 evidence by `sum` (−10 assertions)
and keeping `max` but fixing only the clip over-charge and reserve protection (−2) both make the delivered
packs worse. The lenient guard is doing real work: the reserve's value proxy understates what those head
items were worth. The remaining formulation needs evidence-valued displacement and a fresh holdout.

### 2c before/after merge measurement

base `e8ae221` = 773 hits; branch `3b79c87` = 773 hits; **0/240** cases changed hit vector, packs
byte-identical. Merging is quality-neutral by measurement, not by assumption.

### Level-2 holdout (fresh corpus) — first result: the stack does **not** generalise yet

Frozen dataset `~/.cache/zvec-grep/holdout-l2-20261128/` (corpus `zvec-grep@7a2d1ba`, 302 `.rs`, index
302/302 files, 7,105 entities, 12.4 s; benchmark 60 cases / 200 assertions, freeze `cfb094fa`; gate 40,
reserve 20 untouched). Gate partition, 132 assertions:

| Arm | Before the ambiguity fix | After |
|---|---:|---:|
| base env (fragment selection, 24 KiB) | 124 | 124 |
| + TES / + answerability / + anchored, each alone | 124 | — |
| all three, window 1024 / 2048 / 4096 | **120 / 120 / 120** | **124 / 124 / 124** |

The whole deficit was one case whose question names `pipeline.rs`, a stem that exists in several
directories; the anchor picked the first path alphabetically and displaced the answering item. Fix
`8990446` (ambiguous stems never anchor) restores parity, so on a fresh corpus the research stack is
**neutral**, not positive. The +19/+16/+36 measured on the exposed 240 do not transfer.

### Anchorless cases — anatomy (read-only, `anchorless-analysis-20261128/RECEIPT.md`)

- 7/8 anchorless cases have a gold fragment **in the depth-200 pool** (rank 38–698) and deliver nothing:
  the 24 KiB budget is exhausted before that rank in every one of them.
- 1/8 (`rust20`) is a genuine acquisition hole: absent at depth 200, first appears at pool rank 1297 at
  depth 800.
- Removing the answerability reserve does not deliver the gold file in any of the four cases tested.
- Question signals: anchorless questions have **no file token**, more multi-clause phrasing (4/8 vs 0/11)
  and bare lowercase subjects (`unwrap`, `fmt`, `main`, `arg`) instead of camel/snake identifiers.
- Candidate rank signals, measured only for *coverage* (not precision): definition site unique in the
  corpus 2/8; definition site in ≤5 files 3/8; gold file carries ≥2 question terms in one function body
  4/8; gold-path token in question 3/8.

⇒ The operative lever is **rank position inside the first ~20–60 fragments**, not depth, not admission
policy, and not the reserve. Any next quality experiment must move evidence up in rank (or raise the byte
budget under an owner decision) rather than add another selection layer.

## 6. Acceptance gates summary

| Gate | Evidence required |
|---|---|
| G0 | docs corrected, baseline reproducible |
| G1 | `budget:None` parity, status/verification tests, transport parity |
| G2 | parity + full lib suite + declared diffs only |
| G3 | instrumentation present, no pack delta, overhead within noise |
| G4 | prereg + regression cohorts + new holdout, losses shown |
| G5 | resource envelope + packaging + one-request agent benefit |

## 7. Lane corrections (review, not trust)

- Lane C D3 said "missing/unreadable ⇒ Fresh". Re-read: `NotFound`/`NotADirectory` ⇒ `PossiblyStale` (`context.rs:1122-1137`); only other IO errors default to `Fresh`. The real defect is narrower (no re-hash on metadata match, and a permission error reads as fresh).
- Lane C D2 said MCP "drops the verification signal" and cited `rg_format.rs`. **Rejected:** the search tool formats through `search_format::format_search_result`, which emits a `freshness:` line, the shared status block and per-item `status: possibly_stale` (`zg-transport-mcp/src/search_format.rs:20-52`, `zg-cli/src/render/context.rs:122-123`). `rg_format.rs` is the managed-ripgrep renderer. What remains true is narrower: no sha/range/citation identity in transport text, and the over-signal in P0-3.
- Lane C D6 (delivered items > cap) was INFERRED from code; it is **confirmed empirically** on receipts: max 5 labeled pieces in `H3R11`, 15 pieces < 32 B.
- Lane B's "no BLOCKER" is accepted for retrieval separability; P0 items are contract-level, not retrieval-level.

## 8. Owner decisions required

| # | Question | Recommendation |
|---|---|---|
| Q1 | Is a filename mention a hard scope restriction or a hint? | hint by default; explicit `scope` field for restriction (matches current soft behavior, avoids suppressing cross-file evidence) |
| Q2 | May the default `zg query` path gain a byte/item budget? | add the field now, keep `None` default; measure before any flag day |
| Q3 | Do we add corpus-scope statistics (corpus DF) to the index? | not before 4a proves the pool-scope IDF is the binding constraint; it is a format decision |
| Q4 | Is a persisted admission ledger acceptable (index growth, schema)? | yes, bounded (path+reason+generation), needed to satisfy §5.1 |
| Q5 | Do we keep the graph sidecar or delete it? | keep the store, delete the *claim*: no producer until a language adapter emits relations end-to-end |
| Q6 | Promotion thresholds (quality/cost/platform) | owner freezes before Phase 4b, not after |

## 9. First three actions (in order)

1. **Gate A1 from the handoff:** cold rebuild of `be466fd` + full lib suite + 128-pack parity on a quiet host. Nothing in this plan is safe to start on an unqualified binary.
2. **Phase 0 doc truth** (P0-5 particularly: the MCP description is what agents read today).
3. **Phase 1 DTO design note** (budget/status/verification fields) for owner review — no code until Q2 is answered.

## Appendix — evidence index

- Lanes: `~/.cache/zvec-grep/rag-arch-audit-20261128/laneA-acquisition.md`, `laneB-query-matching.md`, `laneC-assembly-delivery.md`.
- Baseline receipts: `~/.cache/zvec-grep/rag-answerability-20261128/{PORT-QUALIFICATION.md,REPORT-2.md,artifacts/*.json,port/runs-*}`.
- Handoff: `HANDOFF-20261128-NEXT.md` (this line's state, defects D1–D8, gates A1–A6).
