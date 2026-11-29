Sanitized receipts: trace.jsonl entries replace every `content` field with
"<content stripped>" (private HRM2.0 source); ledger/receipt keep only
budget, path, hash and timing fields. Pack files are excluded entirely
(they embed private source). No measurement numbers were altered.

Excluded from the bundle for review hygiene (impact noted):
- cases/dev.json + scope-manifest case_spans: benchmark case content.
- r4-task-correctness-c3-checklist: per-case required steps (= solutions).
- docs/rag/hrm2-pilot.md and docs/rag/README.md: design docs with source
  anchors.
Impact: the reviewer cannot re-derive case-specific grading from this
bundle; the rubric (C1-C6) and the audited boundary (budget, isolation,
accounting, crash/concurrency) are fully reviewable without them.
