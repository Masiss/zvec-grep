# R4 integrity gate — review bundle (2026-11-21)

Base `77e681e` → HEAD `fbd3557b42051dca12cef2b285454c8dccea7a38` (branch `work/r4-evidence-representation-20261119`, unpublished).

Read in this order:

1. `docs/r4-integrity-gate-20261121.md` — findings, fixes, negative controls,
   failure-injection receipts, gate matrix, owner decisions still open.
2. `tools/r4_grade.py` — `evaluate_semantic()` is the semantic contract:
   registry authority, input binding, judgement consistency, formal eligibility.
3. `tools/r4-adapter-lib.rs` and `tools/source.rs` — read accounting at the I/O
   boundary (`note_source_read`, observed assembly/revalidation, the
   `read_accounting_mismatch` guards).
4. `tools/evidence.rs` / `tools/surface.rs` — the additive observed variants.
5. `tools/r4_grade_selftest.py` (46 checks) and `tools/r4_bench_driver_selftest.py`
   (79 checks) — self-contained; run them.
6. `receipts/three-arm-summary.json` and `receipts/plan-chain-and-verdicts.json`
   — 36 synthetic runs, sanitized: no source content, only identities, counters
   and verdicts.
7. `git/changes.patch` — the delta since the previous checkpoint.

Deliberately absent: the frozen corpus, frozen packs with content, gold spans
text, benchmark answers, credentials.
