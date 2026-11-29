# R4 semantic evaluation — corrections bundle for second-pass review (2026-11-21)

Base `cb8dfc3` → HEAD `8dd396c` (branch `work/r4-evidence-representation-20261119`,
local commits, unpushed). This is the corrected state after the first review's
W1–W13. The reviewer's own first-pass text is not reproduced here; the mapping
is in `docs/r4-semantic-evaluation-20261121.md` §8.

Files added since the first bundle (W4): `tools/r4_bench_driver.py`,
`tools/r4_bench_driver_selftest.py`, `receipts/arms.json` (36 rows: case/arm,
violations, answer/pack binding, plan-chain identity, ledger reconciliation,
packet digest, semantic verdict, grounded formal verdict, contrived-PASS formal
verdict — no answer text, pack content or source), `receipts/e2e-summary.json`.
Packets, answers and session receipts remain absent: they contain private
source, and their absence is why the arm half is reported as mechanics, not
answer quality.

Read in this order:

1. `docs/r4-semantic-evaluation-20261121.md` §2 (delivery boundary, authority,
   dimensions), §3 (7 fixtures incl. wider-than-pack and abstention, plus the
   contrived-PASS column), §8 (W1–W13 resolution table), §9 (residual limits).
2. `tools/r4_grade.py` — `contains` vs `overlaps`; `analyse_citations`;
   `evaluate_semantic` dimension floors; C2 = 0 for structurally invalid
   citations; `load_answer` shape validation; `semantic_sha256`.
3. `tools/r4_semantic_evaluator.py` — `delivered_span` (pack-only evidence),
   `verify_packet` (instructions digest, packet digest, question/case binding),
   `validate_response` (packet echo, strict schema, claim-free refusal),
   `accept` (served identity), caps and wrapped path errors.
4. `tools/r4_semantic_e2e.py` — 7 crafted fixtures, `contrived_pass_evaluation`,
   36-run arm loop, summary computed from rows.
5. `receipts/` — self-test logs (79 / 40 / 79 checks), E2E summary, arm and
   fixture rows, cost estimate.

What to check on this pass, in priority order: (a) is W1 actually closed at both
layers — can any citation still earn structural credit or evaluator attention
outside delivered pack bytes? (b) is W2 closed — can any evaluation without the
five dimension floors become PASS through any path, including bypassing
`accept`? (c) is W7 closed — can a response be replayed or upgraded to a
different packet? (d) does the new `load_answer` validation turn a legitimate,
gradable defect (missing hash/range) into `UNGRADABLE`? (e) do the contrived-PASS
counterfactuals support the claim that the semantic layer is decisive without
overstating it? (f) anything introduced by these corrections.

No corpus, gold spans, checklist, real answers or credentials are in this
bundle; do not expect to execute the E2E here.
