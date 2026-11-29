# Selection recovery preregistration — 2026-11-26

Owner-authorized task: execute `docs/rag/selection-recovery-plan-20261126.md`.

## Environment
- Experimental branch/worktree: `work/recover-rag-evidence-20261126` @ `7a2ebab` /
  `/home/masis/src/zvec-grep-rust-rag-20261126`; main/pi and installed binary untouched.
- Artifacts: `/home/masis/.cache/zvec-grep/selection-recovery-20261126`; no overwrite of
  earlier receipts. Build target external to repo, `ORT_DYLIB_PATH` local.
- Frozen inputs: Rust R01–R12 (`c6e1a7e7…`), C# D01–D12 (`27626109…`), corpora/indexes,
  Potion model, tokenizer and K0/K1 binaries verified in `frozen/SHA256SUMS`.

## Baseline (G1)
Full 12+12 dev cases, K0/K1/K4, verified identical to the prior CORRECT-FLOW receipt
for exact coverage, precision, delivered bytes and oracle; token counts use
`count_tokens_full` (the 512-token counter was corrected before measurement).

## Hypothesis C2 (G3–G4)
Selection-stage defect: rank-only, byte-primary selection fills the pack with many
short low-overlap fragments and misses full gold-bearing fragments. Implement an
env-gated `coverage_budget_select` that ranks fragments by query-term coverage
with rank as tie-break, uses byte cap 5,632 (item safeguard 64), keeps the whole
fragment except fully duplicated source ranges, and leaves all defaults unchanged.

Preregistered diagnostic (simulation on recorded K4 ranked pools, not a result):
Rust exact ~0.111, C# exact ~0.194.

## Gate (unchanged from plan)
Candidate must beat K0 and K1 exact coverage in **both** languages, no precision
regression, <=25% token growth and <=2x p95 vs K1; task correctness reported.
No held-out, no promotion, no default/storage/model/index change.

Max candidate iterations: 6. If no candidate passes, verdict is NO-GO with
kept/reverted evidence recorded; the task is still complete when report,
checkpoint, commit, push and cleanup are done.
