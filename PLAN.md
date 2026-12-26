# Delivery Plan and Current Status

This file is a concise status/sequence note, not a second product or architecture specification. Contract authority is in the five root overviews and detailed specs listed by [`docs/README.md`](docs/README.md). Update this page when a milestone changes; retain dated research/evidence in its own receipt.

## Current status (2026-12-26)

- **Architecture reset and alignment:** complete. The reset and implementation-alignment evidence remain in [`docs/architecture-reset-20261219.md`](docs/architecture-reset-20261219.md) and [`docs/specifications/alignment-plan.md`](docs/specifications/alignment-plan.md).
- **Code-outline correctness / clean E2E:** the JS/TS duplicate-entity failure was fixed and a clean full HIS_EMR run passed all eligible files. The 2026-12-20 measurement used a pinned HNSW profile; it is historical and is not a performance qualification of the later Flat-default/native-write candidate stack. See [`docs/code-outline-fix-e2e-baseline-20261220.md`](docs/code-outline-fix-e2e-baseline-20261220.md).
- **Native write path:** component-level convergence is evidence-backed for 0121–0125 and queue accounting. See [`PERFORMANCE.md`](PERFORMANCE.md) and the campaign receipts. This does **not** establish a stable global E2E speedup or a global cost floor.
- **Qualification:** global E2E performance qualification remains pending. The current native write candidate is **not production-qualified** by component tests or the 914-pass `zg-engine` suite. Do not infer broader release readiness.
- **Canonical docs:** the product/design/architecture/engineering/performance overviews and the Stage 2 audit entry point are being maintained as separate concerns. The audit entry point is [`docs/audits/stage-2-core-audit.md`](docs/audits/stage-2-core-audit.md); it is not an audit result.

## Next sequence

1. Start the Stage 2 independent core audit from its entry point: pin the current source/worktree, trace contracts in source, inventory ignored tests, review the native/cache boundary, and classify evidence gaps separately from defects and intentional tradeoffs.
2. Fix only independently reproduced contract defects or explicitly authorized scope. Preserve original receipts and use separate worktrees for code changes.
3. Revisit global performance qualification only if a concrete release/product decision requires it and a representative workload/artifact comparison can answer that decision. Host PSI is telemetry, not a passive-wait gate.

## Product and release boundary

New vector collections use Flat; existing HNSW indexes remain supported according to their persisted schema. This plan does not authorize backend migration, model substitution, native-format changes, or a new optimization campaign. Release/package/platform criteria remain in [`docs/release/`](docs/release/) and the relevant verification specification; keep current, experimental, qualified and unknown claims separate.
