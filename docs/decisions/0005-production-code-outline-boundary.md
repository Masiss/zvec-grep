# ADR 0005: Integrated production code-outline and preserved extraction constraints

- Status: Accepted (2026-12-19; refined after owner review)
- Scope: code structure extraction and source chunk ownership

## Context

Structural metadata improves symbol search/chunking, while experimental parser decomposition adds complexity. Production integration uses `code-outline`; project research contains rejected parser alternatives and resource constraints that should not be lost.

## Decision

- Supported code languages (C, C++, C#, Go, Java, JavaScript, Python, Rust, TypeScript) use the production `code-outline` crate through a private engine adapter supplying declaration metadata/outline; extraction owns format dispatch, source-addressable bounded chunks, Markdown metadata, deterministic plain-text fallback, and per-file skip/failure reasons.
- Experimental parser decomposition/alternative semantic frontends remain research, not production architecture. Do not add per-surface parsers or reparse stored declaration metadata on query.
- Preserve extraction constraints: declaration bodies opaque to outline, valid source byte/line mapping, deterministic ordering, bounded sizes/stack, encoding/failure containment, and streaming token-density detection without unnecessary duplicate full-file materialization.
- Code-outline version changes are verified by language/range/fallback fixtures; project knowledge records parser decision evidence under `docs/refactor/` and native/extraction reports.

## Alternatives considered

- Productizing experimental parser decomposition: rejected for current product; separate research track requires authorization.
- Ad hoc per-language parsing in indexing/CLI/MCP: rejected—duplicated ownership/unsafe parser semantics.
- Treating all code as plain text: rejected—loses established symbol/outline capability.

## Consequences / verification

Specification in `docs/specifications/subsystems/extraction.md`. Tests cover supported languages, Markdown, malformed input/encodings/ranges, deterministic fallback, bounded/adversarial inputs, and code-outline version regression.
