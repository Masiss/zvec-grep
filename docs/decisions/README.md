# Architecture Decision Records

This directory holds **product-wide** architecture decisions for ZVEC-GREP. They are concise, durable records of decisions that shape boundaries, ownership, persistence, execution paths, or qualification. They summarize and anchor the normative specifications in [`PRODUCT.md`](../../PRODUCT.md), [`ARCHITECTURE.md`](../../ARCHITECTURE.md), and [`ENGINEERING.md`](../../ENGINEERING.md).

Historical research decisions under [`docs/rag/adr/`](../rag/adr/README.md) and experiments under `research/` remain scoped to their historical research context and do not override these records. Accepted records are not silently rewritten; superseding decisions link to the record they replace.

## Index

| ADR | Decision | Status |
|---|---|---|
| [0001](0001-rust-native-modular-monolith.md) | Rust-native engine-centered modular monolith; retire TypeScript | Accepted |
| [0002](0002-separate-lexical-and-indexed-paths.md) | Direct lexical and indexed retrieval are separate execution paths | Accepted |
| [0003](0003-engine-api-and-boundary-adapters.md) | Typed engine API with explicit one-way boundaries and minimal adapters | Accepted |
| [0004](0004-workspace-index-ownership-publication-recovery.md) | One workspace writer, atomic generation publication, recover prior state | Accepted |
| [0005](0005-production-code-outline-boundary.md) | Use integrated production code-outline; keep parsers out of product architecture | Accepted |
| [0006](0006-native-index-pin-and-optional-capabilities.md) | Pinned zvec stack; HNSW default; Flat/graph optional; qualify native changes | Accepted |
| [0007](0007-model-artifacts-runtime-and-authorization.md) | Engine-owned model catalog/artifacts/runtimes with explicit authorization and bounded reuse | Accepted |
| [0008](0008-daemon-runtime-and-interface-coordination.md) | Daemon owns resident workspace/job state; interfaces adapt without duplicating engine semantics | Accepted |
| [0009](0009-canonical-knowledge-authority.md) | Product specs and product ADRs govern; historical research is evidence only | Accepted |

## Template

New records should state status/date, context and problem, decision, alternatives/rejected options, consequences/invariants, and verification/links. Keep each record focused; put detailed mechanics in the subsystem specifications.
