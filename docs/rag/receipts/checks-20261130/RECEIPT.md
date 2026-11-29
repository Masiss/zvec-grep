# Checks verifier — backtest on real session artifacts (2026-11-30)

`python3 rust/scripts/verify.py` (200 lines, stdlib only, 0.2–0.9 s) re-derives every claim in `docs/rag/checks.jsonl` from the file the run actually wrote. Full run, verbatim (exit 1):

```
PASS ablation.control-full
PASS ablation.control-legacy
PASS ablation.armenv-trio
PASS ablation.binary.sha
PASS fate.d50.classes: 301 per-unit rows; split not machine-checked
PASS fate.d200.classes: prose artifact: only the parts-sum could be checked
PASS p5.fragment.crosstab
PASS p5.default.crosstab
PASS p5.o1.crosstab
PASS oracle.908.provenance: aggregate.o2.hits = 908 sha256=e913752adf8fa84eb5d8114a72e1b54b413142c2d2d44f42eec79b72b749d4a1 note: optimistic IN-MEMORY packer (skip non-fitting, keep going), NOT the engine writer; scorer sha 8fcb6e36; caps 24576B/64 items
FAIL writer.emulation.control: expected 240, got 99 (artifact disagrees with the claim)
PASS scorer.rank-baseline
12 checks: 11 pass, 1 fail
```

1. Known-broken fixture **fails**: `calib-out.json` is fresh `calib.py` stdout (`.tmp/verify-calib/calib.log`), emulation `d50.fifo_rank = 99` vs 240 delivered by the engine.
2. `ablation.armenv-trio` **passes at 672, and 672 ≠ 645**: that fixture keeps the ARM_ENV trio with five selectors off (+27 hits); 645 is `control-legacy`, every `ZVEC_RAG_*` stripped.
3. `oracle.908.provenance` passes and prints the caveat verbatim: "optimistic IN-MEMORY packer … NOT the engine writer".
4. `fate.d50.classes` passes at 301 rows; `p5.fragment.crosstab` passes at 218 recomputed from `grades-fragment.jsonl` (168/2/20/28).
5. Corruption: a copy with `expect` 301→302 gives `FAIL fate.d50.classes: expected 302, got 301 (parts sum to 301, not 302)`; with the emulation `expect` 240→99 that check turns PASS, so the FAIL is artifact-driven. The real file was never edited (`sha256 66047fe3…` before and after).
6. `ablation.binary.sha` passes on `5acec016…` (one binary behind every arm).

Exit codes: 1 on any FAIL (full run, corrupted copy, `--json` run); 0 when none (the 11 passing checks → `11 checks: 11 pass, 0 fail`). Missing artifact, unreadable artifact and unknown kind are FAILs, never tracebacks.

**Not checked — human review duty.** Concept-vs-definition mismatches: `fate.d50.classes` buckets come from the addendum (27/18/16) while `fate-rows.json` labels rows with a different split (24/23/2), so only its 301-row total is machine-checked; `p5` "answered = level >= 2" is this cohort's definition, not the grader's verdict. Prose artifacts (`fate.d200.classes` → `FATE.md`) get the parts-sum only. No benchmark is re-run: path and sha256 are the only provenance link.
