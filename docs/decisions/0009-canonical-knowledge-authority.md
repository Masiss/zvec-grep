# ADR 0009: Canonical product knowledge and historical evidence separation

- Status: Accepted (2026-12-19)
- Scope: documentation, knowledge management, engineering decisions

## Context

Inherited upstream documentation, archived implementation notes, historical RAG architecture specs, release snapshots, benchmark reports, and handoffs coexisted with current Rust code. They contained stale paths/status and could be mistaken for current authority, causing agents/engineers to derive decisions from obsolete sources.

## Decision

- Authoritative current knowledge lives in `PRODUCT.md`, `ARCHITECTURE.md`, `ENGINEERING.md`, `docs/specifications/`, and product-wide ADRs in `docs/decisions/`, supported by current Rust source/tests.
- Historical material under `docs/archive/`, `docs/rag/`, `docs/release/`, `docs/refactor/` dated reports, `research/`, and archived workspace history is preserved as evidence with no product authority. Upstream documentation describes upstream, not this product.
- Product-wide ADRs are distinct from historical RAG ADRs (`docs/rag/adr/`) and research decisions. When old material conflicts, current specs/source govern; conflicts are documented rather than silently choosing the convenient version.
- Specifications distinguish AS-IS, target invariants, and TO-BE corrections (see `alignment-plan.md`). Update authority docs/ADRs with behavior/ownership changes; do not rewrite historical evidence to pretend past plans were implemented.

## Alternatives considered

- Treat upstream/old research docs as authority: rejected, contradicts independent Rust-native product and causes stale decisions.
- Delete historical evidence: rejected, loses provenance, benchmarks, rejected approaches, and auditability.
- Keep undifferentiated docs tree: rejected, continued ambiguity for engineers/agents.

## Consequences / verification

`docs/README.md` maps canonical vs evidence sources; legacy/spec conflicts are marked superseded/scope-limited. Documentation changes verify links/commands and avoid claiming unperformed implementation/qualification.
