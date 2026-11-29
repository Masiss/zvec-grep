# Arm 1 implementation report

Date: 2026-11-27  
Worktree: `/home/masis/src/zvec-grep-rust-rag-20261126`  
Base HEAD: `3178c8fcba40697054ed564c31a6c1be200dda3c`  
Status: implemented, uncommitted, awaiting parent review/qualification.

## Scope

Implemented only the preregistered Arm 1 default-off identifier/action recall
arm. No Phase 0, H3R10 index repair, TES, no-activation, budget, cap, model,
index, storage, daemon, benchmark or qualification changes were made.

## Changed files

- `rust/crates/zg-engine/src/pipelines/indexed_search/identifier_recall.rs` (new)
- `rust/crates/zg-engine/src/pipelines/indexed_search/mod.rs` (module wiring)
- `rust/crates/zg-engine/src/pipelines/indexed_search/pipeline.rs` (opt-in integration + provenance test)

The two pre-existing untracked plan docs under `rust/docs/` were not modified.
No files were staged or committed.

## Design

- New env flag: `ZVEC_RAG_IDENTIFIER_RECALL=1`, accepted only for the exact
  string `1`. It is inert unless `ZVEC_RAG_FRAGMENT_FLOW` is already active,
  searchable files exist and `limit > 0`.
- Hop 1 derives at most 4 deterministic focused FTS queries from original route
  text only (code identifiers first, then content-word pairs/triples/singles).
  Original hybrid routes remain untouched; duplicate queries are skipped.
- At most 20 unique focused hits are examined. Their loaded entity content and
  code/markdown metadata feed deterministic snake_case and
  CamelCase/camelCase identifier extraction with generic stopword/keyword
  exclusions and first-occurrence deduplication.
- Hop 2 issues at most 12 unique exact identifier FTS routes (case-insensitive
  dedup), with existing recall initial depth (200) and FTS-only routes.
- Focused and identifier hits are fused through the existing recall path, so
  route IDs, queries, ranks, scores and trace provenance are preserved. When
  expansion yields hits, added routes are also included in RRF normalization
  and fragment ranking query features. With no expansion hits, the original
  routes are used exactly as before.
- `SearchPlanResult.routes` deliberately stays unchanged: added routes are
  internal recall/trace detail, avoiding any CLI/pack diagnostics surface change.

## Tests added

- `identifier_recall::tests::flag_accepts_only_explicit_one`
- `identifier_recall::tests::focused_routes_are_bounded_deterministic_and_stopword_free`
- `identifier_recall::tests::identifier_extraction_dedups_and_keeps_first_occurrence`
- `identifier_recall::tests::identifier_routes_are_bounded_and_unique_case_insensitively`
- `identifier_recall::tests::disabled_expansion_issues_no_routes`
- `identifier_recall::tests::expansion_is_bounded_and_keeps_route_provenance`
- `pipeline::tests::identifier_expansion_keeps_route_provenance_through_fusion`

Fixtures are synthetic and gold-blind; no case IDs, answer spans, benchmark
literals or hand-written synonyms are used.

## Validation

Common environment for all cargo commands:

```text
CARGO_TARGET_DIR=/home/masis/.cache/zvec-grep/rag-engine-port-20261127/target
CARGO_BUILD_JOBS=2
TMPDIR=/tmp/zvec-grep-identifier-recall-20261127
ORT_DYLIB_PATH=/home/masis/.cache/zvec-grep/rag-engine-port-20261127/bundle-tes-clean/lib/libonnxruntime.so.1
cwd=/home/masis/src/zvec-grep-rust-rag-20261126/rust
```

- `cargo fmt --all -- --check`: final PASS (initial check found formatting in
  the new module; formatted, then rechecked PASS).
- `cargo test -p zg-engine --lib identifier_recall -- --nocapture`: PASS, 6 passed, 0 failed.
- `cargo test -p zg-engine --lib indexed_search::pipeline -- --test-threads=1`: PASS, 25 passed, 0 failed.
- `cargo test -p zg-engine --lib indexed_search -- --test-threads=1`: PASS, 119 passed, 0 failed, 1 pre-existing ignored (`ranking::replay::replay_rule_ablation`, requires local fixed candidate snapshots).
- `git diff --check`: PASS.
- No full suite, build, benchmark, v2.1/held-out qualification or latency run was performed, per brief.

## Concerns / residual risks

- Quality, latency and C0 identity remain unqualified; parent review/qualification
  is the next gate. This implementation only proves mechanics and bounds.
- Focused phrase derivation uses generic stopwords/keywords, not case-specific
  synonyms; recall benefit on the eight proven assertions is not established here.
- Follow-up identifier routes are exact FTS only. Entity content is loaded from
  focused hits; no source file reads, model calls or vector routes are added.
- Expansion scores share existing rank/caps; added hits can be cut by the
  existing `rank_limit` before ranking, by design.
- The new module is larger than the pipeline diff mainly because of its
  synthetic test storage and explicit generic word lists.
