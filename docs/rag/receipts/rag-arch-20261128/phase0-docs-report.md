# Phase 0 (docs truth) — change report

**Date:** 2026-11-28
**Scope:** docs only, per plan `docs/rag/15-RAG-ARCHITECTURE-AUDIT-AND-IMPLEMENTATION-PLAN.md` §5 Phase 0.
**Not done (by instruction):** no code edits, no cargo/build/zg, no commit/push/reindex.

## 1. Change table

| File | Line(s) after edit | Old statement | New statement | Evidence used |
|---|---|---|---|---|
| `docs/rag/13-RAG-ANSWERABILITY-20261128.md` | 37 | "…branch `work/recover-rag-evidence-20261126`, base `088fa23`, **uncommitted at report**. Checkpoint commit recommended in subsequent discussion, not observed as completed." | "…base `088fa23`. At report time the candidate was uncommitted. The checkpoint is now committed locally as `be466fd` (`research(rag): add opt-in answerability reserve with displacement guard`, 2026-11-28) and is **not pushed**." | `git -C /home/masis/src/zvec-grep-rust-rag-20261126 show --stat be466fd` (4 files, +897/−7); `git branch -vv` shows `work/recover-rag-evidence-20261126` @ `be466fd` `[origin/...: ahead 6]`; `git branch -r --contains be466fd` → empty (not pushed) |
| same | 45 (new paragraph after the §4 table) | (absent) | "`ZVEC_RAG_ANSWERABILITY_RESERVE` is a silent no-op unless `ZVEC_RAG_FRAGMENT_RELEVANCE=1` (or `ZVEC_RAG_FRAGMENT_SELECT_V2=1`) is also set, because `fragment_budget_select` only runs in that branch (`pipelines/indexed_search/context.rs:251-253`)." | `rust/crates/zg-engine/src/pipelines/indexed_search/context.rs:251-254` (`else if FRAGMENT_RELEVANCE || FRAGMENT_SELECT_V2 { fragment_budget_select(...) }`); `fragment_budgets()` defaults 64 items / 24 KiB at `context.rs:596-607` |
| same | 81 | "- `rust/docs/answerability-reserve-20261128.md` (reported uncommitted)." | "- `rust/docs/answerability-reserve-20261128.md` (inside commit `be466fd`, not pushed)." | `git show --stat be466fd` lists `rust/docs/answerability-reserve-20261128.md` (+164) |
| same | 87 (new paragraph in §7) | (absent) | "The [11] / [14] claims about typed relations are not met today: no extractor emits a `FileGraphResult` (`extraction/spi.rs:66-70`), and `IndexStore::open` opens the graph store with `graph_enabled = false` (`storage/store/mod.rs:231-235`)." | `extraction/spi.rs:66-70` ("every other source kind returns `None`"); grep `graph: Some(` / `graph = Some` in `zg-engine/src` → 0 hits; `extraction/code.rs:51,66,71,90,98,104,123,128` and `extraction/service.rs:39,44,49` all set `graph: None`; `storage/store/mod.rs:231-235` `Self::open_with_graph(options, false)`; `:288` "Current extractors produce no graph" |
| `docs/rag/14-ARCHITECTURE-ALIGNMENT-AND-DECISIONS.md` | 13 | D-A5 "Advisor recommends; completion not confirmed" | D-A5 "Committed locally as `be466fd` (2026-11-28); **not pushed**" | as row 1 |
| same | 27 | "Existing capability only; evaluate specific missing data before adding storage" | "Store exists, no producer, no data; do not infer existing capability" | as row 4 |
| same | 63 (new paragraph in §5) | (absent) | "[15 — RAG architecture audit and implementation plan](15-…) maps this matrix to actual code and sequences the work. The 00–10 series referenced above is not in this tree; it lives only on branch `origin/docs/project-history-20261115` (as `docs/project-history/00-START-HERE.md` … `10-REVIEW-AND-VERIFICATION.md`)." | `git ls-tree -r --name-only origin/docs/project-history-20261115` → `docs/project-history/00-START-HERE.md` … `10-REVIEW-AND-VERIFICATION.md`; branch absent from current tree |
| `docs/rag/11-PRODUCT-ARCHITECTURE-SPEC.md` | 39 (§3) | "Existing graph sidecar may support typed relationships; coverage and freshness must be established. [P2–P5]" | same + "No extractor currently emits relation records and the store opens disabled, so typed relationships are a target, not an existing capability." | as row 4 |
| same | 139 (§8) | "Source pack \| 24,576 actual source bytes / 64 items (current experimental cap)" | "…(current experimental cap) — enforced only with `ZVEC_RAG_FRAGMENT_RELEVANCE` (or `ZVEC_RAG_FRAGMENT_SELECT_V2`); the default indexed-search path applies group limits (`DEFAULT_CONTEXT_LIMIT` 10, `DEFAULT_CONTEXT_TOTAL_LIMIT` 30) and no byte cap" | `context.rs:244-259` (byte cap only inside `fragment_budget_select`); `context.rs:32-33` constants; `context.rs:383-391` `context_group_limit`; `context.rs:831-891` default `select_and_rank_context_items` has no byte accounting |
| `~/.cache/zvec-grep/rag-answerability-20261128/REPORT-2.md` | 67 | "All five cohorts (240 cases, 864 assertions; every cohort run before its policy" | "All five cohorts (240 cases, 927 assertions — earlier 864 figure was stale; every cohort run before its policy" | `RESULTS.json` sums: v3.1 159 + B64 192 + H1 192 + H2 192 + H3 192 = **927** (`port/runs-on-*/RESULTS.json`, `sum(rows[].semantic_assertions)`); the table's own total row already said 927 |
| `HANDOFF-20261128-NEXT.md` | 94–100 (new §4 note) | (absent) | "Attribution nuance (verified): the `answerability:tierN:kind` label **is** present in the compressed traces (`context_selected` rows carry `coverage_group=answerability:tier{1,2}:{aspect,declared}`; 369 labeled pieces over 165 of the 240 on-arm cases, max 5 pieces in one case because one reserve is clipped into several pieces, 15 of them < 32 B). So the pack-schema decision is a convenience for receipts, not evidence loss." | recomputed over `port/runs-on-*/*/trace.jsonl.zst`: 369 `context_selected` rows with `coverage_group` prefix `answerability`; 165 distinct cases; `collections.Counter` max = 5 (`runs-on-H2/SR24`, `runs-on-v31/H3R11`); content-range sizes: 15 of 369 `< 32` B (min 2) |
| same | 129–132 (§5 item 4) | "**2 B64 displacements** (`rust2`, `csharp30`) — same class: reserve from a different file, `cov_new = 0`." | "**not the same class**. `rust2` is cross-file: A0 evicts `clap_derive/src/derives/subcommand.rs` 1816–3515 and the reserves come from `into_app.rs` + `value_enum.rs`. `csharp30` is same-file: A0 evicts `OrganizationMany.cs` 494–1962 and the reserves come from the same file at 11082–11691 and 11691–13373." | diff of `rag-blind-b64-20261127/run/<case>/pack.json` (A0) vs `port/runs-on-B64/<case>/pack.json`; `batch.json` gold spans: `rust2` `subcommand.rs` 999–1814 + 1816–5285; `csharp30` `OrganizationMany.cs` 494–2409 |
| same | 154–159 (§6 A4) | "guard the B64 displacement class (require the reserve to share a file with an asserted gold span, or `cov_new ≥ ε`)" | "guard the class that actually loses evidence — never evict the only delivered fragment covering an asserted span region. A 'reserve must share a file with an asserted gold span' rule would not have prevented `csharp30`, whose reserves are in the same file as the evicted gold span." | as above (`csharp30` reserves 11082–13373 are in the same file as the evicted 494–1962 gold span) |
| same | 183 (§8 Benchmarks) | "`benchmark-holdout{,2,3}.json` (=`d89d98fa…`)" | "`benchmark-holdout.json` (`0f91740e…`), `benchmark-holdout2.json` (`133d24e9…`), `benchmark-holdout3.json` (`d89d98fa…`)" | `sha256sum` of the three files = `0f91740e6ede…`, `133d24e90c3c…`, `d89d98faf5c3…`; identically recorded as `RESULTS.json.benchmark_sha256` in `runs-off-H1` / `runs-on-H2` / `runs-off-H3` |

## 2. Corrections adjusted or refused (evidence did not support the literal instruction)

1. **C2 "10 per group, 30 total" written as constants, not as the paraphrase.** Code applies
   `DEFAULT_CONTEXT_LIMIT = 10` **per group only when `group_count <= 3`**; for more groups it is
   `ceil(DEFAULT_CONTEXT_TOTAL_LIMIT / group_count)` (`context.rs:383-391`). The doc now cites
   `DEFAULT_CONTEXT_LIMIT` 10 / `DEFAULT_CONTEXT_TOTAL_LIMIT` 30 rather than asserting a flat
   "10 per group, 30 total", which would be wrong for >3 query groups. The substantive claim
   (default path = group limits, no byte cap) is unchanged.
2. **Dropped the `cov_new = 0` clause from HANDOFF §5 item 4.** I verified the pack diff (evicted
   and added items) but not `cov_new` values for the two cases, so that clause was not restated.
3. **Not touched (outside the listed corrections, but now demonstrably stale — needs a follow-up
   decision):**
   - `docs/rag/13` §5: "240 cases / **927 assertions** as reported (different denominator from
     offline 864; unresolved, no direct comparison across versions)" — after correction D, 864 is a
     stale line, not a different denominator.
   - `docs/rag/14` §4 open question "Why offline 864 vs binary 927 assertions? | Denominator/
     version mismatch".
   - `docs/rag/13` §4 table row still says `+42 lines`; `git show --stat be466fd` gives
     `fragment_recovery.rs | 48 +-` (+48/−7, net +41). This is HANDOFF D8/A3, not in my task list.
   I did not edit these three because they were not in the authorized correction list; they need
   one more surgical pass (or explicit authorization).

## 3. Repo diff

`git diff --stat` (tracked files) shows **only pre-existing modifications, none of them mine**:

```
 rust/crates/zg-engine/src/storage/mod.rs  |  1 +
 rust/crates/zg-engine/src/storage/zvec.rs | 13 +++++++++++--
 2 files changed, 12 insertions(+), 2 deletions(-)
```

All four repo files I edited are untracked in the main worktree (they were before this task):

```
?? HANDOFF-20261128-NEXT.md
?? docs/rag/11-PRODUCT-ARCHITECTURE-SPEC.md
?? docs/rag/13-RAG-ANSWERABILITY-20261128.md
?? docs/rag/14-ARCHITECTURE-ALIGNMENT-AND-DECISIONS.md
```

`git diff --cached --stat` → empty (nothing staged). Research worktree untouched (`git -C
/home/masis/src/zvec-grep-rust-rag-20261126 status --short` shows only its pre-existing doc
changes). One external receipt edited: `~/.cache/zvec-grep/rag-answerability-20261128/REPORT-2.md`
line 67 (no backup file left behind; original line quoted in §1).
