# R4 correction delta — review start here (2026-11-20)

Supersedes-in-part the prior bundle (r4-adapter-review-20261120.zip,
SHA-256 1816d4e3...): this delta covers the owner-review correction round
4d19b05..HEAD (AR-01..AR-12) plus the frozen three-arm preregistration.

## Read in this order
1. docs/r4-correction-closure-20261120.md - AR-01..AR-12 closure matrix
   with root causes, corrections, verification and residual risks, plus
   two additional defects found and fixed during correction.
2. docs/r4-three-arm-preregistration-20261120.md - the frozen comparison
   protocol, fairness conditions and launch gates.
3. source/zg-r4-adapter/src/lib.rs - the transaction boundary to
   scrutinize: lock -> reload -> admit -> reserve (in_flight) -> execute
   -> exact-byte fixpoint -> two-phase pack commit. Compare with the
   prior bundle version to see the delta.
4. tests/contract.rs - 34 controls incl. crash-reservation sweep,
   shared-pool, tamper, budget-block exactness, plan provenance.
5. driver/r4_bench_driver.py - trusted controller: strict typed
   validation, controller-owned rounds, real-inference interface
   (mock-verified; refuses without --authorized-inference).
6. receipts/ - three-arm mock end-to-end, arm-b plan-mode identity
   receipt (frozen blind plan), post-correction perf.

## Key decisions to sanity-check
- Verify is byte-bounded rather than once-per-pack: a once-per-pack gate
  would hide post-verification staleness (AR-04 vs AR-03 trade-off).
- Crashed in-flight calls invalidate the case run (fail-closed) instead
  of attempting recovery.
- Arm B primary identity is plan-based (fresh blind plan, accounted);
  frozen-plan and no-plan modes are labeled diagnostics, never controls.
- Rounds are controller-owned; the adapter bounds but does not trust
  answerer declarations.

## Gates
All launch gates pass except the owner's private-source inference
authorization (openai endpoint, model identity per preregistration s3)
and push authorization. Answer quality: NOT_MEASURED.

## Reproduce
cargo test -p zg-r4-adapter
python3 driver/r4_bench_driver_selftest.py <adapter-bin> <corpus-root> <out-dir>
