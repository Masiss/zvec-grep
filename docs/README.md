# Documentation map

## Canonical product knowledge (authoritative)

Start with the root specifications. They define the current product and override upstream documentation, archived notes, old research designs, release snapshots, and dated reports:

- [`PRODUCT.md`](../PRODUCT.md) — product identity, capabilities, quality requirements, boundaries, and non-goals.
- [`ARCHITECTURE.md`](../ARCHITECTURE.md) — target architecture, responsibilities, dependency direction, data flow, ownership, lifecycle, persistence, security, and current deviations.
- [`ENGINEERING.md`](../ENGINEERING.md) — engineering principles, compatibility, resource efficiency, verification, native, and documentation obligations.
- [`CONTRIBUTING.md`](../CONTRIBUTING.md) — practical build/test/contribution commands and conventions.
- [`PLAN.md`](../PLAN.md) — current roadmap/status and active refinement scope.
- [`README.md`](../README.md) — user/operational behavior, builds, packaging, and CLI/MCP usage guide (subordinate to the specifications and current source/tests).
- [`AGENTS.md`](../AGENTS.md) and [`crates/AGENTS.md`](../crates/AGENTS.md) — repository-scoped operational guidance for agents.

## Source-of-truth matrix

| Question | Authoritative source |
|---|---|
| What is the product/promise/boundary/non-goal? | [`PRODUCT.md`](../PRODUCT.md) |
| How is it structured; what owns what; allowed dependencies/data flow/lifecycle/security? | [`ARCHITECTURE.md`](../ARCHITECTURE.md) and subsystem specs |
| How must changes be engineered, verified, instrumented, and documented? | [`ENGINEERING.md`](../ENGINEERING.md), [`specifications/verification.md`](specifications/verification.md), practical commands in [`CONTRIBUTING.md`](../CONTRIBUTING.md) |
| What is the exact contract of a subsystem or boundary? | Relevant file under [`specifications/`](specifications/README.md) |
| Why was a durable architecture choice made? | Product-wide ADR under [`decisions/`](decisions/README.md); historical RAG ADRs under [`rag/adr/`](rag/adr/README.md) are research history only |
| What is being worked on now and what is known debt? | [`PLAN.md`](../PLAN.md), [`specifications/alignment-plan.md`](specifications/alignment-plan.md) and current source/tests |
| How do I operate/build/package/use CLI/MCP? | [`README.md`](../README.md) (subordinate to specs/source) |
| What was researched, measured, archived, or released in the past? | `docs/archive/`, `docs/rag/`, `docs/release/`, `docs/refactor/`, dated reports, `research/`, `benchmarks/` — evidence only |

## Detailed specifications

- [`specifications/README.md`](specifications/README.md) — reading order and scope.
- [`specifications/subsystems/`](specifications/subsystems/) — workspace/config/authorization, indexing/storage, extraction, retrieval/context/RAG, models/artifacts, interfaces/daemon.
- [`specifications/contracts.md`](specifications/contracts.md) — cross-subsystem API, error, persistence, protocol, cancellation, security, compatibility, and observability contracts.
- [`specifications/native.md`](specifications/native.md) — pinned zvec/native/model SDK boundary and qualification.
- [`specifications/verification.md`](specifications/verification.md) — verification matrix and performance/resource evidence protocol.
- [`specifications/alignment-plan.md`](specifications/alignment-plan.md) — AS-IS/TO-BE reconciliation ledger, deslop-please disposition rules, and safety boundaries.

## Product-wide decisions

- [`decisions/README.md`](decisions/README.md) — architecture decision records 0001–0009 for implementation language/monolith, retrieval path separation, API/boundaries, index ownership/publication/recovery, code-outline, native pin/optional capabilities, models/authorization, daemon/interfaces, and canonical knowledge authority.

## Historical evidence (preserved, non-authoritative)

- [`archive/`](archive/) — retired TypeScript implementation, v1 artifacts, and pre-reset workspace/history handoffs.
- [`refactor/`](refactor/) — dated architecture discovery, reset planning, and earlier refactor checkpoints. [`architecture-reset-20261219.md`](architecture-reset-20261219.md) records reset qualifications/rollback evidence.
- [`rag/`](rag/) — dated RAG research, design proposals, experiment reports, pipeline handoffs, and historical RAG ADRs. Superseded for product decisions by root specs/`decisions/`; paths may refer to pre-reset layout.
- [`release/`](release/) — historical release-candidate package/qualification records (not current release status).
- Dated reports/diagnostic files at this directory level and under `research/`/`benchmarks/` — performance, investigation, and benchmark evidence. Do not derive current product requirements from them.

Historical material is kept for provenance and auditability. Where it conflicts with current Rust source/tests or canonical specifications, current source/specifications govern.
