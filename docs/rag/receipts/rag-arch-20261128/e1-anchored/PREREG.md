# E1 — anchored acquisition at a fixed 24 KiB budget (PREREG, frozen before running)

**Date:** 2026-11-28 · **Owner of the run:** agent · **Status:** preregistered, not yet measured

## Question

For the 19 all-or-nothing cases whose pack contains no item from the gold file, does
**file-anchored acquisition** (`ZVEC_RAG_DIRECT_FILE_HEADERS=1`, which builds exact-source windows
around explicit identifiers inside a named file) deliver the gold fragment without losing evidence
elsewhere — at the **unchanged** 24,576 B / 64 item budget?

## Why this is the decisive question

Measured before this run (probe receipts, `phase4a-diagnostic.md`):

- all 19 packs are byte-full (24,460–24,576 B, 23–64 items);
- the gold fragment sits at fused rank **38–1266 (median 449)** at depth 200, i.e. far beyond pack capacity;
- at depth 200 the gold file is in the pool for 18/19 but delivered for **1/19** ⇒ depth alone is zero-gain at 24 KiB;
- 11/19 questions name a file (`*.rs`/`*.cs`), so anchored acquisition can even apply to them.

## Population

The 19 cases in `wrongfile.json` (cohort, case, split, gold paths, question) — every case whose
`intersected_gold_bytes == 0` and which delivered no item from a gold path. Assertions are read from
the frozen benchmark files, scored with `run_quality.score(case, pack, corpus_root, 'v3.1')`.

## Arms (both at 24,576 B / 64 items, `--limit 50`, `--refresh off`, frozen corpora/model caches)

| Arm | Env |
|---|---|
| A0 | frozen `PREFLIGHT-v3.1.json` base + `ZVEC_RAG_TARGETED_EVIDENCE=1` + `ZVEC_RAG_ANSWERABILITY_RESERVE=1` (the qualification arm; must reproduce the frozen receipts) |
| D | A0 + `ZVEC_RAG_DIRECT_FILE_HEADERS=1` |

Regression: arm D on all 240 cases of the five cohorts, compared assertion-by-assertion with the
frozen on-arm receipts (`semantic_hit_vector`).

## Metrics

1. Assertion hits on the 19 cases (A0 vs D), plus how many deliver at least one item from a gold path.
2. Global assertion hits on 240 (D vs frozen on-arm), and the count of **lost** assertions.
3. Cases with any loss, with case ids.
4. Wall time per arm (reported, not gated).

## Frozen gates

- **POSITIVE** if `net_19 >= +10` **and** `global_loss <= 5` assertions.
- **NEGATIVE** if `net_19 <= +3`.
- **INCONCLUSIVE** otherwise (report, do not promote).

## Interpretation limits (decided now)

- Exposed cohorts are regression evidence, not fresh validation. No promotion claim from this run.
- Direct-file rewrites delivery from verified source windows; a gain here does not transfer to
  anchorless questions (8/19 have no file name).
- This run changes no default and no code; it only measures an existing flag.

## Reproduce

`python3 run_e1.py` in this directory (copies the qualified binary to `bin/zg`; writes `RESULTS.json`).

## Addendum — E1a result and the defect it exposed (2026-11-28, before E1b)

E1a (the same script, first execution) returned **net 0**: 0/19 gold files delivered, and the arm-D
regression was *byte-identical* to the frozen on-arm on all 240 cases (754 = 754, gained 0, lost 0),
while wall time rose 1.297 s → 1.388 s. A flag that changes nothing on 240 cases is not a policy
result; it is an unreachable code path.

Cause (verified by reading the code, then reproduced by a unit test): `direct_windows` lowercased the
query identifier and looked it up in a map keyed by **bare file stems**, while benchmark questions
name files as `X.cs` / `X.rs`. `X.cs` never equals the stem `x`, so no window was ever built. The
existing unit tests only used bare stems (`"Primary"`), which is why the gap was invisible.

Fix (still opt-in, default behaviour untouched): `file_anchor_stem` strips a directory prefix and a
known source extension before matching (`Primary`, `Primary.cs`, `src/Primary.cs` all anchor the same
file), and the stem — not the raw token — is passed to `window_for`. New unit test
`file_extension_in_the_question_anchors_the_same_file_as_the_bare_stem`.

Consequence for the gates: **E1b (after the fix) is the run that decides the preregistered gates**;
E1a is kept as evidence that the mechanism was unreachable, and as a reminder that a null result from
an opt-in flag must be attributed before it is interpreted as a policy finding.

Micro-probe after the fix (11 file-anchor cases, arm D only, `/`=assertions): rust25 2/2, HC22 4/4,
SC24 4/4, rust31 1/2, and 6 cases delivered the gold **file** with 0 asserted lines (window ≠ asserted
span); HR23 and rust23 delivered neither. 9/11 gold files, 11/38 assertions, up from 0/11 and 0/38.
This is what E1b then measures globally, including the loss side.
