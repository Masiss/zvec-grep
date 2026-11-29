# R4 semantic evaluation — final bundle (2026-11-21)

Base `cb8dfc3` → HEAD `bacfa36` (branch `work/r4-evidence-representation-20261119`,
three local commits, unpushed). This is the state after both review passes; the
resolution tables are in `docs/r4-semantic-evaluation-20261121.md` §8 and §8b.

Read in this order:

1. `docs/r4-semantic-evaluation-20261121.md` — raw state, fixes, evaluator
   workflow and authority flow, 36-run receipts, 7 crafted fixtures with the
   contrived-PASS counterfactual, proposed evaluator config + data flow + cost,
   both review rounds, residual limitations, owner decisions.
2. `tools/r4_grade.py` — inclusive pack ranges; `contains` vs `overlaps`;
   structural C2 = 0 for invalid citations; dimension floors enforced on PASS;
   answer-shape validation at load; `semantic_sha256`; transport-only
   `served_identity`.
3. `tools/r4_semantic_evaluator.py` — packet built from delivered evidence only;
   `verify_packet` (digest, instructions, case/question binding); `accept`
   rebuilds cited spans from pack items (`--corpus` when an item stores no
   content) and rejects doctored/uncited spans; strict response schema with
   packet echo; claim-free refusal; caps and wrapped path errors.
4. `tools/r4_semantic_e2e.py` — 7 fixtures, contrived-PASS counterfactual,
   36-run arm loop, receipts written by the code itself.
5. `tools/r4_bench_driver.py`, `tools/r4_bench_driver_selftest.py`,
   `tools/r4_tool_schema.py` — the driver half (W4/P1-3).
6. `receipts/` — self-test logs (81 / 42 / 79 checks), E2E summary, arm rows,
   fixture rows, cost estimate.

The bundle is read-only and self-contained for reading. The tools cannot be
executed from inside it: `r4_bench_driver_selftest.py` and the E2E need the
repo's `cases/`, `scope-manifest.json` and frozen corpus, which are deliberately
absent. The logs are from the repo at HEAD.

Absent by design: frozen corpus, pack content, real answers, gold span text,
session receipts, credentials. Arm rows carry digests, verdicts and accounting
only; that is what made the arm half verifiable without shipping private source.

Status: **READY_FOR_OWNER_AUTHORIZATION — SEMANTIC_EVALUATION_PENDING.** Answer
quality **NOT_MEASURED**; no formal benchmark result; no `RAG_MVP_GO`, no
architecture winner.
