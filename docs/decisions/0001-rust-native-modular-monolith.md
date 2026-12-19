# ADR 0001: Rust-native engine-centered modular monolith

- Status: Accepted (2026-12-19)
- Scope: product implementation and repository architecture

## Context

The repository contained a retired TypeScript implementation, an upstream-influenced layout, and a Rust engine with multiple surfaces. The product needs one maintainable implementation and clear ownership; a rewrite or microservice/crate decomposition would add complexity without a current need.

## Decision

- Rust is the sole product implementation. The TypeScript implementation is retired and preserved only in the upstream legacy archive as provenance/evidence.
- The Cargo workspace and production crates live at repository root.
- `zg-engine` remains an engine-centered modular monolith: one public typed application boundary (`ZvecGrep`) and private internal modules for retrieval, indexing, extraction, models, storage coordination, config/authorization, and recovery.
- CLI, daemon, MCP, and host integrations are boundary adapters, not alternative engines. Keep real native/protocol/schema boundaries; do not add generic internal abstraction layers.

## Alternatives considered

- Parallel TypeScript/Rust product implementations: rejected, creates semantic drift and double maintenance.
- Microservices or many small policy crates: rejected, no independent deployability; increases interface/DTO overhead.
- Full engine rewrite: rejected, violates behavior/resource-contract preservation and evidence base.

## Consequences / verification

Public contracts/ranking/embedding defaults/index format/recovery behavior are preserved through structural work. Crate/module directions are defined in `ARCHITECTURE.md`; structural debt is tracked in `docs/specifications/alignment-plan.md` and verified by repository checks plus regression/native qualification where relevant.
