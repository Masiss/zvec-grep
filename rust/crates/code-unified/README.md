# code-unified (Phase 10 experimental)

Unified profile facade over the shared frontend and deep-fact engine.

`analyze(source, Profile)` selects an analysis level:

- `Outline`: streaming `code-frontend` outline path (no full token vector or
  deep-fact pipeline; rich outline contract preserved).
- `References`, `Operations`, `ControlFlow`, `Full`: deep-fact parser with the
  requested capability gates (same facts contract as `code-facts`).

This crate is an experiment for comparing a unified profile API against
specialized entry points; it does not merge the parser implementations or
project the outline contract into a lossy fact schema.
