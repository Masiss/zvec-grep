# R4 semantic evaluator — corrections & pilot review bundle (2026-11-21)

Base `bacfa36` → HEAD `75563f0` (branch `work/r4-evidence-representation-20261119`,
one local commit, unpushed). This round closes SE-01 and SE-02, audits C3
completeness over D01–D12, and runs a five-scenario pilot through the real
grader.

Read in this order:

1. `docs/r4-semantic-evaluator-pilot-20261121.md` — before/after reproductions,
   the new `omissions` contract, stale-source fail-closed, the C3 audit and the
   D07 12/12-with-an-omission demonstration, the pilot table, residual risks,
   owner decisions.
2. `tools/r4_semantic_evaluator.py` — `omissions` in the response contract and
   verdict rules; `delivered_span` withholds stale source; `accept`
   `_verify_cited_evidence` refuses stale/forged content.
3. `tools/r4_grade.py` — omissions validation and FAIL rule; `unmeasured_required_steps`.
4. `tools/r4_semantic_pilot.py` — synthetic world, scripted pilot judge, five
   scenarios, contrived-PASS counterfactual.
5. `tools/audit_c3_anchoring.py` — read-only audit of measured vs excluded steps.
6. `receipts/` — self-test logs (86 / 52 / 79), pilot summary, sanitized C3 audit
   (checklist text stripped), D07 gap receipt (checklist text stripped), E2E
   summary and arm rows (digests only), cost estimate.

Questions for the reviewer, in priority order:

1. SE-01: can an all-true-but-incomplete answer now receive a valid FAIL that
   cannot be confused with a wrong answer, and can the omission path be abused
   to turn a PASS into FAIL or vice versa? Are the grader and `accept`
   rules identical in effect?
2. SE-02: can stale source text still enter a packet or an accepted evaluation
   by any path (contentful pack vs contentless pack, forged stale flags,
   re-derived spans, CLI without `--corpus`)?
3. C3: is the conclusion ("20/49 steps are outside deterministic measurement,
   therefore a perfect structural score does not imply checklist completeness")
   supported by the audit and the D07 receipt? Is reporting
   `unmeasured_required_steps` the right minimal fix, or does the change
   itself alter a frozen measurement?
4. Pilot: does the five-scenario table actually demonstrate that the workflow
   distinguishes correct / incomplete / wrong / unsupported-citation / stale,
   or is it circular or overstated? Are the pilot's claims about the real
   grader supported by the receipts?
5. Anything new introduced by the changes: omissions validation, pilot judge
   rules, audit classification, counters.

Report only defects that could change a conclusion, as P0/P1/P2 with
file:line evidence and the smallest fix; say explicitly if there is no
blocking issue. Residual limitations should be stated, not fixed. No corpus,
gold spans, checklist text, real answers or credentials are in this bundle.
