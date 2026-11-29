# R4 benchmark-validity corrections — review bundle (2026-11-21)

Base `43565f5` → HEAD `1e72cdf959472e23e7aba75bdea8b93965f71a7e` (branch `work/r4-evidence-representation-20261119`, unpublished).

Read in this order:

1. `docs/r4-benchmark-validity-corrections-20261121.md` — the seven findings,
   before/after reproductions, the three-layer grading model, evidence.
2. `tools/r4_grade.py` — structural / semantic / formal separation, C5 gap
   semantics, fail-closed provenance.
3. `tools/r4_tool_schema.py` — strict tool, plan and answer schemas + validator.
4. `tools/r4_bench_driver.py` — plan transports, question identity, terminal
   answer contract, freezing and binding.
5. `tools/r4_bench_driver_selftest.py` (76 checks) and `tools/r4_grade_selftest.py`
   (32 fixtures) — run them; they are self-contained.
6. `receipts/three-arm-summary.json`, `receipts/RECONCILIATION.json` — the 36
   synthetic runs and the reconciliation computed from raw receipts only.
7. `git/changes.patch` — implementation diff since the previous checkpoint.

Sanitized: no corpus source, no gold text, no answers, no credentials. Identifier
names and hashes remain, since provenance without them is unverifiable.

Reproduce:

```
cargo test -p zg-r4-adapter                      # 45 contract tests
python3 tools/r4_grade_selftest.py <corpus> <tmp>                       # 32 checks
python3 tools/r4_bench_driver_selftest.py <adapter-bin> <corpus> <tmp>  # 76 checks
```
