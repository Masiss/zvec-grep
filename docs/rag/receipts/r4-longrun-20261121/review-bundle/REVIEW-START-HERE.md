# R4 long-run review bundle (2026-11-21)

Base ce8f984 -> HEAD (7 commits). Read in this order:

1. docs/r4-longrun-quality-20261121.md — metric reconciliation (section 1),
   the 8 fixed defects with reproductions (section 2), synthetic foundation
   results (3), question-to-anchor investigation and experiment verdicts (4),
   shipped improvements (5), harness acceptance evidence (6), answers to the
   eleven mission questions (7), limits (8).
2. docs/r4-quality-verification-20261121.md (section 9 = errata for the two
   mis-derived figures).
3. git/diff.patch + source/*.rs — the whole delta.
4. receipts/ — reconciled metrics, folding/union/prefer-symbol probes,
   scripted discovery probe, three-arm synthetic summary, selftest output.
5. queries/d01-d12-sanitized.json — per-case top-10 with paths, ranges,
   columns, byte offsets, encoding, score and declaration identity.

Sanitization: no source content, no corpus excerpt, no answer text, no raw
session traces. That means a reviewer cannot re-check byte fidelity from this
bundle alone; the fidelity receipts (120/120) and raw outputs stay local in
~/.cache/zvec-grep/r4-longrun-20261121/.

Key claims to verify independently:
- 9/25 entity-range vs 4/25 delivered-excerpt overlap (single verbatim call).
- 11/22 gold-file reachability; D02 and D10 have no anchor.
- 120/120 excerpts byte-identical to raw file at raw_file_byte_offsets.
- 307 files declare `partial class CoreService` (the granularity argument).
- 29/29 harness acceptance checks; 36/36 synthetic three-arm runs with zero
  violations, arm-b/arm-c packs verified.
