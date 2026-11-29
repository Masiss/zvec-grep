# R4 semantic evaluation — independent review bundle (2026-11-21)

Base `cb8dfc3` → HEAD `069f6a8` (branch `work/r4-evidence-representation-20261119`,
local commit, not pushed). Delta since the previous checkpoint: 5 modified/new
source files + 2 new tools + 1 doc.

Mission of this round, in order:

1. close the two validation defects the last review left open (`rationale` type
   crash; truthy `trusted`), plus directly adjacent type-confusion defects;
2. prepare the smallest independent semantic-evaluator workflow that reuses the
   existing grading infrastructure (packet → response → accept → grader);
3. prove it end-to-end with synthetic fixtures and a loopback transport,
   including correct, contradicted, runtime-assertion, missing-evidence and
   unsupported-citation answers.

Read in this order:

1. `docs/r4-semantic-evaluation-20261121.md` — what was fixed, the workflow and
   its authority flow, fixtures, 36-run receipts, proposed evaluator config,
   data flow, cost estimate, residual limitations, owner decisions.
2. `tools/r4_grade.py` — `evaluate_semantic`: type checks now precede use;
   authority requires `trusted is True`.
3. `tools/r4_semantic_evaluator.py` — `build_packet`, `verify_packet`,
   `validate_response`, `accept`, `estimate`. Note what the packet includes and
   excludes, and that identity/digests are injected from the packet.
4. `tools/r4_semantic_e2e.py` — the crafted fixtures and the 36-run arm loop.
   The loopback judge is labelled synthetic and is NOT an independent evaluator.
5. `tools/r4_grade_selftest.py` (§18 and §18b) — 72 checks, 16 of them new
   regressions; `tools/r4_semantic_evaluator_selftest.py` — 31 contract checks.
6. `receipts/` — raw self-test logs, E2E summary (computed from rows), fixture
   rows, cost estimate.

Reviewer is asked to look for defects that could actually change a conclusion:
a malformed evaluation that can still become PASS, an authority or binding hole,
a packet that leaks gold/checklist/session data, a response that can forge its
own identity or digests, an inconsistency between `accept` and the grader, or a
fixture whose expected verdict is not justified. Checklist confirmation is not
wanted.

Absent by design: the frozen corpus, pack content, real answers, gold span text,
credentials. Fixture claim strings in `tools/r4_semantic_e2e.py` are synthetic
and minimal; no corpus file is included.
