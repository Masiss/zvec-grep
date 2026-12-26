# Delivery Plan and Current Status

This file is a concise status/sequence note, not a second product or architecture specification. Contract authority is in the five root overviews and detailed specs listed by [`docs/README.md`](docs/README.md). Update this page when a milestone changes; retain dated research/evidence in its own receipt.

## Current status (2026-12-27)

- **Architecture reset and alignment:** complete. The reset and implementation-alignment evidence remain in [`docs/architecture-reset-20261219.md`](docs/architecture-reset-20261219.md) and [`docs/specifications/alignment-plan.md`](docs/specifications/alignment-plan.md).
- **Code-outline correctness / clean E2E:** the JS/TS duplicate-entity failure was fixed and a clean full HIS_EMR run passed all eligible files. The 2026-12-20 measurement used a pinned HNSW profile; it is historical and is not a performance qualification of the later Flat-default/native-write candidate stack. See [`docs/code-outline-fix-e2e-baseline-20261220.md`](docs/code-outline-fix-e2e-baseline-20261220.md).
- **Native write path:** component-level convergence is evidence-backed for 0121–0125 and queue accounting. See [`PERFORMANCE.md`](PERFORMANCE.md) and the campaign receipts. This does **not** establish a stable global E2E speedup or a global cost floor.
- **Stage 2 / Stage 3 core audit:** Remediation and final Linux qualification are recorded in [`docs/audits/stage-3-core-qualification-20261227.md`](docs/audits/stage-3-core-qualification-20261227.md), alongside the source inventory in [`docs/audits/stage-2-independent-core-audit-20261226.md`](docs/audits/stage-2-independent-core-audit-20261226.md). Incremental indexing uses recoverability and convergence without previous-generation rollback; full rebuild remains staged and atomic. F1–F3 are remediated in separate commits. F4 remains in the separate RAG mission.
- **Qualification:** `scripts/check.sh`, the 0126 Linux SDK/cache/ABI checks, corruption recovery and selected persisted-HNSW probes pass. Global performance evidence is order-sensitive and does not qualify a stable comparison; Windows process-tree locking is not runtime-qualified. Stage 3 is **NOT READY TO MERGE**.
- **Branch state:** the candidate remains on `research/bottleneck-core-optimization-20261223`; this audit did not push or merge. The separate dirty `main` worktree is preserved.

## Next sequence

1. **Stage 2 — independent core audit (complete):** retain the pinned candidate, findings, evidence, and explicit qualification gaps in the Stage 2 report. Do not treat source review or prior passing tests as proof of release readiness.
2. **Stage 3 — remediation complete; merge qualification not ready:** F1–F3 are remediated and contracts are reconciled. The serial workspace, Linux native and selected compatibility checks pass. Before merge, close the Windows lock-lifecycle runtime gap and obtain sufficient matched global performance/resource evidence; treat PSI as telemetry and do not wait for a quiet window or reopen a broad optimization campaign without a demonstrated defect.
3. **Qualified merge:** merge only after Stage 3 blockers are closed, required verification and package/platform criteria pass, and the owner explicitly authorizes the merge. This plan is not permission to push, merge, or remove a worktree.
4. **RAG integration (separate mission, after qualified merge):** keep the existing optional model-backed RAG generation contract/capability distinct from the future external-agent direction; do not replace one with the other. Verify the current generation surface and its evidence in that mission (the current `EmbeddingModel` API is embedding-only, and the P5 evidence design says no answer generator). A future external agent may consume evidence/context and own answer generation, checking, and its bounded plan protocol. Defer RAG interface and architecture changes to that mission.
5. **Performance follow-up:** use [`PERFORMANCE.md`](PERFORMANCE.md) and the retained receipts first. Run another representative measurement only when a specific product/release decision and an uncontended, predeclared protocol justify it. Host PSI is telemetry, not a passive-wait gate.

## Product and release boundary

New vector collections use Flat; existing HNSW indexes remain supported according to their persisted schema. This plan does not authorize backend migration, model substitution, native-format changes, or a new optimization campaign. Release/package/platform criteria remain in [`docs/release/`](docs/release/) and the relevant verification specification; keep current, experimental, qualified and unknown claims separate.
