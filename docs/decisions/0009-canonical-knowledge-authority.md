# ADR 0009: Canonical product knowledge and provenance separation

- Status: Accepted (2026-12-19; refined after owner review)
- Scope: documentation, knowledge management, engineering decisions

## Context

Inherited upstream documentation, accumulated project research/design/benchmarks, and the new canonical specifications coexisted with stale paths/status and differing authority. A blanket "old = obsolete" rule would discard valuable project rationale/measurements; treating upstream material as product authority would let inherited docs override the Rust-native product.

## Decision

- Maintain three distinct groups by origin/location/authority (mapped in `docs/README.md`):
  1. **Canonical specifications:** `PRODUCT.md`, `DESIGN.md`, `ARCHITECTURE.md`, `ENGINEERING.md`, `PERFORMANCE.md`, `docs/specifications/`, and product-wide `docs/decisions/`. The 2026-12-26 documentation consolidation adds user-observable design and a bounded performance-evidence overview; it does not promote dated receipts or project research to contract authority.
  2. **Project knowledge:** our accumulated design/research/benchmark/decision/qualification knowledge (`docs/rag/`, `docs/refactor/`, `docs/release/`, dated reports, `docs/archive/v1/`, `docs/archive/workspace-history/`, `research/`, project benchmark suites/evidence, native rationale). It is not automatically obsolete or historical by age; validity depends on content/current source/established decisions. Canonical specs inherit/cite its rationale, constraints, evidence, and rejected approaches.
  3. **Upstream documentation:** original TypeScript archive (`docs/archive/typescript-legacy/`), inherited upstream benchmark docs/suites, vendored dependency docs (`crates/zvec-rust`), and upstream portions of mixed docs/README. Preserve provenance; it does not define current product architecture, though factual dependency/API behavior matters where integrated unchanged.
- Mixed documents preserve provenance and mark applicable/current parts. Do not create parallel copies, delete evidence, or mechanically classify older ZVEC-GREP docs as obsolete.
- Specifications distinguish canonical target/contracts from AS-IS source/tests and TO-BE corrections (`alignment-plan.md`). Individual superseded claims/statuses are marked/limited without discarding technical lessons.

## Alternatives considered

- Treat all inherited/old docs as obsolete: rejected, loses rationale, constraints, benchmarks, rejected approaches, and auditability.
- Treat upstream/old project docs as authority: rejected, contradicts current Rust-native product/decisions and causes stale decisions.
- Copy research history into canonical specs: rejected, creates duplication and authority confusion; cite project knowledge for depth instead.

## Consequences / verification

`docs/README.md` maps groups/locations/authority and mixed-document provenance. Canonical specs cite project knowledge for design constraints; project evidence is preserved; upstream docs remain clearly scoped. Documentation changes verify links/provenance and avoid claiming unperformed implementation/qualification.
