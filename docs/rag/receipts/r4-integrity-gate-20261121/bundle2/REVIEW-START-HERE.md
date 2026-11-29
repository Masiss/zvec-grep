# R4 integrity gate — re-review bundle (2026-11-21)

Base `77e681e` → HEAD `6b89f8e15c152f2f3de36900f1e94a9fa6b25e42`. This is the corrected snapshot after the first
independent review (DeepSeek Flash 4.1 High, thinking=high). Only sanitized
artifacts: no corpus, no pack content, no answers.

Focus for this pass, in `git/changes.patch`:

1. `r4_grade.py::evaluate_semantic` — judgement lists are mandatory, coverage is
   compared to the claim count, `claims_reviewed` comes from the validated
   judgement, `formal_eligible` requires `source == "frozen-case"`.
2. `r4_grade.py::analyse_steps` — required-step coverage uses only citations the
   grader validated (`_validated_citations`).
3. `lib.rs` — plan `executed_sha256` in the pack; `pending_admitted_ops` guard;
   `pending_over` terminal on any path; facts records before the open; verify
   merges boundary reads before the containment check.
4. `r4_bench_driver.py::drive` — plan chain check for any plan, invalid primary
   control when arm-b has no plan identity, canonical executed-plan digest.
5. `run` receipt layout — `without_evaluator` / `with_fixture_evaluator` kept as
   separate records; the summary is derived from rows (see
   `receipts/three-arm-summary.json` → `summary`).
