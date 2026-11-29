# Subagent report — RAG answer-evidence audit

## Implemented

Completed the bounded read-only audit at base HEAD `3178c8fcba40697054ed564c31a6c1be200dda3c`.

Assigned exactly one primary loss stage to all **33 missing semantic assertions** in the nine primary incomplete cases. Audited TES activation, wrong-target selection, correct-target insufficiency, index-versus-recall, ranking configuration, and budget selection with source/trace/code evidence.

## Changed files

Repository files changed: **none**.

Required audit artifacts written:

- `/home/masis/.cache/zvec-grep/rag-answer-evidence-audit-20261127/ROOT-CAUSE-MATRIX.json`
- `/home/masis/.cache/zvec-grep/rag-answer-evidence-audit-20261127/PIPELINE-AUDIT.md`
- `/home/masis/.cache/zvec-grep/rag-answer-evidence-audit-20261127/DIAGNOSTIC-RECEIPTS.json`
- `/home/masis/.cache/zvec-grep/rag-answer-evidence-audit-20261127/SUBAGENT-REPORT.md`

Supporting audit-only extraction/validation receipts are in the same external audit root, including `VALIDATION.json` and `inputs-after-audit.json`.

## Key findings

| Primary stage | Count | Percent |
|---|---:|---:|
| `absent_from_index` | 7 | 21.2% |
| `present_index_not_recalled` | 8 | 24.2% |
| `recalled_dropped_before_context_pool` | 0 | 0.0% |
| `in_pool_ranked_too_low` | 3 | 9.1% |
| `in_pool_lost_budget_or_diversity` | 13 | 39.4% |
| `selected_span_clipped_or_insufficient` | 0 | 0.0% |
| `wrong_target_displaced_baseline` | 2 | 6.1% |
| `unproven` | 0 | 0.0% |

- **23 rows are proven; 10 are likely.** The likely rows are seven H3R10 index-absence rows and three H3C05 rank/order rows whose exact later-loop rejection is not exposed by frozen traces.
- The prior 15 pool-absent assertions split into **7 likely index absences** and **8 proven recall losses**. Exact post-hoc probes retrieve `default_missing_value`, Rust dummy `from_arg_matches`, and C# `GenEmployeeTotalByOrgQuery`, proving those eight are indexed.
- **No assertion was lost between fusion and `context_group_items`.**
- **H3R03 no activation** is a false global early return: filename-derived `help_template` is treated as a function anchor and is already present globally as `command.rs::help_template`.
- **H3R09 and H3C09 no activation** result from no filename/strong-identifier/evidence-facet anchors.
- **H3R16 no activation** results from camel-case `FromArgMatches` failing the case-sensitive raw-symbol and path/facet tier gates; its evidence is also absent from the original pool.
- **H3C03 wrong-target displacement** is proven: two non-answer filename targets consume both reserve slots and TES loses two assertions that C0 covered.
- **H3C11 correct-target insufficiency** is wrong-fragment choice, not selected-span clipping or target caps: TES selects the editor tail [6547,8362), while status evidence is in other pool fragments. Only one target is selected and it is below 2 KiB.
- **H3R15 correct-target insufficiency** is recall: the missing `default_missing_value` function is indexed but not recalled by the original query.
- `ZVEC_RAG_RANK_RRF_ONLY=1` makes fragment rank approximately 98% normalized RRF plus 2% term coverage and removes symbol/definition bonuses. This is a frozen configuration effect/ranker limitation, not a proven defect in RRF itself.
- Thirteen assertions are directly explained by the 24 KiB rank-only budget; the final packs have less space than the minimum covering candidate.
- Controls confirm that wrong-target labels do not always imply semantic harm: H3R02 and H3C04 remain complete despite wrong targets. H3C16 shows a correct SQL target recovering evidence. The prior raw query-overlap rerank remains NO-GO and should not be iterated.

## Validation

- `python3 build_matrix.py`: passed; 33 unique rows and stage totals validated.
- `python3 build_receipts.py`: passed; 13 diagnostics recorded with exact argv/environment/output hashes.
- `python3 validate_audit.py`: passed; matrix rows exactly match benchmark TES miss vectors, every assertion byte span matches source text, all stages/confidence values are valid, all diagnostic outputs exist, and all diagnostics used `--refresh off`.
- `python3 -m json.tool` on both JSON deliverables: passed.
- `sha256sum` reverified the expected benchmark, binary, and workspace manifest identities.
- `git rev-parse HEAD`, `git status --porcelain`, and `git diff --cached --name-only`: HEAD unchanged, no staged files, only the pre-existing untracked rerank plan remains.
- Thirteen read-only baseline diagnostics were run; exact commands and conclusions are in `DIAGNOSTIC-RECEIPTS.json`. No latency or quality measurement is claimed from them.

## Remaining uncertainty / risks

1. **H3R10 index absence is likely, not proven.** Both `clap_complete/src/env` files are absent from all path-bearing frozen stages and all path-filtered lexical probes miss, including positive-control terms. Direct native file/entity enumeration is still required to prove zero entity coverage and identify the indexing cause.
2. **H3C05’s exact later-loop rejection is unproven.** The answer fragment is in the pool and smaller than final free space, but frozen traces do not expose candidate novelty/incremental filtering after the first target.
3. **Native read caches changed.** The two Proxima read caches changed during permitted `--refresh off` reads, matching known prior behavior. They were not restored because restoration would mutate the index. No source, model, or workspace-manifest hash changed.
4. The older benchmark-root snapshot differs from current later analysis/report artifacts outside corpus/index/model; this audit did not write them and lacks a before-audit snapshot to date that drift.
5. High-limit diagnostics alter recall depth/ranks and are used only for attribution, not quality comparison.

## Recommended next step

Independent reviewer should check the 33-row matrix and receipts. If accepted, first perform the still-read-only H3R10 entity enumeration; then preregister one minimal arm at a time, starting with either proven identifier recall or TES target safety. Do not combine arms, raise caps, reindex, or use gold at runtime without separate authorization.

```acceptance-report
{
  "criteriaSatisfied": [
    {
      "id": "criterion-1",
      "status": "satisfied",
      "evidence": "All 33 missing assertions in the nine primary cases have exactly one allowed primary stage, secondary causes, trace/diagnostic evidence, file:line code references, confidence, and a minimal non-runtime-gold fix direction. Scope remained read-only in the repository."
    },
    {
      "id": "criterion-2",
      "status": "satisfied",
      "evidence": "ROOT-CAUSE-MATRIX.json, PIPELINE-AUDIT.md, and DIAGNOSTIC-RECEIPTS.json were written and validated. validate_audit.py passed row completeness, source-byte spans, stage values, diagnostic outputs, HEAD, status, and staged-file checks."
    }
  ],
  "changedFiles": [
    "/home/masis/.cache/zvec-grep/rag-answer-evidence-audit-20261127/ROOT-CAUSE-MATRIX.json",
    "/home/masis/.cache/zvec-grep/rag-answer-evidence-audit-20261127/PIPELINE-AUDIT.md",
    "/home/masis/.cache/zvec-grep/rag-answer-evidence-audit-20261127/DIAGNOSTIC-RECEIPTS.json",
    "/home/masis/.cache/zvec-grep/rag-answer-evidence-audit-20261127/SUBAGENT-REPORT.md"
  ],
  "testsAddedOrUpdated": [],
  "commandsRun": [
    {
      "command": "python3 /home/masis/.cache/zvec-grep/rag-answer-evidence-audit-20261127/build_matrix.py",
      "result": "passed",
      "summary": "Generated 33 unique assertion rows; stage totals sum to 33."
    },
    {
      "command": "python3 /home/masis/.cache/zvec-grep/rag-answer-evidence-audit-20261127/build_receipts.py",
      "result": "passed",
      "summary": "Recorded 13 read-only diagnostics with exact argv, environment, output paths, and hashes."
    },
    {
      "command": "python3 /home/masis/.cache/zvec-grep/rag-answer-evidence-audit-20261127/validate_audit.py",
      "result": "passed",
      "summary": "Validated matrix completeness, assertion source bytes, schemas, diagnostic outputs, HEAD, repository status, and no staged files."
    },
    {
      "command": "python3 -m json.tool ROOT-CAUSE-MATRIX.json && python3 -m json.tool DIAGNOSTIC-RECEIPTS.json",
      "result": "passed",
      "summary": "Both required JSON artifacts parse successfully."
    },
    {
      "command": "sha256sum baseline-zg benchmark.json rust-manifest.json csharp-manifest.json",
      "result": "passed",
      "summary": "Benchmark, binary, and both workspace manifests match expected frozen identities."
    },
    {
      "command": "git rev-parse HEAD; git status --porcelain; git diff --cached --name-only",
      "result": "passed",
      "summary": "HEAD unchanged at 3178c8f; only pre-existing untracked plan; no staged files."
    },
    {
      "command": "13 baseline zg read-only diagnostics with --refresh off (exact commands in DIAGNOSTIC-RECEIPTS.json)",
      "result": "passed",
      "summary": "All returned rc=0; used only for index-vs-recall and activation attribution, not latency or quality measurement."
    },
    {
      "command": "initial zg --help and --build-info with inherited observability environment",
      "result": "failed",
      "summary": "Rejected before any index query by ZG.OBSERVABILITY.CONFIG; later inspection used the sanitized frozen environment."
    }
  ],
  "validationOutput": [
    "validation=passed; matrix_rows=33; proven=23; likely=10; diagnostics=13",
    "repository_head=3178c8fcba40697054ed564c31a6c1be200dda3c; staged_files=[]",
    "Stage counts: absent_from_index=7, present_index_not_recalled=8, recalled_dropped_before_context_pool=0, in_pool_ranked_too_low=3, in_pool_lost_budget_or_diversity=13, selected_span_clipped_or_insufficient=0, wrong_target_displaced_baseline=2, unproven=0"
  ],
  "residualRisks": [
    "H3R10 index absence is likely rather than proven; direct native entity enumeration is still needed.",
    "H3C05 exact post-first-target rejection is not exposed by frozen traces.",
    "Two native Proxima read caches changed during allowed --refresh off reads; no source/model/workspace-manifest hash changed.",
    "Diagnostics do not establish latency or quality effects."
  ],
  "noStagedFiles": true,
  "diffSummary": "No repository diff. Wrote the three required audit deliverables plus the authoritative subagent report and supporting external-only validation receipts.",
  "reviewFindings": [
    "no blockers"
  ],
  "manualNotes": "Gold was used only for post-hoc evaluation and probe selection. No runtime gold feature, implementation, tuning, reindex, commit, merge, push, deploy, daemon change, benchmark, or latency campaign was performed."
}
```
