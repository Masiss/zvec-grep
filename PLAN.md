# Delivery Plan and Current Status

This file is a concise status/sequence note, not a second product or architecture specification. Contract authority is in the five root overviews and detailed specs listed by [`docs/README.md`](docs/README.md). Update this page when a milestone changes; retain dated research/evidence in its own receipt.

## Current status (2026-12-27)

- **Architecture reset and alignment:** complete. The reset and implementation-alignment evidence remain in [`docs/architecture-reset-20261219.md`](docs/architecture-reset-20261219.md) and [`docs/specifications/alignment-plan.md`](docs/specifications/alignment-plan.md).
- **Code-outline correctness / clean E2E:** the JS/TS duplicate-entity failure was fixed and a clean full HIS_EMR run passed all eligible files. The 2026-12-20 measurement used a pinned HNSW profile; it is historical and is not a performance qualification of the later Flat-default/native-write candidate stack. See [`docs/code-outline-fix-e2e-baseline-20261220.md`](docs/code-outline-fix-e2e-baseline-20261220.md).
- **Native write path:** component-level convergence is evidence-backed for 0121–0125 and queue accounting. See [`PERFORMANCE.md`](PERFORMANCE.md) and the campaign receipts. This does **not** establish a stable global E2E speedup or a global cost floor.
- **Stage 2 / Stage 3 core campaign:** The owner accepts implementation candidate f20d7b5502716e0d659131e400902e2ac20090a7 as the development baseline and authorizes local merge into main. The Stage 3.1 report preserves all actual qualification results; remaining release gaps are tracked in [docs/release/CORE-QUALIFICATION-BACKLOG.md](docs/release/CORE-QUALIFICATION-BACKLOG.md). F1/F3 are remediated; F2 passes on Linux and remains unqualified on Windows. F4 stays in the separate RAG mission.
- **Qualification:** The initial-index slowdown is best explained by benchmark-induced sequential I/O/cache state: candidate deltas moved from −2.1%/+36.0% continuous to −1.2%/+0.7% in the scoped-settlement ABBA. Incremental and fsync-inclusive timing, PSS, Windows lock lifecycle, broader platform/index coverage, and long-duration resource behavior remain unqualified as recorded; none is converted to PASS by the owner decision.
- **Branch state:** The candidate branch and receipts remain preserved. Owner authorizes a local fast-forward merge into main; no push, install, or deploy is authorized.

## Next sequence

1. **Stage 2 — independent core audit (complete):** retain the pinned candidate, findings, evidence, and explicit qualification gaps in the Stage 2 report. Do not treat source review or prior passing tests as proof of release readiness.
2. **Stage 3 — development core closeout:** The owner accepts the candidate as development baseline and authorizes local integration into main. Keep release qualification gaps in the backlog; preserve Windows and performance/resource results as OPEN or INCONCLUSIVE.
3. **Release qualification:** Close the backlog gates in docs/release/CORE-QUALIFICATION-BACKLOG.md before making a release-readiness claim. This is separate from the owner-authorized development-baseline merge.
4. **RAG integration (separate mission after the development-baseline merge):** Keep RAG outside this core closeout; no RAG code or product scope is included.
5. **Performance follow-up:** use [`PERFORMANCE.md`](PERFORMANCE.md) and the retained receipts first. Run another representative measurement only when a specific product/release decision and an uncontended, predeclared protocol justify it. Host PSI is telemetry, not a passive-wait gate.

## Product and release boundary

New vector collections use Flat; existing HNSW indexes remain supported according to their persisted schema. This plan does not authorize backend migration, model substitution, native-format changes, or a new optimization campaign. Release/package/platform criteria remain in [`docs/release/`](docs/release/) and the relevant verification specification; keep current, experimental, qualified and unknown claims separate.
