# ADR 0005: Production code-outline integration, no parser research in product architecture

- Status: Accepted (2026-12-19)
- Scope: code structure extraction

## Context

Structural metadata improves symbol search/chunking, but parser experiments and decomposed grammars add complexity. The product integrates the production `code-outline` crate for supported languages. Experimental parser work should not dictate product architecture or silently replace production extraction.

## Decision

- Supported languages (C, C++, C#, Go, Java, JavaScript, Python, Rust, TypeScript) use the integrated production `code-outline` frontend through a private engine adapter, producing declaration metadata (type/name/scope/signature/documentation/visibility/language) and outline text.
- The adapter isolates external crate types from engine domain/storage/public contracts. Extraction dispatch remains engine-owned and independent of models/CLI/storage internals.
- Unsupported/parse-failed content follows deterministic plain-text fallback/skip rules without fabricating structural metadata; no experimental parser decomposition is part of production architecture.
- Code-outline version changes are verified by language fixtures and regression tests.

## Alternatives considered

- Productizing experimental parser decomposition: rejected for current product; remains separate research track requiring authorization.
- Ad hoc per-language parsing scattered across indexing: rejected, duplicated policy/unsafe parser ownership.
- Treating all code as plain text: rejected, loses established symbol/outline capability.

## Consequences / verification

Fixture tests cover all supported languages, Markdown metadata, malformed input, encodings/ranges, and deterministic fallback. Parser research/benchmarks remain historical evidence; structural refactors keep extraction one-way dependencies and preserve source-addressable metadata.
