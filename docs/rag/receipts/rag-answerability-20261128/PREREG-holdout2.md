# Preregistration — holdout-2 replication (frozen policy v1)

Frozen **before** any run on batch `benchmark-holdout2.json`. 2026-11-28.

Scope unchanged from `PREREG.md`: isolated offline experiment, no engine patch,
no reindex, no model/default/schema change, no commit/merge/push/deploy.

## What is being tested

Holdout-1 (48 cases, 3.1 s register, `benchmark-holdout.json`) confirmed the
frozen policy with **+8 assertions net, 8 gained, 0 lost, sufficient 37→39**
(50 % of the 16 pool-present misses; 4 cases had all four assertions
recoverable, 2 were recovered). This batch is an **independent replication** with
the identical frozen policy, identical caps and identical gates. Nothing is
retuned: `work/policy.py` SHA
`b0f4df035b56de6fee424e9e0bcb1ffa66362a0105db4bf78fbfbf88f6c34bdb` is reused
byte-for-byte, as are `work/evaluate.py` and the audited replay/scorer.

Rejected before freeze, recorded for the record: a v2 variant
(`work/policy_v2.py`) that drops corpus-frequent probes and restricts
declarations. On development data (holdout-1, v3.1, B64) it produced +0/+0/+12
net versus +8/+11/+16 for v1 — i.e. it lost the effect — so it is not run on
holdout-2. Its failure mode (dropping the queried symbol `new` because it is
corpus-frequent) is a substantive negative result about DF-filtered probes.

## Holdout-2 batch

48 cases (24 Rust, 24 C#), 192 assertions, 48 distinct files, **zero file overlap
with holdout-1** and no span overlap with any earlier frozen benchmark. Generated
by `work/make_holdout2.py` with the frozen templates from `make_holdout.py`,
a deterministic file skip of 7 and full-file exclusion of holdout-1.

## Gates

Identical to `PREREG.md`, evaluated on holdout-2 alone:

- **Opportunity floor:** ≥10 missed assertions with a complete occurrence in one
  pool fragment; otherwise inconclusive.
- **G1:** net assertion change > 0.
- **G2:** `lost ≤ gained/3` and `sufficient ≥ sufficient0`.
- **G3:** net ≥ 0 per split.
- **G4:** zero integrity errors, caps respected, no source/index/benchmark
  mutation beyond the known Proxima read-cache file.
- **G5:** signal cost ≤10 % of measured per-case wall time (Python bound).

Replication criterion (the point of this run): G1–G4 pass **and** the sign of the
net effect matches holdout-1. A second positive batch makes the effect a
replicated one; a null batch makes holdout-1 a single-sample result.

## Diagnostic arm (not a promotion candidate)

A separate `--limit 200` run of the same frozen binary on holdout-2, written to
`run-depth/`, is used **only** to classify each missed assertion as
`absent_from_deeper_pool` vs `present_but_not_packed`. Its A0 pack is not
compared with the frozen 24,576-byte A0 and the policy is not evaluated on it, so
no budget or annotation change is implied. This quantifies whether the remaining
gap is recall-depth or selection.

## Stop rules

No parameter, template, case, corpus or gate change after this file is written.
Any integrity error or unexpected mutation stops the run.
