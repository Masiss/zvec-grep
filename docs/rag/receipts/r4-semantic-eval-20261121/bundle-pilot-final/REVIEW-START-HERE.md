# R4 semantic evaluator — final corrections & pilot (bundle, 2026-11-21)

Base `bacfa36` → HEAD `5b93300` (branch `work/r4-evidence-representation-20261119`,
two local commits, unpushed). Report: `docs/r4-semantic-evaluator-pilot-20261121.md`
(including §10, the independent review and its resolution).

Contents:

- `docs/` — the pilot report and the previous semantic-evaluation report.
- `tools/` — `r4_semantic_evaluator.py` (omissions contract, stale/no-hash
  withholding, accept evidence binding), `r4_grade.py` (omission validation, C2
  fix, `unmeasured_required_steps`), `r4_semantic_pilot.py` (5 scenarios with
  per-field assertions), `audit_c3_anchoring.py`, the two self-tests and the E2E.
- `cases/` — evaluator candidates (unapproved) and the still-empty registry with
  the updated registration procedure.
- `receipts/` — self-test logs (89 / 57 / 79), pilot summary, sanitized C3 audit
  (checklist text stripped), D07 gap receipt (checklist text stripped), E2E
  summary and arm rows (digests/verdicts only), cost estimate.
- `git/` — `git diff bacfa36..5b93300`, commits, diffstat.

No corpus, gold spans, checklist text, real answers, packets or credentials are
included. The synthetic pilot world lives only under the local cache, not here.

Headline results: SE-01 `omissions` path valid and gradeable; SE-02 stale and
no-hash evidence withheld and failed closed; C3 audit 29/49 addressable by the
frozen locator, 20 not (D07 12/12 with an omitted step demonstrated); pilot
distinguishes complete / incomplete / wrong / unsupported-citation / stale, with
the incomplete row asserted on `unsupported = []`, `omissions = ["Name"]` and
the contrived-PASS counterfactual.

Status: **PILOT_READY — REAL ANSWER QUALITY NOT_MEASURED.** Owner decisions D1
(register evaluator), D2 (authorize private-source egress), D3 (run the real
three-arm benchmark) remain open.
