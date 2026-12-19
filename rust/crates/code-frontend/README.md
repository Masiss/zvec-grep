# code-frontend (Phase 10 experimental)

Shared TypeScript/JavaScript frontend research prototype for unified parsing
infrastructure. It is independent of the production `code-outline` crate.

## Contents

- `lex_core`: shared lexical scanners (identifiers, strings, templates, regex,
  numbers, comments, JSX-helpers, punctuation grouping) used by both the
  streaming outline lexer and the deep-fact lexer in `code-facts`.
- `grammar`: shared keyword/modifier/ASI recognition helpers used by both
  execution paths.
- `lexer` + `js`: specialized streaming outline path (streaming token cursor,
  body skipping, rich declaration/doc/scope output contract). The JS outline
  parser is adapted from the Phase 8A code-outline JS frontend and emits the
  same declaration contract.
- `parse_js_outline`: streaming outline entry point. It does not allocate a
  full token vector and does not build facts, resolver, or CFG state.

The deep specialized path remains in `code-facts`, which consumes the shared
lexical/grammar core and preserves its Phase 9 facts contract unchanged.
