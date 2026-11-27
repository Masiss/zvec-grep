# RAG and benchmark root-cause analysis — 2026-11-27

Status: **DONE for source/frozen-evidence audit, Phase 1/2 runtime qualification,
RAG selected-surface normalization, and held-out v2 review. Overall held-out v2
qualification FAIL; no merge/promotion.**
The implementation is part of the project checkpoint; no gold, index, model,
benchmark, daemon, or deployment state was changed.

## Scope and evidence identity

- Worktree: `/home/masis/src/zvec-grep-rust-rag-20261126`
- Branch / committed base: `work/recover-rag-evidence-20261126` at
  `2c93560ffdcdaa2f41dd1d399a42f2073cbdc9fd`; `origin/work/...` at
  `6b6f29440a9bdd25499abd7ff45052f68ce591d7`.
- The Phase 1/2 implementation was uncommitted relative to `2c93560` at audit
  time in `context.rs`, `mod.rs`, `pipeline.rs`, `facet_recovery.rs`, and
  `fragment_recovery.rs`; it is not part of commit `2c93560` or the released
  binary receipt. This document records that source identity and its later
  project checkpoint.
- Main evidence: source under `rust/crates/zg-engine`, transport and CLI
  renderers, in-tree RAG analyzers, and frozen receipts under
  `/home/masis/.cache/zvec-grep/{rag-plan-execution-20261127,
  rag-phase5-heldout-eval-20261127,rag-bottleneck-investigation-20261127,
  rag-bottleneck-rust-20261127,rag-csharp-followup-20261127,
  rag-engine-port-20261127,fragment-coordinate-repair-20261126}`.
- The RAG worktree semantic search could not open its `.zvec-grep` symlink, so
  source discovery used focused `rg` plus direct reads. The original source
  audit ran no index build/rebuild, tests, benchmark replay, or runtime
  operation. This documentation-only update reads the current selector source
  and Phase 1 receipts. The parent reran focused tests, release build, the
  40-case qualification, and 24-case flag-off parity after selector hardening.

## Executive assessment

There is no single RAG bottleneck across all cases. The current evidence separates
into two different problems:

1. **HC04 was a query planning/recall miss; Phase 2 now recovers it.** The
   gold-bearing middle SQL entity was absent from the C0 raw candidate pool.
   The implemented multi-facet SQL source-completion route now identifies the
   source through agreement across facet lookups and reserves the complete
   indexed source union. HC04 is all-gold/exact and C# held-out reaches 8/8.
2. **HC03, HC06, and HR04 are selection-under-budget misses.** Their evidence is
   already present before selection and arrives too late or costs more than the
   remaining byte budget. The preregistered offline A1/C1 replays recover these
   cases, and Phase 1 now has matching engine runtime receipts for the audited
   source snapshot: 40/40 engine packs match offline, held-out Rust reaches
   8/8 all-gold and 10/10 exact, and held-out C# reaches 7/8 on both metrics.

The remaining work is generalization research, not promotion. Held-out v2 is a
valid 32-case benchmark and all 832 CLI/pack surface checks pass, but no arm gains
an all-gold case or exact span. C# A1 fails macro precision by `5.37e-6`; Rust A1
and C# C1F/ALL3 are neutral-to-slightly-positive. The full engine suite passes
889 tests with 0 failures and 28 ignored. No merge, push or deployment is
supported by this result.

The engine/offline parity result applies to the engine evidence-pack surface;
it does not establish that CLI stdout equals the scored pack. In particular, a
CLI run and an MCP run still do not serialize the same selected items, and the
older in-tree trace fallback scorer can score entity ranges as if they were
delivered fragment bytes. The newest C1 score is more trustworthy: its external
frozen scorer verifies source hashes and evaluates the union of half-open byte
ranges.

## Runtime map

```text
ContextOptions
  -> normalize_context_request
       query/queries => one primary group each, with FTS + vector routes
       explicit routes => supplemental groups
  -> context_from_index
       separate search per group unless fuse=true
  -> search_workspace_index
       embed vector routes -> adaptive recall -> entity aggregation
       -> fragment or entity fusion -> candidate load/cutoff -> ranking
  -> search_plan_to_context_items
       fragment byte range -> ContextItem.content + content_range
  -> build_context_result
       group_items -> selector/direct-file transform -> ContextResult.items
       -> optional Verified Evidence Pack assembled from content_range bytes
  -> MCP/CLI formatting (selected `items` for RAG fragment/direct recovery;
     legacy grouped output for ordinary indexed/rg searches)
```

Key source: [context.rs](/home/masis/src/zvec-grep-rust-rag-20261126/rust/crates/zg-engine/src/pipelines/indexed_search/context.rs),
[pipeline.rs](/home/masis/src/zvec-grep-rust-rag-20261126/rust/crates/zg-engine/src/pipelines/indexed_search/pipeline.rs),
[fragment_recovery.rs](/home/masis/src/zvec-grep-rust-rag-20261126/rust/crates/zg-engine/src/pipelines/indexed_search/fragment_recovery.rs),
[evidence.rs](/home/masis/src/zvec-grep-rust-rag-20261126/rust/crates/zg-engine/src/api/evidence.rs),
[rg_format.rs](/home/masis/src/zvec-grep-rust-rag-20261126/rust/crates/zg-transport-mcp/src/rg_format.rs), and
[CLI context renderer](/home/masis/src/zvec-grep-rust-rag-20261126/rust/crates/zg-cli/src/render/context.rs).
Source links are absolute because this document also lives in the external evidence
directory.

## Phase 1 runtime qualification recorded

The parent review verdict is **PASS** for the opt-in A1/C1 engine port. Numeric
qualification claims below are taken from
[`qualification/GATES.json`](/home/masis/.cache/zvec-grep/rag-engine-port-20261127/qualification/GATES.json)
and [`flagoff-parity/GATES.json`](/home/masis/.cache/zvec-grep/rag-engine-port-20261127/flagoff-parity/GATES.json).
Context is in
[`PHASE1-PARENT-REVIEW.md`](/home/masis/.cache/zvec-grep/rag-engine-port-20261127/PHASE1-PARENT-REVIEW.md)
and [`audit/RELEASE-RESULT.json`](/home/masis/.cache/zvec-grep/rag-engine-port-20261127/audit/RELEASE-RESULT.json).
At the hardened-source review, the three selector files match
[`audit/SOURCE-FILES-SELECTOR-HARDENED.sha256`](/home/masis/.cache/zvec-grep/rag-engine-port-20261127/audit/SOURCE-FILES-SELECTOR-HARDENED.sha256),
so these gates apply to the inspected source snapshot.

| Split / arm | Cases | All-gold C0 -> arm | Exact C0 -> arm | Precision C0 -> arm | Tokens C0 -> arm | Engine/offline |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Rust development A1 | 12 | 2 -> 2 | 7 -> 7 | 0.035355815 -> 0.035358273 | 7873.167 -> 7853.417 | 12/12 |
| Rust held-out A1 | 8 | 7 -> 8 | 9 -> 10 | 0.088457747 -> 0.091497125 | 7872.125 -> 7872.875 | 8/8 |
| C# development C1 | 12 | 2 -> 2 | 5 -> 5 | 0.015822751 -> 0.023989147 | 6609.333 -> 6563.417 | 12/12 |
| C# held-out C1 | 8 | 5 -> 7 | 5 -> 7 | 0.030493812 -> 0.044101960 | 6555.250 -> 6521.125 | 8/8 |

- **Engine/offline parity:** 40/40 preserved packs are identical across the four
  splits. The initial pre-hardening run hit a scorer-only `KeyError` after
  producing all packs and was finalized without requery. After selector
  hardening, the corrected runner executed all 40 queries and passed the same
  gates.
- **Held-out recovery:** Rust A1 recovers HR04, reaching 8/8 all-gold and 10/10
  exact. C# C1 recovers HC03 and HC06, reaching 7/8 all-gold and 7/8 exact. HC04
  remains the sole C# held-out all-gold miss.
- **Guardrails:** precision is non-regressing in every split (and rises in all
  four); arm/baseline token ratios are 0.997491x, 1.000095x, 0.993053x, and
  0.994794x, all within the <=1.10x gate. The receipt also records no C0
  all-gold loss, R10 3/3, R09 preserved, D09/D11 preserved, zero integrity
  errors, and zero source/model payload mutations.
- **Default behavior:** with both new flags off, 24/24 legacy packs are
  byte-identical (12 Rust and 12 C#) with zero validation errors. The qualified
  bundle binary is SHA-256
  `c2c904747e2527f9520d966ac25d7e3335153e66bc8079a446ea4ddbf4a37ea2`, as
  recorded by the hardened bundle and flag-off receipts.
- **Model metadata caveat:** the initial pre-hardening C# development run changed
  only the known `.zvec-grep-artifacts-7db565dd4d3a5969b4c61568.complete`
  metadata marker. It was not a model-payload mutation: model weights and all
  source/index payloads were unchanged. The subsequent hardened run recorded no
  payload or marker changes.
- **Focused checks:** the parent reran formatting, 23 fragment-recovery tests,
  16 indexed-context tests, release build, and bundle loader smoke after selector
  hardening. These are not a full-suite result.
- **Not yet established:** no push or deployment exists yet. Enabling all three
  new flags together has synthetic coverage but no runtime qualification. Phase
  2 is qualified separately with C1 on Rust/C#-appropriate lanes.

## Phase 2 HC04 runtime qualification recorded

The parent-reviewed opt-in `ZVEC_RAG_FACET_SOURCE_COMPLETION=1` policy passes the
frozen preregistration. It performs SQL-only vector lookup for each parsed
facet, requires at least two facet routes to agree on one source, and reserves
the accepted source fragments before C1/C0. It does not reindex or hard-code
HC04/table/function names.

- 39 non-HC04 engine packs match A1/C1 byte-for-byte; HC04 is the only changed
  pack.
- HC04 becomes all-gold and exact, covering `[0,4181)` with union `[0,4182)`.
- C# held-out reaches **8/8 all-gold and 8/8 exact**; precision rises from
  C1 `0.044101960` to `0.065373685`. Mean tokens are `6555.250` for C0,
  `6521.125` for C1 and `6548.625` for Phase 2: Phase 2 is slightly above C1 but
  below C0 and within the frozen <=1.10x guardrail.
- Rust remains 8/8 all-gold and 10/10 exact; all 20 Rust packs match A1.
- Default-off parity remains 24/24 byte-identical.
- One bounded HC04 latency campaign (1 warm-up + 20 measured samples per arm)
  reports p95 `3.01s` for C1 and `3.01s` for C1+facet, ratio `1.0`; all 42
  invocations returned rc 0. This is single-host evidence, not production p95.
- Parent tests: facet recovery 6/6, fragment recovery 27/27, indexed context
  16/16. The full `zg-engine` suite passes **889/0/28 ignored**. The parent also
  added the missing selection-order, C1/A1-exclusion, main-only-fragment and
  dual-cap regressions.
- Source diff SHA-256:
  `d5e8bfb0a96726a002e057d50aa16f2e4af454386503b4b97189a4ddad044f9c`.
  Bundle `zg` SHA-256:
  `ba82399af2002af30273a9e59ab1601da4c3f7441d714d3089dc8568015087e6`.

Receipts: `phase2-qualification/GATES.json`, `phase2-latency/RESULT.json`,
`flagoff-parity/GATES.json`, and `PHASE2-PARENT-REVIEW.md` under
`/home/masis/.cache/zvec-grep/rag-engine-port-20261127/`.

## Held-out v2 result

The frozen 32-case set (16 Rust, 16 C#/SQL) was validated before execution and
reused existing indexes without reindex. Exact-tuple and semantic-target overlap
with development/v1.3 is zero; nested SQL spans reuse five existing SQL paths and
this reduced independence is explicitly recorded.

- No arm gains or loses an all-gold case or exact span.
- Rust A1: 4/16 -> 4/16 all-gold, precision `.0795174250 -> .0795210079`.
- C# C1F: 10/16 -> 10/16, precision `.0178139921 -> .0178226233`.
- C# ALL3: 10/16 -> 10/16, precision `.0178139921 -> .0179751327`.
- C# A1 fails the frozen macro-precision gate by `5.367989e-6` because delivered
  union rises by 57 bytes while intersected gold bytes stay fixed.
- CLI/pack surface: 832/832 runs have exactly one `#N` header per selected item.
- Exploratory latency receipts: Rust A1/C0 p95 1.0696x; C# C1F/C0 1.0172x. These
  are not an official qualification pass because the quality prerequisite failed
  and the workflow latency lane order was deviated.

Parent verdict: valid evidence, overall **FAIL**, no merge/promotion. Full review:
`/home/masis/.cache/zvec-grep/rag-engine-port-20261127/HELDOUT-V2-PARENT-REVIEW.md`.

## Findings, ordered by decision impact

### 1. HC04 needed query decomposition/source completion; Phase 2 fixes it

- **Location/root cause:** `normalize_context_request()` creates FTS and vector
  routes for each supplied query (`context.rs:52-135`); it does not derive
  subqueries or map domain facets to SQL identifiers. `context_from_index()`
  executes the supplied groups (`context.rs:138-182`). The retrieval policy is
  therefore bounded by the query text and the existing indexed entities.
- **Reproduction/evidence:** the v1.3 bottleneck trace records HC04 as
  `loaded=full`, `ranked=partial`, `pool=partial`, `selected=absent`. The source
  contains three overlapping entities for the gold function; C0 recalls the
  first and third, but not the middle interval `[1575,3455)`. Exact FTS searches
  for `ContractLabors`, `CbLeaveRequests`, `CbTimekeepingSummaryDistincts`, and
  `Holidays` retrieve the middle entity. See
  `/home/masis/.cache/zvec-grep/rag-csharp-followup-20261127/REPORT.md` and
  `PREREGISTRATION-ARM-C1.md`.
- **Impact:** before Phase 2, one of eight held-out C# cases remained unsolved
  after C1. It was a recall/query-understanding failure, not missing indexed
  source. Phase 2 now recovers the middle entity through generic facet-route
  source agreement, without hard-coded table names or reindexing.
- **Classification/confidence:** algorithmic query-planning limitation;
  **Direct** from trace, exact-query probes, and the Phase 2 runtime receipt.
- **Direction / priority:** P1, now implemented and qualified. The opt-in
  `ZVEC_RAG_FACET_SOURCE_COMPLETION=1` route performs SQL-only vector lookup
  for 3–6 enumerated facets, requires two-route source agreement, and reserves
  the accepted <=8 item / <=8 KiB source union before C1/C0. See
  `phase2-qualification/GATES.json` and `PHASE2-PARENT-REVIEW.md`.

### 2. Selection loses evidence already in the pool; A1/C1 are offline- and engine-qualified

- **Location/root cause:** `build_context_result()` performs selection only
  after converting ranked hits into `ContextItem`s (`context.rs:202-260`). The
  byte budget can therefore discard good fragments even when retrieval is
  complete.
- **Reproduction/evidence:** on held-out v1.3, HR04 has full evidence in the
  pool but only partial selection; HC03 has a full rank-29 candidate costing
  1,034 bytes with 459 bytes left; HC06 has full rank-124/147 candidates with
  32 bytes left. The byte-cap receipts show these are selection failures.
  Gold-blind offline Rust A1 changed held-out Rust from 7/8 to 8/8 all-gold and
  9/10 to 10/10 exact, while development stayed 2/12 all-gold and 7/30 exact.
  Offline C# C1 changed held-out from 5/8 to 7/8 all-gold and exact, while
  development stayed 2/12 and 5/25. There were no held-out all-gold losses.
  Raw offline gates:
  `/home/masis/.cache/zvec-grep/rag-bottleneck-rust-20261127/GATES.json` and
  `/home/masis/.cache/zvec-grep/rag-csharp-followup-20261127/GATES.json`.
  Phase 1 now supplies the runtime receipt for the audited source snapshot:
  40/40 engine packs match frozen offline packs, Rust held-out is 8/8 all-gold
  and 10/10 exact, C# held-out is 7/8 on both metrics, and both flags off are
  24/24 byte-identical. Precision is non-regressing, tokens are <=1.10x in every
  split, and integrity/mutation gates pass. See the Phase 1 table and receipts
  above.
- **Impact:** selection is a real bottleneck for those cases, but unchanged
  development all-gold counts mean the policies do not establish a general
  improvement. Phase 1 establishes source-matched engine/offline behavior, not
  A1/C1 latency or production readiness; the revised post-hardening selector
  still requires requalification.
- **Classification/confidence:** algorithm limitation with direct offline and
  runtime receipt evidence; **Direct** for those cases, not a universal fix.
- **Direction / priority:** P1. Keep A1/C1 opt-in. After the parallel selector
  fixes, repeat source integrity, focused tests, 40-case engine/offline parity,
  held-out scoring, and 24-case flag-off parity before relying on the revised
  flags or considering a default change.

### 3. RAG grouped output differed from the selected pack; indexed CLI/MCP already shared a renderer

- **Location/root cause:** `build_context_result()` selects `items`, then stores
  pre-selection `group_items` in `group_results`. Indexed MCP
  `zvec_grep_search` calls `search_format::format_search_result()`, which in
  turn calls the CLI `write_context_with_options()` renderer. The separate
  `rg_format::format()` path belongs only to `zvec_grep_rg`. The real drift was
  therefore not CLI versus MCP: both indexed transports rendered raw groups,
  while the benchmark scorer consumed the selected evidence pack.
- **Reproduction condition:** any grouped RAG request whose selector changes
  membership, ordering, or content ranges. A single `--fuse` query still has
  one pre-selection `group_result`.
- **Impact:** CLI and MCP callers could see raw top-k candidates rather than the
  budgeted selected evidence, so stdout was not the same surface as the scored
  pack. This did not mean MCP ignored selection; it used the same CLI renderer.
- **Classification/confidence:** cross-layer contract drift; **Direct** from
  renderer and caller source.
- **Direction / priority:** P1 implementation complete. The CLI renderer now
  uses selected `ContextResult.items` for indexed fragment/direct recovery and
  keeps legacy grouped output for ordinary indexed/rg searches. Because MCP
  indexed search shares that renderer, both transports now expose the same RAG
  selected surface. CLI 6/6 and MCP 8/8 focused tests pass, including a grouped
  fragment-flow fixture where an unselected supplemental item must not render.
  Held-out v2 subsequently passed 832/832 real CLI stdout/pack surface checks.

### 4. Legacy RAG budget selection uses entity ranges as snippet overlap

- **Location/root cause:** `rag_budget_select()` computes overlap from
  `item.range` (`context.rs:688-721`), which is the entity range. The API says
  `content_range` is the exact source range of `content`
  (`api/context.rs:491-500`). The corrected fragment selector uses
  `source_overlap_ratio()` and `content_range` (`context.rs:439-447`).
- **Reproduction condition:** `ZVEC_RAG_BUDGET_SELECT` without the higher
  precedence fragment-relevance selector, with same-entity fragments or
  different files whose entity line ranges overlap. It compares only line spans,
  without checking path or file hash.
- **Impact:** disjoint snippets can be dropped as redundant, including snippets
  from different source files. This directly reduces coverage in that opt-in
  arm. It does not affect the default selector or the corrected selector path.
- **Classification/confidence:** engine implementation defect in the legacy
  opt-in selector; **Direct** from range contracts and comparison code.
- **Direction / priority:** P1 for any continued use of this arm; use the same
  `(relative_path, file_sha256, content_range)` identity as clipping and the
  corrected selector.

### 5. Older trace scorer can count an entity as delivered fragment evidence

- **Location/root cause:** `context_selected` traces emit both `range` and
  `content_range`; `range` is the entity range and `content_range` is the exact
  bytes returned (`context.rs:296-315`, `api/context.rs:491-500`). The in-tree
  `analyze_rag_arms.py` and sibling analyzers read `row["range"]` in the
  `context_selected` fallback (`analyze_rag_arms.py:35-56`) and in the pool
  “oracle” (`:104-132`). The fallback is selected whenever the pack file does
  not exist (`analyze_correct_arms.py:199-204`). The optional pack writer
  swallows assembly/write errors (`context.rs:745-818`), so absence is not a
  proof of successful pack delivery.
- **Reproduction condition:** fragment/entity ranges differ and a pack file is
  missing or unreadable. The scorer then treats the larger entity range as
  delivered content, and the pool oracle can treat it as a full candidate.
- **Impact:** false evidence recall/precision and an overstated selection
  ceiling. Separate legacy logic also defines exact coverage as one delivered
  item covering a span (`analyze_rag_arms.py:71-101`); adjacent delivered items
  can cover the union even though no individual item does. The coordinate-repair
  audit observed this exact discrepancy: Rust 5/30 single-item exact vs 7/30
  union-byte exact, with the same all-gold case count.
- **Classification/confidence:** benchmark implementation error; **Direct**.
  This does **not** invalidate the latest C1 gates: its external
  `scripts/score.py` validates SHA-256 and scores per-path/hash unions of
  half-open byte ranges. C1's development and held-out integrity errors are
  empty.
- **Direction / priority:** P1 before relying on any old trace-fallback score.
  Fail the scorer closed when the pack is missing; score actual `items[].content`
  and `content_range` bytes with hashes, and report union and single-item exact
  as distinct metrics.

### 6. Gold revisions materially change baseline results; versions cannot be mixed

- **Location/root cause:** held-out source review corrected HC02 semantics in
  v1.1, then corrected whitespace/boundary and doc-comment evidence in v1.2/v1.3.
  The frozen v1.3 hashes are recorded in
  `/home/masis/.cache/zvec-grep/rag-bottleneck-investigation-20261127/INVESTIGATION-REPORT.md`
  and the ARM-C1 preregistration.
- **Evidence:** without changing the C0 packs, all-gold changed from 4/8 to 5/8
  for C# and from 2/8 to 7/8 for Rust between v1.1 and v1.3. These are benchmark
  validity corrections, not engine gains.
- **Impact:** v1.1 and v1.3 scores are not comparable as if they measured the
  same gold. The newer C1 comparison is internally coherent because v1.3 was
  hashed in its preregistration before the valid replay; historical v1.1 results
  should remain labeled by version.
- **Classification/confidence:** benchmark data correction; **Direct** from
  frozen hashes and unchanged-C0 re-score.
- **Direction / priority:** P1. Use v1.3 for the next held-out comparisons and
  keep earlier receipts immutable.

### 7. Four selector edge cases were found and fixed; revised source passed requalification

The pre-hardening Phase 1 snapshot had four direct implementation risks. A
bounded child fixed them without changing legacy flag-off behavior; the parent
reviewed the diff, reran focused tests, built a new bundle, and requalified all
40 engine packs plus 24 flag-off packs. All gates passed.

- `candidates()` now preserves the first fragment content but merges later
  `query_groups`, `matched_by`, minimum rank, and maximum score
  (`fragment_recovery.rs:192-288`). A regression test verifies multi-group
  provenance survives deduplication.
- Opt-in `baseline_select()` now applies item capacity to every overlap-clipped
  piece (`fragment_recovery.rs:301-363`, `482-506`). Legacy flag-off retains its
  documented whole-candidate capacity behavior. A split-piece regression test
  verifies the cap.
- Opt-in utility ties now prefer lower rank and then original input order
  (`fragment_recovery.rs:325-341`, `402-414`). Legacy tie behavior is unchanged.
  A regression test covers exact ties.
- `choose_reserve()` now applies all eligibility checks before choosing the best
  tier (`fragment_recovery.rs:545-610`). A regression test proves a valid
  lower-tier reserve is not starved by an ineligible higher-tier candidate.
- **Impact/classification:** implementation defects, now corrected. The hardened
  source hash is sealed in `SOURCE-FILES-SELECTOR-HARDENED.sha256`; bundle SHA-256
  is `c2c904747e2527f9520d966ac25d7e3335153e66bc8079a446ea4ddbf4a37ea2`.
- **Verification:** formatting, 23/23 fragment-recovery tests, 16/16 context
  tests, 40/40 engine/offline pack parity, all held-out/guardrail/integrity
  gates, zero payload mutations, and 24/24 flag-off parity all pass on the
  hardened source.

### 8. Latency evidence is useful for comparison, not stage attribution or production claims

- The latest held-out phase 5 receipt has 80 wall samples per arm/split. The
  flag-on direct-file route is p95-neutral: C# `2.68s` vs `2.68s`; Rust `1.42s`
  vs `1.42s`. The report explicitly limits this to a single development-host
  campaign; it is not a production p95 claim and is not A1/C1 latency evidence.
  No Phase 1 A1/C1 p95 exists yet.
- The prior fragment-ranking corrected-flow report measured C# K4 at `7.77s`
  p95 vs K1 `3.01s`, with no quality gain over baseline. That arm is a rejected
  historical candidate, not current runtime behavior.
- Runtime timings cover planning, filter, embedding, recall, fusion, load, rank,
  and `search_total` (`pipeline.rs:388-402`). Context selection, direct-file
  transform, verified-pack assembly, and CLI/MCP serialization are not separately
  timed (`context.rs:261-321`). Thus the current receipts support end-to-end
  comparisons but cannot attribute a time delta to selector or delivery work.
- **Classification/confidence:** measurement limitation; **Direct**.
- **Direction / priority:** P2 if latency becomes a decision gate. Add timing
  boundaries to the same runtime path and retain repeated case-level samples;
  measure A1/C1 before stating an A1/C1 runtime p95. The older direct-file
  campaign cannot supply that claim.

## Previously suspected issues rechecked

- **Fragment fusion lineage:** current `fuse_fragment_candidates()` uses each
  `InternalEvidence` fragment's own route rank and score (`pipeline.rs:661-715`);
  ranking signals are carried on `SearchHit` and `rank_fragments()` reads those
  signals rather than optional trace (`pipeline.rs:54-61`,
  `ranking/mod.rs:77-133`). Historical reports also record matching
  fragment-lineage audits. These are not the present bottleneck based on
  inspected evidence.
- **Evidence coordinates:** pack assembly correctly requests bytes from
  `ContextItem.content_range` and validates source hash and coordinates
  (`context.rs:745-818`, `api/evidence.rs:133-260`). The coordinate-repair
  receipts report 0 verifier gaps on the repaired C0 packs. This supports the
  pack path; it does not fix the separate trace-scorer fallback.
- **Reindexing:** not supported. HC04's missing entity is query-retrievable from
  the current index via identifier FTS.

## Recommended implementation order

1. **P1 — evidence-surface normalization: IMPLEMENTED.** Indexed CLI and MCP
   share the CLI renderer; RAG fragment/direct recovery now renders selected
   `items`, while ordinary searches retain grouped output. Focused parity tests
   pass. Held-out v2 CLI stdout/pack revalidation remains open.
2. **P1 — scorer integrity:** disable legacy trace fallback for fragment runs;
   require pack/hash validation and union-byte coverage.
3. **P1 — query planning for HC04: COMPLETE.** Gold-blind multi-facet SQL
   source completion is implemented and qualified. Only HC04 changes; C#
   held-out reaches 8/8 all-gold and 8/8 exact. No reindex or hard-coded schema
   name is used.
4. **P1 — selector hardening and requalification: COMPLETE.** The four edge
   cases were fixed and the revised source passed focused tests, source/hash
   sealing, 40/40 engine/offline, held-out, precision/token, integrity, payload
   mutation, and 24/24 flag-off gates. Keep the flags opt-in; qualify combined
   enablement separately.
5. **P2 — latency attribution:** time context selection and verified delivery
   separately and measure A1/C1 if runtime latency becomes a decision gate.

## Decision-ready unknowns

- **A1/C1 runtime parity:** established for the hardened Phase 1 source snapshot
  (40/40 engine/offline and 24/24 flag-off), with source and bundle hashes sealed.
- **CLI selection behavior:** indexed CLI and MCP share the same renderer. RAG
  fragment/direct recovery uses selected `items`; ordinary searches retain the
  legacy grouped surface. The `rg` tool intentionally keeps rg-style output.
  Held-out v2 verified 832/832 real CLI stdout/pack item-count boundaries.
- **Exact-utility tie behavior:** the hardened opt-in selector prefers lower rank
  and then input order; legacy flag-off behavior remains unchanged. Focused and
  full 40/24 requalification pass.
- **Combined flags:** synthetic coverage exists, but all three flags enabled
  together has no runtime qualification.
- **Phase 2:** complete for the frozen single-flag interaction. HC04 is the only
  changed pack, C# held-out is 8/8 all-gold and 8/8 exact, and the 20-sample
  HC04 p95 is 3.01s for both C1 and C1+facet (ratio 1.0). All-three-flags runtime
  behavior remains unqualified.
- **Performance and release state:** the full engine suite passes 889 tests with
  0 failures and 28 ignored. Held-out v2 overall qualification fails; no merge,
  push or deployment is supported. Exploratory p95 data is single-host evidence,
  not a production guarantee.
