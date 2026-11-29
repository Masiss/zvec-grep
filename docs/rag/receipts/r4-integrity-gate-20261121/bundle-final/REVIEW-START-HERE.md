# R4 integrity gate — final review bundle (2026-11-21)

Base `77e681e` → HEAD `832e5e8d4f796ca0b869f11b0a56d6d8e30aebf1` (branch `work/r4-evidence-representation-20261119`, unpublished).

This snapshot includes the corrections from **both** independent review passes
(DeepSeek Flash 4.1 High, thinking=high): the first returned FIX-FIRST with one
blocking finding; the second verified the corrections and returned no blocker,
with residual items V2–V7 that are now closed.

Read in this order:

1. `docs/r4-integrity-gate-20261121.md` §1–§6c — findings, fixes, both review
   outcomes, negative controls, failure-injection receipts, gate matrix.
2. `tools/r4_grade.py` — `evaluate_semantic` (registry, five-way input binding,
   mandatory judgement coverage, consistency) and the formal verdict rules.
3. `tools/lib.rs`, `tools/source.rs`, `tools/evidence.rs`, `tools/surface.rs` —
   reads recorded at the I/O boundary; `pending_admitted_ops` guard; plan
   `executed_sha256`.
4. `tools/r4_bench_driver.py` — plan chain (generated → adapter → pack
   executed), question identity, terminal answer contract.
5. `tools/r4_grade_selftest.py` (56 checks) and `tools/r4_bench_driver_selftest.py`
   (79 checks) — self-contained; run them.
6. `receipts/three-arm-summary.json` (+ `summary-only.json`) — 36 sanitized
   synthetic runs; `summary` is exactly recomputable from `rows`.
7. `git/changes.patch` — the delta since the previous checkpoint.

Absent by design: the frozen corpus, pack content, answers, gold text, credentials.

Known limitation, stated rather than hidden: the frozen-question identity is a
self-declaration inside the artifact. A local attacker who rewrites the artifact
*and* its sidecar consistently can still claim a formal identity; that is why
owner-side receipt review exists and why the production evaluator registry ships
empty.
