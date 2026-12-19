# ADR 0003: Typed engine API with explicit one-way boundaries

- Status: Accepted (2026-12-19)
- Scope: crate/module dependencies and interfaces

## Context

CLI, daemon, MCP, protocol, engine, and native layers accumulated duplicated policy and cycles (for example MCP importing CLI helpers, engine modules cross-importing orchestration). Static-analysis thresholds alone are not an architectural goal.

## Decision

- `ZvecGrep` typed methods/request/result types are the engine boundary. Private engine services implement behavior; no generic command bus/operation envelope/adapter registry.
- Boundary adapters are retained only where a real boundary exists: native FFI, daemon wire protocol, MCP schemas/session, CLI parsing/rendering, host-native integration.
- Dependency direction is one-way per `ARCHITECTURE.md`: surfaces → engine/public contracts → engine internals → lower domain/storage/native adapters. MCP does not depend on CLI; leaf crates do not depend on engine policy.
- Shared data belongs in the domain/owner that defines it, not exported from orchesators to break cycles. Authorization preflight is an explicit engine helper surface because callers must inspect/grant consent before opening storage/models/network.
- Do not add wrappers/getters/helper crates merely to satisfy static analysis. Relocate/merge concrete logic when ownership is misplaced.

## Alternatives considered

- Generic internal ports/adapters or DTO registry for every service: rejected, complexity without multiple implementations.
- Allow cycles with callback traits: rejected, obscures policy ownership and lifetime/lock behavior.
- Keep MCP coupled to CLI command helpers: rejected, makes CLI command surface a hidden dependency of agent transport.

## Consequences / verification

Dependency direction, public export surfaces, and protocol/schema boundaries are tested/visible in Cargo manifests and module visibility. Cross-crate/engine cycle findings are resolved by ownership moves; retained data-only edges are documented in `alignment-plan.md`. Structural changes rerun regression tests and `deslop-please`.
