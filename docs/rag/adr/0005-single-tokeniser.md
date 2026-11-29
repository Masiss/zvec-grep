# ADR 0005 — one shared tokeniser for every selector

**Status:** accepted (2026-11-29). Implemented on `experiment/rag-single-tokenizer`, merged into the
research branch after a byte-identical gate.

## Context

Three copies of `query_terms` and separate identifier/token helpers existed in `context.rs`,
`ranking/query.rs` and `direct_file.rs`. During the 2026-11 round this duplication caused a real error:
a spec assumed `indexed_search::text` existed on the base branch when it only existed on the experiment
branch, and a symbol-anchoring task had to widen visibility in `ranking/query.rs` as a workaround.

## Decision

All selectors use the single `indexed_search::text` tokeniser (`query_terms`, `identifiers`,
`identifiers_in`, `informative`, `tokens`, ASCII helpers). No local copies.

## Consequences

- Tokenisation changes are one edit and one test surface.
- The merge must stay quality-neutral: it is accepted only with `NODRIFT_OK` and packs byte-identical.
- Code that needs identifiers takes them from `text::*`, not from `ranking::explicit_identifiers`
  (which only sees backtick-quoted names).

## Evidence

Branch diff (`3b79c87`, rebased `d763b2d`): 7 files, +206/−100; measured neutral (128/128 and 240/240
byte-identical, 773 = 773 hit vectors); suites 874/183/63 green.
