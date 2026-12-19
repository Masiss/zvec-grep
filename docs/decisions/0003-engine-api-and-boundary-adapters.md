# ADR 0003: Boundary API/orchestration distinction and dependency rules

- Status: Accepted (2026-12-19; refined after owner review)
- Scope: crate/module dependencies, public contracts, boundary adapters

## Context

CLI, daemon, MCP, protocol, engine, and native layers accumulated duplicated policy and cycles (e.g. MCP importing CLI helpers; engine modules cross-importing orchestration). A blanket "every module cycle is forbidden" rule or static-analysis graph purity would overcorrect and encourage duplicate DTOs/wrappers.

## Decision

- `ZvecGrep` typed methods/request/result/evidence types are the public application boundary. **API contracts** (boundary data) are distinct from **application orchestration** (private services implementing planning/admission/recovery/ranking/context/model lifecycle). In-process services use the owning contract directly; do not create mirror DTO/conversion layers or generic command buses/adapters between in-process callers.
- Boundary adapters exist only for real serialization/process/FFI/schema boundaries: native FFI, daemon wire protocol, MCP schemas/session, CLI parsing/rendering, host integration. Protocol/MCP DTOs exist where wire/schema compatibility requires them.
- Distinguish **crate dependencies** (Cargo/export surface), **architectural dependencies** (who calls/mutates policy/state/I/O/ownership), and **internal module coupling**. MCP must not depend on CLI; shared query/path/config semantics move to their engine/domain owner (not a "common" crate). Leaf/native/observability/model-helper crates stay independent of engine/surfaces.
- Prevent reverse architectural dependencies and orchestration/policy/ownership cycles. Not every internal module cycle is forbidden: shared data types/import edges/mutually recursive pure helpers owned by one domain may remain; move shared data to its owning layer rather than duplicating it or exporting internals solely to break imports.
- Authorization preflight/grant management remains an explicit engine helper surface so callers can inspect/record consent before opening storage/models/network.

## Alternatives considered

- Generic ports/adapters/DTO registry for every internal service: rejected—unnecessary complexity without multiple implementations.
- Ban every module cycle: rejected—conflates data-sharing/import graphs with ownership/policy direction and invites duplicate types/common crates.
- Allow policy/ownership cycles with callback traits: rejected—obscures lifecycle/lock semantics.
- Keep MCP dependent on CLI commands/helpers: rejected—makes CLI surface a hidden dependency of agent transport.

## Consequences / verification

Dependency kinds/rules are normative in `ARCHITECTURE.md` section 3.3 and `docs/specifications/contracts.md`. Cycle/dependency findings are resolved by ownership moves or documented data-only edges; the deslop ledger tracks baseline diagnostics without a zero-score mandate. Verification uses workspace manifests/tests, targeted ownership boundary tests, and structural review after changes.
