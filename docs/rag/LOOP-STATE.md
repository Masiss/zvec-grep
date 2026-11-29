# Loop state (updated at every verdict)

- **Current layer**: 0 — instrument validity.
- **Open hypotheses**:
  - L0/h1: the engine's delivered range is derivable from candidate + entity geometry, and an emulation using it
    reproduces the engine's 240 full spans at d50 (control ≥ 230). *Running: subagent `a4b3c2ad`.*
  - L0/h2: claims/invariants can be machine-checked with a backtest over four known-broken artefacts. *Not started.*
- **Open measurements** (not hypotheses):
  - add-one from legacy for `FRAGMENT_FLOW` and `FRAGMENT_RELEVANCE`, plus the ARM_ENV trio's 672−645 = +27.
    *Running: subagent `5b1b025c`.*
- **Last verdicts**: E21 NEGATIVE (route-consensus prior, 1 span). Scorer sim `NOT_SCORING` with a corrected
  file-split R of 0.215 (retracted: −1.806 was harness error).
- **Blocked**: layers 2–5 cannot be judged until layer 0 passes; the "+65 span headroom" is **not established**
  and must not be quoted until the writer emulation calibrates.
- **Next authorised action**: when `a4b3c2ad` reports, either freeze the calibrated emulation and re-measure the
  oracle, or triage the calibration failure as class I and fix the geometry rule.
