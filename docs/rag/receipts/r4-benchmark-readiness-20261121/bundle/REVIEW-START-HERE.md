# R4 benchmark readiness — review bundle (2026-11-21)

Base `eda88b1` → HEAD `9d1487a6a6045d74277b508db5d836836f5a8c1a` (branch `work/r4-evidence-representation-20261119`, unpublished).

Read in this order:

1. `docs/r4-benchmark-readiness-20261121.md` — verdict, defects, grading
   implementation and limits, receipts, gates, blockers, next action.
2. `git/changes.patch` — implementation diff for the adapter and harness.
3. `tools/r4_grade.py` — independent C1–C6/C3 grader (own process).
4. `tools/r4_tool_schema.py` — strict schema source of truth + validator.
5. `tools/r4_bench_driver.py` — plan generation, freezing, grading delegation.
6. `tools/r4_grade_selftest.py`, `tools/r4_bench_driver_selftest.py` — fixtures
   and end-to-end acceptance checks (run them, they are self-contained).
7. `receipts/three-arm-summary.json` + `receipts/RECONCILIATION.json` — raw
   36-run receipts and the reconciliation computed only from them.
8. `docs/r4-three-arm-preregistration-20261120.md` §6c — what changed and why,
   with the frozen targets untouched.

Contents are sanitized: no corpus source, answers, gold spans text, credentials
or endpoint secrets. Identifier names and hashes remain, since provenance
without them is unverifiable.

Reproduce:

```
cargo test -p zg-r4-adapter                     # 38 contract tests
python3 tools/r4_grade_selftest.py <corpus> <tmp>        # 15 fixture checks
python3 tools/r4_bench_driver_selftest.py <adapter-bin> <corpus> <tmp>  # 38 checks
```
