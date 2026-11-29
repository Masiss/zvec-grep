# Arm P1 execution report — bounded opt-in potion similarity rerank

Date: 2026-11-27  
Preregistration: `/home/masis/.cache/zvec-grep/rag-potion-rerank-20261127/P1-PREREG.md`  
Repository: `/home/masis/src/zvec-grep-rust-rag-20261126`  
Base HEAD: `3178c8fcba40697054ed564c31a6c1be200dda3c` (unchanged; no commit/merge/push)

## Result

Implemented Arm P1 as a default-off fragment-flow-only rerank. The engine now:

- activates only when `ZVEC_RAG_POTION_RERANK` is exactly `1`, the fragment flow
  is already active, the configured model reference is
  `local/potion-code-16m-v2`, and a vector route with a matching existing query
  embedding is available;
- reuses the query vector produced by the existing vector embedding path and
  calls the same model lease with `EmbeddingPurpose::Document` for candidate
  fragment texts (no second model, no new cache, no model identity change);
- embeds at most 64 candidate fragments per query, selected as the bounded
  prefix of the loaded fragment candidate pool;
- computes a cosine similarity, clamps it to `[0, 1]`, and adds at most a
  fixed `0.08` term (`WEIGHT`) to existing fragment relevance;
- keeps the existing relevance sort primary, then existing rank and entity id
  for deterministic ties;
- fails closed (no rerank, no new query error) on missing route/model/vector,
  empty text, shape mismatch, non-finite values, or embedding failure;
- records `potion_bonus` on `SearchRankingTrace` only when rerank is active. The
  field is `Option<f64>` with `default`/`skip_serializing_if`, so flag-off trace
  JSON and TES/entity-flow ranking traces remain unchanged;
- adds a `potion_rerank` timing entry only when the arm is active.

All runtime failures in the rerank preparation are deliberately skipped rather
than converted into a new search error, preserving flag-off/fail-closed
behavior.

## Changed files

Production:

- `rust/crates/zg-engine/src/pipelines/indexed_search/potion_rerank.rs` (new):
  flag parsing, 64-candidate prefix, bounded bonus construction, cosine helper.
- `rust/crates/zg-engine/src/pipelines/indexed_search/mod.rs`: module wiring.
- `rust/crates/zg-engine/src/pipelines/indexed_search/pipeline.rs`:
  `embed_fragments` on the two existing search embedding runtime impls,
  fail-closed preparation helper, hook into fragment flow, conditional timing.
- `rust/crates/zg-engine/src/pipelines/indexed_search/ranking/mod.rs`:
  optional potion term in fragment relevance, deterministic tie ordering,
  trace field population; `fragment_text` exposed within `indexed_search`.
- `rust/crates/zg-engine/src/api/context.rs`: optional `potion_bonus` trace field.

Tests:

- `rust/crates/zg-engine/src/pipelines/indexed_search/ranking/tests.rs`:
  six gold-blind focused tests (listed below); existing `rank_fragments` calls
  updated for the new explicit `None` argument.

The two pre-existing untracked plan documents under `rust/docs/` were not
touched. No TES, context budget, caps, model identity, index/storage/config,
defaults, benchmarks, daemon, docs, or other arms were changed.

## Tests added

All six are in `pipelines/indexed_search`; none uses gold data or case literals:

1. `potion_rerank::tests::flag_requires_exact_one` — exact-string `1` gate.
2. `potion_rerank::tests::potion_bonus_is_bounded_and_rejects_malformed_vectors`
   — bonus range `[0, 0.08]`, dimension and NaN rejection.
3. `ranking::tests::potion_flag_off_preserves_fragment_scores_and_trace`
   — no-rerank scores match the existing formula, trace field absent in value.
4. `ranking::tests::potion_bonus_is_bounded_and_cannot_overturn_a_wider_gap`
   — score delta equals the bounded bonus and cannot reverse a wider gap.
5. `ranking::tests::potion_ranking_breaks_ties_deterministically_and_records_trace`
   — ties by original rank then id; trace field present and valued.
6. `ranking::tests::potion_preparation_embeds_bounded_candidates_only_when_enabled`
   — no embedding call when disabled; exactly 64 texts from a 65-hit pool when
   enabled, using a fixture implementing the search runtime trait.

## Commands and results

Common environment for every cargo command:

```text
CARGO_TARGET_DIR=/home/masis/.cache/zvec-grep/rag-engine-port-20261127/target
CARGO_BUILD_JOBS=2
TMPDIR=/tmp/zvec-grep-potion-rerank-20261127
ORT_DYLIB_PATH=/home/masis/.cache/zvec-grep/rag-engine-port-20261127/bundle-tes-clean/lib/libonnxruntime.so.1
```

Run from `/home/masis/src/zvec-grep-rust-rag-20261126/rust`:

1. `cargo fmt --all` — passed, no output.
2. `cargo test -p zg-engine --lib potion -- --nocapture` — passed:
   `6 passed; 0 failed; 0 ignored; 0 measured; 865 filtered out`.
3. `cargo test -p zg-engine --lib indexed_search::` — passed:
   `118 passed; 0 failed; 1 ignored; 0 measured; 752 filtered out`. The single
   ignored test is the pre-existing opt-in replay test, not added or changed.
4. `cargo fmt --all -- --check` — passed (`FMT_CHECK_PASS`).

Resource check before build: `df -h` showed 11G free on `/`, `free -h` showed
5.3Gi available, and the prescribed target directory already contained a 7.9G
incremental build. No download or reindex was attempted.

Not run by design: full `zg-engine --lib` suite, workspace tests, release build,
benchmarks v2.1/v3.1, latency/p95, tuning, reindex, daemon restart, commit,
merge, push, or deploy. These remain parent gates under the preregistration.

## Concerns / residual risks

- Focused tests use fixture embeddings; no real potion model inference or
  quality/latency measurement was run. Parent gates still need frozen-benchmark
  confirmation and p95 validation.
- The rerank is intentionally restricted to the exact catalog reference
  `local/potion-code-16m-v2`; other model configurations fail closed even with
  the flag on.
- Candidate texts are the existing fragment source-text slice (via
  `fragment_text`), not the richer index-time metadata-prefixed vector text;
  similarity scale may differ from index embeddings.
- The bounded candidate prefix is taken from loaded fragment candidates before
  rule ranking; a rule-promoted hit outside the first 64 receives no potion
  term.
- `SearchRankingTrace` gains one optional field. Serialized flag-off traces are
  unchanged because it is skipped when `None`, but external struct-literal
  constructors would need the new field.
- `potion_bonus` is recorded on hits with tracing enabled; a separate
  `potion_rerank` timing entry is emitted whenever the arm is active.

Working tree: five modified files plus the new module; no staged files. HEAD is
still `3178c8fcba40697054ed564c31a6c1be200dda3c`.

```acceptance-report
{
  "criteriaSatisfied": [
    {
      "id": "criterion-1",
      "status": "satisfied",
      "evidence": "Opt-in fragment-flow rerank implemented in potion_rerank.rs, pipeline.rs and ranking/mod.rs with exact '1' flag, 64-candidate cap, 0.08 fixed bonus, deterministic rank/id ties, fail-closed preparation and optional trace field; no TES/budget/index/model/default changes."
    },
    {
      "id": "criterion-2",
      "status": "satisfied",
      "evidence": "Six focused potion tests and 118 indexed_search tests passed; cargo fmt --all and fmt --check passed; exact commands, changed files and residual risks recorded in this report; git diff --cached --quiet passed."
    }
  ],
  "changedFiles": [
    "rust/crates/zg-engine/src/api/context.rs",
    "rust/crates/zg-engine/src/pipelines/indexed_search/mod.rs",
    "rust/crates/zg-engine/src/pipelines/indexed_search/pipeline.rs",
    "rust/crates/zg-engine/src/pipelines/indexed_search/potion_rerank.rs",
    "rust/crates/zg-engine/src/pipelines/indexed_search/ranking/mod.rs",
    "rust/crates/zg-engine/src/pipelines/indexed_search/ranking/tests.rs"
  ],
  "testsAddedOrUpdated": [
    "rust/crates/zg-engine/src/pipelines/indexed_search/potion_rerank.rs",
    "rust/crates/zg-engine/src/pipelines/indexed_search/ranking/tests.rs"
  ],
  "commandsRun": [
    {
      "command": "cargo fmt --all",
      "result": "passed",
      "summary": "formatted workspace with prescribed env; no output"
    },
    {
      "command": "cargo test -p zg-engine --lib potion -- --nocapture",
      "result": "passed",
      "summary": "6 passed, 0 failed, 865 filtered out"
    },
    {
      "command": "cargo test -p zg-engine --lib indexed_search::",
      "result": "passed",
      "summary": "118 passed, 0 failed, 1 pre-existing ignored, 752 filtered out"
    },
    {
      "command": "cargo fmt --all -- --check",
      "result": "passed",
      "summary": "FMT_CHECK_PASS"
    },
    {
      "command": "git diff --cached --quiet",
      "result": "passed",
      "summary": "NO_STAGED_FILES"
    }
  ],
  "validationOutput": [
    "focused potion tests: 6 passed; 0 failed",
    "indexed_search module tests: 118 passed; 1 pre-existing ignored; 0 failed",
    "cargo fmt --all -- --check: pass",
    "HEAD 3178c8fcba40697054ed564c31a6c1be200dda3c unchanged; no staged files"
  ],
  "residualRisks": [
    "No real-model inference, benchmark quality gate, latency/p95, or release build was run; those are parent gates.",
    "Rerank is limited to exact local/potion-code-16m-v2 reference and fails closed elsewhere.",
    "Candidate text is fragment source text rather than index-time metadata-prefixed vector text.",
    "Only the first 64 loaded fragment candidates can receive a potion term.",
    "SearchRankingTrace gains an optional field; flag-off JSON is unchanged."
  ],
  "noStagedFiles": true,
  "diffSummary": "Added a bounded opt-in potion rerank module and wired it into the existing fragment ranking with fail-closed embedding preparation, deterministic sort, conditional timing and optional trace field; added six gold-blind tests.",
  "reviewFindings": [
    "no blockers found"
  ],
  "manualNotes": "Artifact path is authoritative: /home/masis/.cache/zvec-grep/rag-potion-rerank-20261127/SUBAGENT-REPORT.md. Two pre-existing untracked rust/docs plan files were left untouched."
}
```
