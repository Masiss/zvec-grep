# Core qualification backlog

Date opened: 2026-12-27

Status: **OPEN for release qualification.** The owner accepted final candidate `7004015efa3fe5e8368526106f32f120ac8e5f29` as the development baseline; it is merged into local `main`. The integrated verification pass does not change any PASS, PARTIAL, OPEN, or NOT QUALIFIED result in the Stage 3 reports, which qualify earlier source/artifact identities.

## Release gates carried forward

| Gate | Status | Evidence required before release readiness |
|---|---|---|
| Global performance attribution | **OPEN / INCONCLUSIVE** | A representative protocol that separates initial indexing, incremental lifecycle, cold/warm retrieval, restart/reopen, and resource costs. Preserve the Stage 3.1 continuous and scoped-settlement results; distinguish benchmark-induced I/O carry-over from any candidate-specific effect. Do not claim a global speedup or SLA from the current pairs. |
| Candidate post-response I/O and cost displacement | **OPEN / INCONCLUSIVE** | Resolve the higher candidate fsync-barrier totals observed in the scoped-settlement ABBA. Current total differences were +0.47 s and +0.15 s by pair, while per-operation reply-plus-fsync comparisons changed direction and process write bytes were not higher. Obtain component-level causal evidence before proposing code changes. |
| Retained memory and long-duration lifecycle | **PARTIAL** | Measure PSS/retained memory, native handles, threads, WAL/SST/segment growth and maintenance debt over a longer representative lifecycle. Existing PSS deltas change sign across runs; no stable candidate effect is claimed. |
| Windows native cache lock lifecycle | **OPEN / NOT QUALIFIED** | Run the supported Job Object path on an actual Windows runtime, including descendant work after parent termination, cancellation/abnormal termination, competing admission, cleanup/recovery, and unrelated-process isolation. Do not infer Windows PASS from Linux results. |
| Other release platforms and persisted-index breadth | **OPEN / PARTIAL** | Qualify only platforms and historical layouts in the release support matrix. Stage 3 evidence covers the qualified Linux profile and selected synthetic Flat/HNSW cases, not every advertised OS/architecture or historical layout. |
| Cold retrieval breadth | **PARTIAL** | Extend beyond generated synthetic data when release qualification requires it. Existing Linux probe establishes 0% OS page-cache residency for the tested files; storage-device/controller cache state and production corpus diversity were not controlled. |

## Accepted development baseline

- Final source candidate: `7004015efa3fe5e8368526106f32f120ac8e5f29` (local `main`, development baseline).
- Stage 3 source candidate: `f20d7b5502716e0d659131e400902e2ac20090a7` (historical qualification identity; not the final architecture candidate).
- Stage 3.1 qualification checkpoint before owner closeout: 4738ec77e6123aeda64a309232e6cd5d77f67af8.
- The final candidate passed the canonical local integrated checks, but no performance or platform qualification was run for it. The development merge does not close these release gates or alter their evidence labels.

The full evidence and finding disposition remain in [Stage 3.1 final qualification](../audits/stage-3.1-final-qualification-20261227.md), the [Stage 3 report](../audits/stage-3-core-qualification-20261227.md), and [PERFORMANCE.md](../../PERFORMANCE.md). No RAG work is part of this backlog entry.
