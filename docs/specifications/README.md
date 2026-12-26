# ZVEC-GREP Specifications

Status: normative detailed subsystem specifications under the canonical overview set [`PRODUCT.md`](../../PRODUCT.md), [`DESIGN.md`](../../DESIGN.md), [`ARCHITECTURE.md`](../../ARCHITECTURE.md), [`ENGINEERING.md`](../../ENGINEERING.md), and [`PERFORMANCE.md`](../../PERFORMANCE.md). This directory owns detailed invariants, not parallel product summaries. Provenance/authority is mapped in [`docs/README.md`](../README.md); specs cite project knowledge without replacing it.

These files turn the high-level architecture into concrete subsystem contracts. When a subsystem detail conflicts with the root specifications, the root specifications govern until this directory is corrected. Source/tests establish AS-IS behavior; target invariants and path-specific persistence/recovery guarantees are stated explicitly, with deviations in [`alignment-plan.md`](alignment-plan.md). Durable choices belong in the specifications or [`docs/decisions/`](../decisions/README.md).

## Reading order

1. [`subsystems/workspace-config-authorization.md`](subsystems/workspace-config-authorization.md) — workspace identity, configuration, authorization, and daemon runtime state inputs.
2. [`subsystems/indexing-storage.md`](subsystems/indexing-storage.md) — scan planning, extraction orchestration, writer-session ownership, staging/publication, recovery, native index storage.
3. [`subsystems/extraction.md`](subsystems/extraction.md) — file format dispatch, text/code/Markdown extraction, code-outline metadata, limits.
4. [`subsystems/retrieval-context-rag.md`](subsystems/retrieval-context-rag.md) — route planning, ranking/fusion, symbol search, context selection, RAG composition.
5. [`subsystems/models-artifacts.md`](subsystems/models-artifacts.md) — model catalog, artifact verification/cache, runtime lifecycle, embedding execution.
6. [`subsystems/interfaces-daemon.md`](subsystems/interfaces-daemon.md) — CLI, MCP, daemon HTTP/protocol, job/watch/runtime orchestration, installer boundaries.
7. [`subsystems/observability-host-integration.md`](subsystems/observability-host-integration.md) — shared redaction/logging primitives and host-native filesystem/process integration.
8. [`contracts.md`](contracts.md) — cross-subsystem public/persisted/protocol/error/cancellation contracts.
9. [`native.md`](native.md) — zvec/native model SDK boundary, patch stack, qualification and platform constraints.
10. [`verification.md`](verification.md) — verification matrix, fixtures, benchmark/resource evidence rules.
11. [`alignment-plan.md`](alignment-plan.md) — implementation alignment ledger, resolved/retained `deslop-please` dispositions, and implementation safety boundaries.

## Scope and maintenance

Each subsystem specification states purpose, responsibilities, non-responsibilities, dependencies, ownership, data flow, algorithms, invariants, failure semantics, and verification requirements. Update the relevant file when changing ownership, persistence, lifecycle, failure behavior, or public behavior. Do not update specifications to legitimize an accidental implementation detail; either fix the implementation or explicitly record a new decision/requirement.
