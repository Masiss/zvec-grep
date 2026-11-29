# Preregistration: external metadata table — A vs B vs C

Status: FROZEN BEFORE QUESTION GENERATION AND MEASUREMENT.
Date: 2026-11-27. No engine/source/index/TES/blind_v4 change. No production schema change.

## Goal

Test whether a **new relation fact** (branch linkage) adds discrimination beyond merely reading more source (operation sites). This is a trace-only, offline experiment; not a selector port.

## Fixed setup

- Candidate pool and fragment ranges: exactly the saved TES trace `context_group_items` for each question; no re-retrieval rule change, no new fragments.
- Budget: 64 items / 24576 delivered bytes; fragment creation and scorer unchanged.
- Metadata table lives **outside the index**; it never feeds retrieval.
- Three fact conditions on the same candidates:

| Condition | Visible facts |
|---|---|
| A (old) | `path_hint`, `entity_id`, rank, score, `matched_by`, query-symbol hits, v4 anchor count |
| B (sites, no branch link) | A + `site_count` and site cue types: code windows where a query-symbol co-occurs with an operation cue |
| C (sites + branch link) | B + `branch_link_count`: sites joined by the same `if`/`else if`, `match` arm, or `switch`/`case` construct when the question asks a versus/distinguish relation |

Formulas frozen now (no tuning after seeing results):

```
A_score = 3*path_hint + 2*|symbol_hits| + |anchors| + max(0,10-rank)/10 + score
B_score = A_score + 2*site_count
C_score = B_score + 3*branch_link_count
```

## Questions

- 12 new questions (6 Rust, 6 C#), generated from source functions not used in v2.1/v3.1/v4.1.
- Deterministic rule: functions/methods with at least two explicit branch conditions, sorted by `sha256(relative path)`; first 6 per split with distinct files.
- Question form must contain the relation word `versus`. Gold: the two branch conditions plus one operation literal from each branch body; span is the full function body.
- Question set and benchmark hash are frozen **before** the engine run, TES scoring, or A/B/C fact extraction. No filtering by TES outcome.

## Measurement

1. Run fixed TES binary once per frozen question; save pack and trace.
2. Build the external metadata table with gold hidden. Only after the table is complete, join gold to label:
   - `useful`: candidate covering a missing assertion.
   - `noisy`: candidate in the same file, with the same query-symbol hits and `site_count >= 1`, that covers no missing assertion.
3. Only matched useful/noisy pairs enter the primary comparison. Primary metric: pairwise accuracy `P(score_useful > score_noisy)` and mean paired margin for A, B, C; secondary: raw feature means.
4. “Questions truly needing relation” = questions whose gold requires both arms of the versus relation (both branch conditions satisfied). Report C−B on that subset separately.

## Stop gate

- If C does **not** improve pairwise accuracy over B on relation-needed pairs, stop: do not add a new schema/field to production, do not select packs with the new fact, do not tune weights.
- If C improves, the next (separately authorized) steps are pack selection plus three proofs: (i) rescued/unchanged/lost counts on a fresh batch; (ii) p95 selector and full-query time, bytes/index and file-update cost; (iii) same core and parameters on Rust, C#, and a no-metadata mode. Language mapping may be syntax-only; evidence decision stays generic with fallback.

## Integrity

- Gold hidden during fact-table construction; labels joined afterwards.
- No B64/v3.1 tuning, no TES change, no blind_v4 change, no port.
