# Architecture Decision Records

This directory holds **product-wide canonical** architecture decisions for ZVEC-GREP: concise, durable decisions shaping boundaries, ownership, persistence, execution paths, qualification, and knowledge authority. They anchor the canonical overviews [`PRODUCT.md`](../../PRODUCT.md), [`DESIGN.md`](../../DESIGN.md), [`ARCHITECTURE.md`](../../ARCHITECTURE.md), [`ENGINEERING.md`](../../ENGINEERING.md), and [`PERFORMANCE.md`](../../PERFORMANCE.md), and are applied through detailed subsystem specifications.

Project knowledge/evidence lives under `docs/rag/`, `docs/refactor/`, `docs/release/`, dated reports, `docs/archive/v1/`, `docs/archive/workspace-history/`, `research/`, and project benchmark suites; it is inherited/cited for rationale but not duplicated here. RAG ADRs under [`docs/rag/adr/`](../rag/adr/README.md) are project knowledge for RAG research, not obsolete and not product-wide canonical decisions. Upstream documentation is separated by location/authority in [`docs/README.md`](../README.md). Accepted records are not silently rewritten; superseding decisions link to the record they replace.

## Index

| ADR | Decision | Status |
|---|---|---|
| [0001](0001-rust-native-modular-monolith.md) | Rust-native engine-centered modular monolith; retire TypeScript | Accepted |
| [0002](0002-separate-lexical-and-indexed-paths.md) | Direct lexical and indexed retrieval are separate execution paths | Accepted |
| [0003](0003-engine-api-and-boundary-adapters.md) | Boundary API/orchestration distinction, dependency kinds, and explicit one-way architectural direction | Accepted |
| [0004](0004-workspace-index-ownership-publication-recovery.md) | One writer policy owner, distinct resource locks/leases, path-specific publication/recovery | Accepted |
| [0005](0005-production-code-outline-boundary.md) | Integrated production code-outline and preserved extraction constraints | Accepted |
| [0006](0006-native-index-pin-and-optional-capabilities.md) | Pinned zvec stack, preserved native design constraints, HNSW default, optional Flat/graph | Accepted; default superseded by 0010 |
| [0007](0007-model-artifacts-runtime-and-authorization.md) | Engine-instance model runtime leases, verified artifacts, explicit authorization | Accepted |
| [0008](0008-daemon-runtime-and-interface-coordination.md) | Daemon owns resident runtime/job state; engine owns cross-process writer admission | Accepted |
| [0009](0009-canonical-knowledge-authority.md) | Canonical specs, project knowledge, and upstream docs separated by origin/location/authority | Accepted |
| [0010](0010-default-flat-vector-index.md) | Flat is default for new vector collections; HNSW remains optional/readable without automatic migration | Accepted |

## Template

New records state status/date, context/problem, decision, rejected alternatives, consequences/invariants, and verification/links. Keep records concise; detailed mechanics belong in subsystem specifications, supporting rationale/evidence in project knowledge.
