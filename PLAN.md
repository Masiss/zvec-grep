# Delivery Plan and Current Status

This file is a concise status/sequence note, not a second product or architecture specification. Contract authority is in the five root overviews and detailed specs listed by [`docs/README.md`](docs/README.md). Update this page when a milestone changes; retain dated research/evidence in its own receipt.

## Current status (2026-12-27)

- **Architecture reset and alignment:** complete. The reset and implementation-alignment evidence remain in [`docs/architecture-reset-20261219.md`](docs/architecture-reset-20261219.md) and [`docs/specifications/alignment-plan.md`](docs/specifications/alignment-plan.md).
- **Code-outline correctness / clean E2E:** the JS/TS duplicate-entity failure was fixed and a clean full HIS_EMR run passed all eligible files. The 2026-12-20 measurement used a pinned HNSW profile; it is historical and is not a performance qualification of the later Flat-default/native-write candidate stack. See [`docs/code-outline-fix-e2e-baseline-20261220.md`](docs/code-outline-fix-e2e-baseline-20261220.md).
- **Native write path:** component-level convergence is evidence-backed for 0121–0125 and queue accounting. See [`PERFORMANCE.md`](PERFORMANCE.md) and the campaign receipts. This does **not** establish a stable global E2E speedup or a global cost floor.
- **Stage 2 / Stage 3 core audit:** Stage 2 evidence and its Stage 3 disposition are recorded in [`docs/audits/stage-2-independent-core-audit-20261226.md`](docs/audits/stage-2-independent-core-audit-20261226.md). The owner selected incremental recoverability and convergence without previous-generation rollback; full rebuild remains staged and atomic. F2 and F3 have separate remediation commits (`28de3a97`, `47d26f47`). Final workspace/native/global qualification is still pending. The RAG generation contract/evidence gap remains in its separate mission.
- **Qualification:** global E2E performance and full release qualification remain pending. The current native write candidate is **not production-qualified** by component tests or the recorded 914-pass `zg-engine` suite. Do not infer broader release readiness.
- **Branch state:** the candidate remains on `research/bottleneck-core-optimization-20261223`; this audit did not push or merge. The separate dirty `main` worktree is preserved.

## Next sequence

1. **Stage 2 — independent core audit (complete):** retain the pinned candidate, findings, evidence, and explicit qualification gaps in the Stage 2 report. Do not treat source review or prior passing tests as proof of release readiness.
2. **Stage 3 — remediation, qualification, stabilization (in progress):** apply the owner decision that incremental mutation requires recoverability and eventual convergence, not prior-generation rollback, while full rebuild keeps staged atomic publication. F2 process-tree locking and F3 native-cache fingerprint remediation are committed with focused regressions. Reconcile the product/subsystem documents, qualify recovery and compatibility paths on the final candidate, then complete global performance/resource qualification. Do not reopen a broad optimization campaign by default.
3. **Qualified merge:** merge only after Stage 3 blockers are closed, required verification and package/platform criteria pass, and the owner explicitly authorizes the merge. This plan is not permission to push, merge, or remove a worktree.
4. **RAG integration (separate mission, after qualified merge):** keep the existing optional model-backed RAG generation contract/capability distinct from the future external-agent direction; do not replace one with the other. Verify the current generation surface and its evidence in that mission (the current `EmbeddingModel` API is embedding-only, and the P5 evidence design says no answer generator). A future external agent may consume evidence/context and own answer generation, checking, and its bounded plan protocol. Defer RAG interface and architecture changes to that mission.
5. **Performance follow-up:** use [`PERFORMANCE.md`](PERFORMANCE.md) and the retained receipts first. Run another representative measurement only when a specific product/release decision and an uncontended, predeclared protocol justify it. Host PSI is telemetry, not a passive-wait gate.

## Product and release boundary

New vector collections use Flat; existing HNSW indexes remain supported according to their persisted schema. This plan does not authorize backend migration, model substitution, native-format changes, or a new optimization campaign. Release/package/platform criteria remain in [`docs/release/`](docs/release/) and the relevant verification specification; keep current, experimental, qualified and unknown claims separate.
