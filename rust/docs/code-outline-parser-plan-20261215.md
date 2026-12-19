# `code-outline` parser plan

**Status:** Phase 0-5 complete at the outline/indexing-v1 milestone; Phase 6 decision and local packaging/consumer checks complete, with no public release, upload, or public repository created. This plan records the implemented switch and receipts; it is not a publication authorization.
**Worktree:** `/home/masis/src/zvec-grep-code-parser-20261215`
**Branch/base:** `experiment/code-parser-20261215` at `4502132f86beec720e1acf5f0476b0ac9d8be84b` (changes uncommitted)
**Current slice:** `code-outline` is the production code-parsing path in `zg-engine` through a thin adapter; normal dependencies have no Tree-sitter, and the old tree/Arena adapter code is removed. Full lossless CST mode and public crates.io publication were deferred.
**Progress:** Phase 0-3 are complete (Phase 3 follow-up 4 below; report at `~/.cache/zvec-grep/code-parser-20261215/verification/golden-diff-v1/REPORT.md`). Phase 4 integrated `code-outline` into `zg-engine`, reviewed the 13-corpus integrated golden parity (`verification/phase4-golden-integrated-v1/REPORT.md`), passed serial engine tests and indexing E2E (`verification/phase4-e2e-v1/REPORT.md`), and removed Tree-sitter from normal dependencies (see the test-only dev-dependency residual in Phase 4 below). Phase 5 measurements and verdict are in `measurements/phase5-20261216/REPORT.md`. Phase 6 chose not to add a lossless CST now, stabilized crate metadata/docs/license, passed a standalone consumer and `cargo publish --dry-run`; no publish/upload or public repo was created.

## 1. Outcome

Replace Tree-sitter in zg's code-indexing path with an internally owned parser, initially optimized for declarations, scopes, signatures, documentation, and source ranges. The parser must cover every code format currently handled by the indexing path before it becomes the production route. Production must not fall back to Tree-sitter or another parser for code.

Keep the parser crate independent of `zg-engine` so it can later be extracted and published if API, coverage, maintainability, and performance justify that. A near-lossless syntax representation is a later capability, not a v1 indexing requirement.

## 2. Scope and explicit non-goals

### Indexing v1 must cover

- C, C++, C#, Go, Java, JavaScript, TypeScript/TSX, Python, and Rust.
- Vue/Svelte script blocks, preserving their offsets in the original component file.
- Existing indexable symbol/member forms, scopes, signatures, documentation, and source ranges.
- Malformed and unfamiliar syntax through diagnostics and opaque source spans. No source may disappear silently.

### Not required for indexing v1

- Compiler-equivalent type checking, name resolution, macro expansion, or C/C++ preprocessing with a real build configuration.
- A complete AST or full-fidelity CST in the indexing hot path.
- Incremental parsing. Revisit only after full-file parsing is measured and an incremental consumer exists.

## 3. Architecture

1. **Standalone crate:** `rust/crates/code-outline`, with no dependency on `zg-engine`, zvec/native SDK, Tree-sitter, or other language parsers.
2. **Shared runtime:** source byte ranges, compact token kinds, bounded-lookahead cursor, delimiter/scope stacks, diagnostics, and reusable per-worker scratch with a cap on retained capacity.
3. **Language frontends:** separate lexer and declaration grammar per language. Share mechanisms and result types, not a fictional universal grammar.
4. **Outline mode:** stream tokens and emit flat declaration records with source spans and parent-scope IDs. Skip expression grammar and avoid building a full token vector, CST, AST, or second Arena representation.
5. **Source preservation:** do not store a parallel opaque-range list when the adapter can derive unparsed gaps from declaration ranges. The indexing adapter must retain those gaps as raw code fragments rather than drop them. Add a minimal opaque-range representation only if correctness tests prove the gaps cannot be derived safely. Parser failure is not permission to call another parser.
6. **zg adapter:** `zg-engine` remains responsible for file-format detection, component-script extraction, index metadata mapping, and chunking. It consumes parser ranges directly; it should not reconstruct a syntax tree.
7. **Future `LosslessSyntax` mode:** only after indexing v1 is stable, add full statement/expression grammar and a compact lossless CST sink (tokens/trivia, typed syntax kinds, errors, source spans). Keep this mode opt-in and out of indexing's default path.

The fast-path hypothesis is work elimination, not merely a faster allocator: scan source once, parse declaration structure, and avoid creating/traversing nodes that indexing never consumes. Use `memchr`/Unicode identifier tables where profiling supports them; avoid hand-written SIMD, global interning locks, generalized GLR, and huge pre-reserved arenas without evidence.

## 4. Phased execution

### Phase 0 — Freeze contracts and corpora

- Inventory the current `FileFormat` dispatch, entity kinds, scope/signature/docs behavior, component script handling, malformed-source fallback, and raw-text fallback.
- Freeze corpus identities, include/exclude rules, file counts, and per-file blob-list hashes. Verified manifest: `/home/masis/.cache/zvec-grep/code-parser-20261215/corpora/manifest.json` (SHA-256 `ef03b5415ab8dfafedef6d16b8370e06305ddf7eb765ddf7568aef70e30725d1`). Zed Rust: commit `635c316ad0416d98d06e4d6f2262bb8b85fc6e43`, 1,771 files; Ricons C#: HEAD `b5bb90f9c1aba4d8410c6a8dcfff14221a93c9aa`, 10,047 selected files from the commit tree, excluding its dirty worktree changes; `fmtlib/fmt` C++: commit `3e13da762f75269320e5b424c75d1e4744d2ea9f`, 70 files; open-design TS/Python: commit `e03d5c23f308c39f4de7c057568df66c29a84385`, 5,237 files. The Ricons selection may retain generated files with nonstandard names.
- Keep corpus metadata/manifests and any later raw receipts under task-specific `~/.cache/zvec-grep/...`, not in the source tree. Do not copy source text into parser representations.

**Exit:** extraction contract and corpus identities are reviewed and reproducible. Golden outputs and performance baselines are captured before the old Tree-sitter path is removed, not as a prerequisite to isolated lexer/parser work.

### Phase 1 — Make the Rust vertical slice trustworthy

- Review and harden the current Rust lexer/parser before adding languages: raw/byte/C strings, escaped characters and lifetimes, nested comments, attributes, macro token groups, generic/where clauses, extern blocks, local items, malformed delimiters, and Unicode identifiers.
- Preserve unparsed source needed by indexing, but do not add a stored opaque-range list if it is derivable from declaration ranges at the adapter. Keep source as spans; do not copy text. Define whether item signatures include attributes/modifiers and lock that behavior in fixtures.
- The outline's single documentation span covers preceding source comments only. Decoding `#[doc = ...]` and attaching inner docs to their owning item remain Phase 4 adapter/parity gaps; do not claim full Rust parity or production readiness before resolving them.
- Add adversarial and malformed fixtures; assert all ranges are valid UTF-8 byte boundaries and in bounds. Use existing extraction tests as the initial behavior oracle; record direct Tree-sitter golden outputs before the eventual switch.
- Keep `parse_outline` explicitly unsupported for unfinished languages; never silently return an empty parse as success.

**Exit:** Rust outline semantics and source coverage are reviewed; tests pass; still no production switch.

### Phase 2 — Early C++ risk spike and C# vertical slice

Run the C++ spike before expanding to the easier remaining frontends; do not leave C++ as the final surprise.

- First, build a bounded C++ outline slice against the pinned `fmtlib/fmt` corpus: namespaces, classes/members, templates, common declarators, and conditional-preprocessor regions. Keep macro expansion and build-configuration evaluation out of scope; leave directive text in source spans and derive any raw gaps in the adapter rather than storing a parallel region table.
- Use the spike to test whether the shared cursor/result model can support C++ without turning into a universal grammar or forcing full-tree construction. On the pinned 70-file `fmt` corpus, capture one bounded diagnostic measurement of parse throughput and temporary memory after resource preflight; it is an architecture probe, not representative performance qualification. Record grammar gaps and complexity before deciding the full C/C++ implementation boundary.
- Then add a C# lexer with tested normal, verbatim, interpolated, raw, and interpolated-raw strings; comments, XML docs, escaped identifiers, attributes, and preprocessor lines.
- Parse namespaces, types/records/interfaces/enums/delegates, constructors, methods/operators, properties, fields/events, and indexers. Keep method bodies opaque in the pilot; explicitly measure/report local-function coverage rather than claiming it is supported.
- Validate C# against the pinned Ricons HEAD-only snapshot at `/home/masis/.cache/zvec-grep/code-parser-20261215/corpora/ricons-csharp` and C++ against the frozen C++ corpus, plus compact hand-reviewed fixtures. The Ricons materialization has 10,047 files / 53,236,101 bytes; 8,319 UTF-8 files have a BOM, so BOM handling must preserve original byte offsets. Component/embedded syntax remains a later wrapper concern.

**Checkpoint result (2026-12-15):** the pinned C++ `fmt` risk spike was parent-reviewed as an architecture probe only (70 files / 1,184,424 bytes; initially 3,019 declarations; zero structural diagnostics; one pre-follow-up diagnostic throughput result of 228.4 MB/s, with child max RSS 12,948 KiB and max sampled PSS 1,813 KiB; parser-temporary memory was not isolated). Follow-up differential review added regressions/fixes for `static_assert`, destructor names, and `int (fileno)(...)`; a follow-up macro-boundary pass produced 3,054 declarations. A source-backed fix then stopped parenthesized relational operators in non-type template parameters from swallowing later declarations; current smoke is 3,189 declarations after adding exact C++ operator declarator names, with no post-fix timing. The C# Ricons smoke parsed 10,047 files / 53,236,101 bytes into 160,290 declarations with zero parser diagnostics and valid span/scope invariants. A Tree-sitter entity-name/kind multiset probe found 160,268 exact matches of 160,312 mapped entities, with zero new-only entries. The 22 old-only entries are 16 genuine local functions (the outline skips method bodies) and six `catch`-named recovery constructors from Tree-sitter error recovery in six malformed files. The 42 Tree-sitter error files are recorded in the receipt; zero outline diagnostics is not syntax validation. This probe does not compare ranges, signatures, docs, parent scopes, or full extraction output; local functions remain an explicit C# coverage gap and must be resolved or accepted before Phase 4 integration. See the external receipts under `~/.cache/zvec-grep/code-parser-20261215/verification/`.

**Exit:** C++ complexity is characterized early and C# source coverage is reviewed for this pilot only. Do not infer full C++ support, C# parity, production readiness, or a performance win from these probes.

**Phase 3 C++ differential checkpoint (2026-12-15):** The pinned-`fmt` name/kind comparison reports Tree-sitter errors in 35/70 files (its adapter-mapped output is 3,836 entities), so aggregate differences are not a parity score. The current outline emits 3,189 declarations, including 80 namespace scope records (earlier passes emitted 3,019, 3,009, 3,054, and 3,069). Source-backed fixes cover parenthesized comparisons in non-type template defaults (the `chrono.h` specializations are now represented) and common operator declarators; assignment/member-call expressions are guarded against becoming operator declarations. Namespace-boundary macros are skipped, not expanded, so parent-scope attribution inside those wrappers remains incomplete. For the outline-level comparison (exclude legacy function-body descendants and uppercase macro-like functions, normalize template/namespace spelling, and omit namespace scope-only records), the 35 clean files had 134 exact matches from 136 legacy entities: two old-only `Class:stat` type references and three new-only entries (`fileno`, `operator=`, `operator<<`); both operator declarations are source-verified as valid. Across all files, the comparator reports 2,308 exact matches from 2,443 legacy entities versus 3,109 outline entities: 135 old-only and 801 new-only. The 35 Tree-sitter-error files account for 133 old-only and 798 new-only. The parser preserves full operator names, while the legacy name mapper does not represent them consistently; 11 `format-test.cc` operator spans were checked, not every new operator. Remaining counts need file-level review. Raw counts and harness are preserved under `~/.cache/zvec-grep/code-parser-20261215/verification/fmt-cpp-differential-20261215/`. Do not treat this as semantic parity or advance to performance qualification. Exact-source follow-up classified two residual groups: in `test/enum-test.cc`, legacy `Enum:as_identifiers` (18) / `Enum:as_underlying` (3) labels are the `[[=fmt::...]]` attribute identifiers, while the source declarations name actual enums such as `color` and `flags`; a focused regression confirms the new parser returns those enum names. In `include/fmt/os.h`, old `Class:FMT_API` entries correspond to `class FMT_API file` and `struct FMT_API pipe`; the current parser emits `file`/`pipe`. These are legacy error-recovery/mapping artifacts, not current-parser omissions. A broader representative source review also traced `_cf`/`_a` residuals to full `operator""_cf` / `operator""_a` names, `str_` to fields/member initializers, `get_bigit` and `basic_memory_buffer` to emitted method/class records, `memcpy` to calls in function bodies, and conversion-operator differences to `operator bool`/`operator double`/`operator float`; the nine `ranges.h` `check` declarations are all present in direct parser output. Focused regressions cover literal-operator suffixes and template-dependent helper methods. Review notes: `~/.cache/zvec-grep/code-parser-20261215/verification/fmt-cpp-differential-20261215/source-review.md`. This was an interim review, not closure of the residual set. The source-backed follow-up below subsequently found and fixed additional C++ parser defects; the latest residual set remains under review.

### Phase 3 — Complete the remaining frontends

Implement and qualify grammar modules in small groups, with language-specific fixtures and corpus manifests:

1. Complete C and C++ declaration coverage, using the Phase 2 spike as evidence. Share scanner primitives where valid, but keep C and C++ grammar decisions distinct. Preserve preprocessor branches/regions without adding a stored opaque-range table when the adapter can derive source gaps; do not expand macros. The 70-file `fmt` spike is too small for the final C/C++ performance gate, so pin a larger C/C++ corpus before Phase 5.
2. JavaScript/TypeScript/TSX, including exports, class members, arrow-function values, templates, regex literals, and JSX boundaries.
3. Go and Java declarations, scopes, receivers/methods, fields, and documentation.
4. Python indentation, decorators, nested definitions, annotations, and docstrings.
5. Vue/Svelte wrappers that identify script regions, call the matching internal frontend, and translate ranges back to the original file.

Prioritize by corpus frequency and measured extraction cost, but pull high-risk grammars (especially C++) forward as early risk spikes. Do not mark the parser production-ready until every current format has an implemented, tested frontend.

### Phase 4 — Integrate and switch zg

- Before changing the production route or deleting Tree-sitter, capture deterministic current-extractor golden outputs and a controlled baseline receipt on the frozen corpora. Compare kinds, names, signatures, docs, parent scope, byte ranges, and indexed source coverage; review every intentional difference. Existing parser counters are accumulated across workers and are not wall time.
- Add a thin `zg-engine` adapter from `code-outline` records to current index metadata/chunking; remove the tree-to-Arena copy/walk path for code. The adapter/parity work must decode Rust `#[doc = ...]` attributes and attach inner docs to their owner without requiring the outline's single comment span to represent discontiguous source regions.
- Reconcile this branch with the latest extraction changes before integration. This branch starts from committed `4502132f`; `main` and `exp/parse-20261214` contain separate dirty work that must not be silently overwritten or blindly cherry-picked.
- Run focused adapter/extraction tests for every format, then serial engine tests and an indexing E2E using the already-built native SDK. Do not rebuild native as part of parser-only iterations.
- Remove Tree-sitter dependencies and old parser code only after all language gates pass. Production has one parser path; no runtime fallback.

**Exit:** all supported code formats use `code-outline`; golden differences are reviewed; no source coverage regression; serial tests and E2E pass.

### Phase 5 — Performance qualification

- Compare at equal concurrency and with the same frozen source files: parser-only bytes/s and CPU, full extraction CPU/wall, allocations/peak temporary memory, and end-to-end indexing wall/CPU.
- Capture host load, memory/swap, affinity, top processes, and per-process CPU/time/RSS/PSS/swap where available before and after measurements. Preserve raw receipts and hashes externally; use one run per necessary condition and repeat only to resolve noise.
- Provisional minimum go/no-go floor: about 1.8x extraction throughput on the representative C#, Rust, and C++ corpora; require lower measured temporary memory and an end-to-end improvement beyond measurement noise. Calibrate the exact floor against the Phase 4 baseline receipts.
- The 2x figure is a reference, **not a ceiling**. If the architecture has credible headroom toward 4–5x, keep optimizing and measuring; report the actual result rather than stopping at 2x. Stop when additional complexity no longer produces gains beyond measurement noise or worsens the speed/memory/maintainability trade-off. A parser-only win without an extraction/E2E win is insufficient.

**Exit:** the intended speed/lightness claim is supported by controlled, reproducible measurements; otherwise revise or stop before public release.

### Phase 6 — Optional full syntax and public extraction

- Only after indexing v1 succeeds, decide whether the demand for near-complete syntax justifies full parser grammar work. Add an opt-in lossless CST with compact per-file storage and diagnostics; do not force that cost into outline mode.
- Stabilize language/version behavior, API docs, licenses, fixtures, and benchmarks. Then test extraction from the zg workspace with a standalone consumer and `cargo publish --dry-run`; create a separate public repository only if the package has a clear independent use case and maintenance owner.

## 5. Acceptance gates before replacing Tree-sitter

- Every currently indexed code format has a real internal frontend; no parser fallback in production.
- Golden behavior is either preserved or each difference has a fixture and explicit review.
- Every non-trivia code region is represented by a declaration or opaque/raw range; trivia follows the existing indexing contract. Malformed input yields diagnostics and bounded recovery.
- Ranges, nesting, docs, and signatures pass language-specific tests and frozen-corpus checks.
- Full extraction and end-to-end measurements demonstrate a material gain without memory regression; parser-only microbenchmarks do not suffice.
- The new crate remains buildable/testable without `zg-engine` or native SDK.

### Phase 3 follow-up — source-backed C++ defects fixed (2026-12-15)

Investigation of all 936 `fmt` multiset residual rows found concrete parser defects that were not visible from the aggregate count alone. The C++ frontend now:

- traverses `extern "C"` / `extern "C++"` braced linkage specifications without adding a synthetic scope;
- scans aggregate `typedef` declarations through member semicolons, stopping at the outer semicolon;
- skips `alignas(...)` specifiers before declarations and class names;
- only recognizes no-return-type class members as constructors/destructors when the name matches the containing class, while excluding builtin types and `decltype` from function-name candidates.

The changes were test-first: the three new C++ regressions failed before the fix and pass now. They cover linkage-block typedefs/functions, nested aggregate typedef bodies, `alignas` class names and fields, `decltype` fields/return types, and function-pointer fields.

**Post-fix verification:** `cargo test --locked -p code-outline` passes 41 tests; strict Clippy, crate formatting, and `deslop-please` pass. A non-timed structural check of the pinned 70-file `fmt` corpus (1,184,424 bytes) passes span/scope invariants, reports zero diagnostics, and verifies `fmt_type`, `fmt_arg`, `fmt_vformat`, `fmt_vprint`, and the corrected `entry` name. It emits 3,183 declarations. The normalized outline comparison now reports 2,310 exact matches from 2,443 legacy entities, with 133 old-only and 793 new-only records; Tree-sitter still reports errors in 35/70 files, so this is not parity evidence. No benchmark or `zg-engine` integration was run.

The versioned source differential and smoke receipts are under `/home/masis/.cache/zvec-grep/code-parser-20261215/verification/fmt-cpp-differential-postfix-20261215/` and `fmt-cpp-postfix-smoke-20261215/` respectively. The old pre-fix receipts remain unchanged.

### Phase 3 follow-up 2 — C++ declaration-macro defects fixed (2026-12-15)

A further source-oriented pass over parser-only records found three more concrete issues:

- `include/fmt/format-inl.h:1073-1074`: `FMT_ZMIJ_DEFAULT(0/false)` in `shortest_decimal` fields was emitted as two functions;
- `include/fmt/format.h:2456`: `class FMT_SO_VISIBILITY("default") format_error` was named after its visibility macro instead of `format_error`;
- `include/fmt/format-inl.h:2362`: `__declspec(dllimport)` in the Windows declaration was emitted as a function name, hiding `WriteConsoleW`.

Added a regression that failed with all three errors present. The fix skips macro invocations in class declaration prefixes and excludes uppercase macro/compiler-attribute calls from function-name candidates, while retaining uppercase constructors/destructors. The regression now passes.

**Post-fix verification:** all 42 `code-outline` tests pass; strict Clippy, crate formatting, and `deslop-please` (0 diagnostics) pass. The non-timed pinned-`fmt` smoke passes for 70 files / 1,184,424 bytes, with 3,181 declarations, zero structural diagnostics, and span/scope invariants; it verifies `shortest_decimal`, `format_error`, and `WriteConsoleW`, and rejects the macro/attribute false symbols. The normalized differential reports 2,310 matches from 2,443 legacy entities against 3,101 parser outline entities, leaving 133 old-only and 791 new-only records. Tree-sitter errors remain in 35/70 files, so these counts are not a parity score. A screen of all parser outputs found no remaining `FMT_*` or uppercase macro-like symbol names; the two `__tsan_*` outputs are actual declarations. The source-span pairing helper reports 103 same-kind overlapping-span/name-difference pairs and 10 namespace/module pairs; review of its 20 legacy leftovers found only broad/misnamed Tree-sitter artifacts or declarations already present in parser output. A token-level check confirmed every emitted symbol name matches its source span; class/enum/alias records have the corresponding declaration keyword, and all 2,167 function records are followed by a plausible declarator token. Three read-only source-review shards examined all 791 raw parser-only residual rows and reported no further concrete wrong symbol/name/kind/range or definite omission. This is a targeted review of emitted residuals, not an exhaustive declaration or parity proof; the 688 rows unmatched by the source-span heuristic remain diagnostic counts only. No benchmark or `zg-engine` integration was run.

Receipts (including the post-fix source-span pairing export) are under `/home/masis/.cache/zvec-grep/code-parser-20261215/verification/fmt-cpp-differential-postfix2-20261215/` and `/home/masis/.cache/zvec-grep/code-parser-20261215/verification/fmt-cpp-postfix2-smoke-20261215/`. Prior receipts remain unchanged.

### Phase 3 follow-up 3 — independent CLI11 audit and C++ declaration fixes (2026-12-15)

Added and froze an independent C++ corpus from `CLIUtils/CLI11` commit `e0081476ab5ce61a4efc2d8e7f3196a9cb3f137f` before running either parser: 107 files / 1,305,693 bytes. Source review of the differential found one real omission: the third `tuple_type_conversion` overload in `include/CLI/TypeTools.hpp` was skipped because `!=` in a template return type was mistaken for a standalone assignment. The lexer emits `!` as a compound token and `=` separately; the scanner now checks the preceding source byte before treating `=` as assignment. A subsequent shared-corpus recheck found another omission: a C++ function whose first parameter begins with `[[maybe_unused]]` was rejected as a direct initializer because `[[` was treated like a single `[`. The classifier now distinguishes the double-bracket attribute introducer. Regressions cover both exact source patterns and non-type parameters inherited into class members.

**Post-fix verification:** 48 crate tests pass; strict Clippy, formatting, whitespace checks, and `deslop-please` (0 diagnostics) pass. The CLI11 structural smoke finds 1,571 declarations across all 107 files, with zero parser diagnostics and valid spans/scopes. Tree-sitter errors occur in 55/107 files. The outline-level normalized comparison is 1,413 matches from 1,505 legacy entities against 1,507 parser records (92 old-only, 94 new-only); its 186 residual rows are identical to the reviewed checkpoint. Source review confirmed the three clean-file parser-only records are real operators and the sole clean-file legacy-only record is a direct-initialized variable misread as a function. The remaining 91-per-side residual rows are in Tree-sitter-error files; no further concrete parser bug was confirmed. These counts are not a parity score.

The shared C++ scanner was also rerun on `fmt`: structural smoke 70 files / 1,184,424 bytes / 3,181 declarations / zero diagnostics; differential 2,310 matches from 2,443 legacy outline entities against 3,101 parser records (133 old-only, 791 new-only), with Tree-sitter errors in 35/70 files. Its residual table is unchanged from the prior source-reviewed snapshot. An obsolete smoke harness asserted the first-prototype count of 3,019 and failed during an intermediate run; that failure is preserved. The final structural check uses a fresh non-timed harness without a declaration-count assertion.

Receipts: `/home/masis/.cache/zvec-grep/code-parser-20261215/verification/cli11-cpp-differential-final-v2/`, `cli11-cpp-smoke-final-v3/`, `fmt-cpp-structural-final-v2/`, and `fmt-cpp-differential-final-v2/`. No benchmark or `zg-engine` integration was run.

### Phase 3 completion checkpoint — remaining frontends and frozen-corpus audit (2026-12-16)

Implemented the remaining Phase 3 frontends in the independent crate:

- **C**: functions, aggregates/fields/enum members, typedefs/aliases,
  declarators and variables; comments preceding a declaration attach as its
  documentation span.
- **C++**: retained and extended the shared scanner/parser checkpoint with
  preceding-comment documentation spans; `fmt` and CLI11 remain the reviewed
  C++ differential corpora.
- **JavaScript/TypeScript/TSX**: exports, classes/members, functions,
  arrow-function values, interfaces/types/enums/namespaces/modules, templates,
  regex literals, and JSX boundaries. JSX elements (including nested elements
  and JSX expressions) are scanned as opaque literal spans so JSX text cannot
  corrupt delimiter or template parsing; declarations literally inside JSX
  expressions are not indexed.
- **Go and Java**: declarations/types/members/fields/receivers or methods and
  documentation spans.
- **Python**: indentation, decorators, nested classes/functions, annotations,
  and docstrings.
- **Vue/Svelte**: script-region extraction through the JS/TS frontend with
  source-offset mapping for declaration/diagnostic ranges and scope IDs;
  template markup is not indexed as declarations.

The Phase 3 frozen corpora (fetched and frozen before parser audits under
`~/.cache/zvec-grep/code-parser-20261215/corpora/phase3-v1/`) were audited with
the internal parser alone; all checks validate declaration ranges, names,
signatures, scope IDs, UTF-8 boundaries, and panic isolation:

| corpus | frontend | files | bytes | declarations | diagnostics | invariant violations |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| linux-c | C | 27,007 | 910,947,940 | 1,244,841 | 1 (expected fixture) | 0 |
| chromium-cpp | C++ | 7,890 | 64,243,597 | 130,967 | 0 | 0 |
| kibana-js-ts | JS/TS | 3,265 | 14,112,687 | 16,848 | 0 | 0 |
| vscode-js-ts | JS/TS/TSX | 15,326 | 248,694,661 | 372,272 | 0 | 0 |
| prometheus-go | Go | 719 | 13,537,104 | 20,717 | 0 | 0 |
| spring-java | Java | 3,512 | 18,834,383 | 36,002 | 0 | 0 |
| django-python | Python | 2,937 | 19,650,197 | 44,256 | 0 | 0 |
| element-plus-vue | Vue | 1,287 | 4,887,997 | 6,690 | 0 | 0 |
| svelte-svelte | Svelte | 9,364 | 5,964,975 | 13,766 | 0 | 0 |

The sole Linux-C diagnostic is the intentionally malformed patch-hunk fixture
`tools/perf/check-header_ignore_hunks/lib/list_sort.c`; it is not valid C
source. Raw summaries and TSV diagnostics/violations are under
`~/.cache/zvec-grep/code-parser-20261215/verification/phase3-corpus-audit-v1/results/`.
This is a structural audit, not semantic parity or performance qualification.
The crate has 69 passing tests; strict Clippy (`-D warnings`), formatting, and
`deslop-please code-outline` pass.

Known Phase 3 limitations to review before/within Phase 4: C/C++ macro
expansion and complete template/declarator grammar; Rust `#[doc = ...]`
decoding and inner docs; C# local functions inside method bodies and
preprocessor branch evaluation; C# ranges/signatures/docs/scopes not yet
differentially checked; C/C++ preprocessor branch handling is not full
conditional evaluation; Vue/Svelte only parse script regions; JSX expression
interior declarations are intentionally opaque. No `zg-engine` integration,
production switch, or benchmark was performed.

### Phase 3 follow-up 4 — golden differential gate and limitation fixes (2026-12-16)

Ran the planned golden/differential gate across the frozen Phase 3 corpora,
`fmt`, CLI11, Ricons C#, and `zed-rust` (13 corpora total), comparing legacy
extractor golden outputs against `code-outline` on kinds, names, exact byte
ranges, scopes, signatures, and documentation, with legacy parse-error fallback
files tracked separately. Full per-corpus table, field checks, and residual
classification are in
`~/.cache/zvec-grep/code-parser-20261215/verification/golden-diff-v1/REPORT.md`.

Gate-driven fixes:
- **Rust:** fixed angle tracking in item headers swallowing declarations after
  const/static initializer comparisons/shifts (`paths.rs` 3 -> 94 declarations;
  `zed-rust` old-only 771 -> 0); fixed `static mut` naming and pending-doc leak
  across function closing braces; added `documentation_fragments` side table
  (`OuterComment`, decoded `DocAttribute`, `InnerDoc` owners incl crate `None`)
  and fixtures. `zed-rust` matched 70,446/70,446 with exact ranges
  70,446/70,446; 18,975 outer and 1,883 inner fragments emitted.
- **C#:** local functions inside method/constructor bodies (including tuple
  returns) and top-level local functions are indexed; parse-all preprocessor
  policy. Ricons matched 159,792/159,792 with 0 old-only, 0 non-fallback
  new-only, 0 scope/doc mismatches; residual range/signature differences are
  legacy span truncation and namespace header-vs-body representation.
- **C++:** function template specializations indexed by base name; retired the
  active-branch-only preprocessor skip in favor of parse-all branches (no
  conditional evaluation), matching the documented policy and C#/legacy
  preprocessor semantics.
- **JS/TS/TSX:** fixed `declare global` transparency, class-method object return
  types swallowing members, generic field arrow types, destructuring consuming
  statements, interface function-typed properties, generic/async arrow
  constants, and newline continuation edges. JSX expression interiors remain
  opaque after a synthetic legacy differential showed legacy-only entries inside
  JSX were function-local arrow callbacks under the same opaque-body contract.
- **Go:** embedded interface entries no longer swallow following methods
  (old-only 190 -> 188; residual is legacy kind-recovery/inline-interface
  differences). **Python:** 0 old-only; new-only is nested classes inside
  functions per contract. **Java:** old-only 564 classified as legacy
  anonymous-class/enum-constant body over-indexing; non-fallback new-only 871 is
  annotation methods/enum constants. **Vue/Svelte:** script-block contract
  tests added; template markup remains unindexed.

Final structural audit (internal parser only) in
`~/.cache/zvec-grep/code-parser-20261215/verification/phase3-corpus-audit-final-v1/results/`:
all 10 audited corpora (including `zed-rust`) have 0 invariant violations and
0 panics. Linux-C has 20 and Chromium-C++ 12 `UnclosedDelimiter` diagnostics at
EOF from parse-all preprocessor branches whose braces split across conditional
branches; all other corpora have 0 diagnostics. Latest declaration counts:
linux-c 1,278,627; chromium-cpp 132,169; kibana-js-ts 16,742; vscode-js-ts
372,259; prometheus-go 20,719; spring-java 46,287; django-python 44,256;
element-plus-vue 6,651; svelte-svelte 13,758; zed-rust 74,621.

Verification: `cargo test --locked -p code-outline` 85 passed; strict Clippy
`-D warnings`, package `cargo fmt --check`, and `deslop-please code-outline`
pass. No `zg-engine` integration, production switch, or performance
qualification was performed. Remaining accepted limitations are recorded in the
golden report (macro expansion/conditional evaluation, C++ compound namespace
and out-of-line qualified member scopes, JS/TS locals and JSX expressions, Java
anonymous-class bodies, Vue/Svelte templates, and raw-span normalization
deferred to the Phase 4 adapter).

### Phase 4 completion checkpoint — integrated adapter and production switch (2026-12-16)

Implemented the thin `zg-engine` adapter (`rust/crates/zg-engine/src/extraction/code/adapter/mod.rs`,
`signature.rs`, `docs.rs`) from `code-outline` declarations to current code metadata,
chunking, and source ranges. Removed the tree-sitter parser pool, old adapter/arena
helpers, and the tree-to-Arena walk; `code.rs`/`walk.rs` now use one internal
parser path with existing plain-text fallback only for unsupported/empty cases.

Adapter/parity work included:

- Rust documentation-fragment consumption: decoded `#[doc = ...]` (raw, escaped,
  unicode), outer comments, and inner docs attached to their declaration owner;
  crate-level inner docs (`owner = None`) attach to the first top-level declaration
  when no module entity exists. Tests cover crate/module/owner boundaries and
  non-doc attributes.
- C# namespace span policy, JavaScript/TypeScript export-prefix trimming, C++
  namespace scope records skipped to match legacy entity surface, Go alias and
  C/Rust union/unclassified type handling, and raw signature/documentation
  normalization fixtures across languages.
- Fixed multi-declarator duplicate entity IDs discovered by real-corpus indexing
  (`HRM2.0/.../SalaryController.cs`): C/C#/Java/Go multi-declarator records are
  narrowed to per-name ranges; C typedef aggregate placeholders shadowed by their
  alias are skipped; C postfix aggregate attributes no longer create bogus aliases.
  Final 13-corpus integrated golden outputs have **0 duplicate `(start,end)`
  entity ranges**; a regression test covers C/C#/Go/Java multi-declarators.
- Tree-sitter dependency cleanup: removed all Tree-sitter entries from workspace
  and `zg-engine` normal dependencies; `cargo tree -p zg-engine -e normal` has no
  Tree-sitter. Residual deviation: the unrelated test-only RAG-candidate research
  fixture (`src/extraction/tests/rag_candidate/csharp_facts.rs`) still uses
  `tree-sitter` + `tree-sitter-c-sharp` as dev-dependencies; it is not production
  code and was left intact to avoid rewriting unrelated research tests. `cargo
  tree -p code-outline` remains only `memchr` and `unicode-ident`.

Verification:

- Integrated golden parity: final 13-corpus outputs and comparison summaries under
  `~/.cache/zvec-grep/code-parser-20261215/verification/phase4-golden-integrated-v1/`
  (`REPORT.md`). Ricons C#: 159,792/159,792 matched, 0 old-only, 0 non-fallback
  new-only; zed Rust: 70,446/70,446 matched, 0 old-only, exact matched ranges;
  Python 0 old-only; all remaining differences are reviewed residuals from Phase 3
  or intentional adapter normalization.
- Serial engine tests: final `cargo test --offline -p zg-engine --lib --
  --test-threads=1`: **879 passed, 0 failed, 34 ignored** (includes extraction,
  outline, docs, adapter, storage, workspace suites).
- Code-outline checks: **88 passed**; strict Clippy (`-D warnings`), package
  formatting, and `deslop-please code-outline` pass. Changed `zg-engine` files pass
  `rustfmt --check`; `cargo fmt --all --check` still reports an unrelated
  pre-existing diff in `zg-transport-mcp/src/tests.rs` that was not modified.
- Phase 4 E2E: 42-file multi-language fixture, 293 entities, exit 0, 815 ms using
  the already-built native SDK (no native rebuild); receipt in
  `~/.cache/zvec-grep/code-parser-20261215/verification/phase4-e2e-v1/REPORT.md`.

### Phase 5 — Performance qualification (2026-12-16)

Controlled receipts are under
`~/.cache/zvec-grep/code-parser-20261215/measurements/phase5-20261216/` with
`REPORT.md`; final paired extraction used the baseline binary built from base
`4502132f` and the final new binary. Host state, affinity, pressure, governor,
frequency, process samples, raw JSON, and binary/SDK hashes are retained. Peak
PSS is sampled at 10 ms; no exact heap-allocation instrumentation was available.

Full-corpus extraction (same frozen files, concurrency 1, final paired window):

| corpus | wall baseline -> new | wall speedup | CPU speedup | peak PSS baseline -> new |
| --- | ---: | ---: | ---: | ---: |
| Ricons C# | 16.381 s -> 0.954 s | 17.17x | 19.45x | 44.6 MB -> 25.4 MB |
| zed Rust | 8.248 s -> 0.892 s | 9.25x | 10.21x | 103.4 MB -> 28.6 MB |
| Chromium C++ | 14.907 s -> 0.974 s | 15.30x | 17.85x | 40.6 MB -> 27.0 MB |

Standalone `code-outline` parser-only harness (5 warm passes in memory; median):
Ricons C# 255.9 MB/s wall (0.208 s), zed Rust 214.2 MB/s (0.288 s), Chromium C++
333.0 MB/s (0.193 s), 0/0/12 diagnostics. Baseline parser-stage wall was
10.7/4.0/9.6 s from extraction profiles; isolated baseline parser CPU was not
captured.

End-to-end indexing on a paired 1,600-file / 11.9 MB mixed fixture from the three
frozen corpora (same command/concurrency/fresh index; final binaries): wrapper wall
6.766 s -> 4.887 s (**1.38x**), pipeline wall 6.355 s -> 4.473 s (1.42x),
candidate ingest 3.97 s -> 1.70 s (2.34x), peak sampled PSS 496 MB -> 517 MB
(+4%) because new extraction emits 25,953 vs 22,634 entities (+14.7%); index size
120.1 MB -> 128.2 MB. CPU was 27.4 s -> 30.1 s for the same coverage-expanded
output. The full-Ricons stress run found and fixed the duplicate-range defect; a
later paired full-Ricons run under heavy host contention (loadavg 6.5 -> 15,
kswapd/IO pressure) showed ingestion 34.3 s -> 21.3 s but a noisy finalize/seal
and is preserved as a stress observation, not used for the speed claim.

Verdict: extraction throughput and measured temporary memory pass the provisional
floor strongly; parser-only throughput is 209-333 MB/s; paired mixed-language
indexing wall time improves beyond host drift (1.38-1.42x) while indexing more
entities. End-to-end peak PSS is slightly higher on the coverage-expanded mixed
fixture (extraction temporary memory is lower on all three full corpora); no
production-ready/public-release claim is made beyond this qualification. Single-run
uncertainty and host-load drift are recorded rather than smoothed over.

### Phase 6 — Full syntax decision and public-extraction readiness (2026-12-16)

Decision: **do not add an opt-in lossless CST now.** Indexing v1 succeeds with
outline mode, there is no consumer demand for near-complete syntax, and a CST
would add parser/storage cost outside the indexing contract. Keep the API as
`parse_outline(source, Language)` with diagnostics in `ParseResult`; a lossless mode can be a separate future opt-in if demand and a maintenance
owner exist.

Stabilization performed:

- Updated `rust/crates/code-outline/README.md` with production integration,
  limitations, verification, and performance state; restored the Apache-2.0
  `LICENSE` next to the crate; added package description/keywords/categories,
  `publish = ["crates-io"]`, and an explicit include list (`src/**`, README,
  LICENSE, Cargo.toml).
- Standalone consumer test: external crate
  `~/.cache/zvec-grep/code-parser-20261215/verification/phase6-standalone-consumer-v1/`
  depends only on the `code-outline` path, parses Rust/C++/TypeScript/C#/Vue
  fixtures, and prints success (8 declarations total); dependency tree is only
  `memchr` and `unicode-ident`. Receipt files: `run.txt`, `tree.txt`,
  `package-list.txt`.
- Packaging: `cargo package --offline --allow-dirty -p code-outline --list`
  includes LICENSE/README/src (38 files, 431.4 KiB packaged); package build
  verification passes. `cargo publish --dry-run --allow-dirty -p code-outline`
  succeeded (packaged and verified, then aborted upload due to dry run); receipt
  `publish-dry-run-network.txt`.
- No upload, git tag, public repository, or release was created. Creating a public
  repo or actual crates.io publication requires an owner decision on maintenance
  ownership and versioning.

### Phase 7 — Independent Parser Qualification & Architecture Research (2026-12-16)

Status: complete for the research/qualification scope; code fixes and reports
written, working tree uncommitted. External evidence root:
`~/.cache/zvec-grep/code-parser-20261215/phase7-20261216/`.

- **7A Deep audit** (`audit/DEEP-SOURCE-AUDIT.md`): 32 files / 12,943 lines
  (9,695 code, 3,248 tests), 95 tests, 0 production unsafe/unwrap/expect/panic,
  2 normal deps. Found and fixed real O(n²) defects (Rust per-char UTF-8 tail
  validation; C/C++ doc-comment predecessor scan) and Java/C edge defects; speedup
  attribution from profiles shows parser 157.57 s -> 5.33 s plus AST-walk
  44.78 s -> 6.19 s and 13,497 legacy fallbacks -> 0, not a single optimization.
- **7B Independent correctness** (`correctness/CORRECTNESS-REPORT.md`): Python
  AST 44,255/44,255, javac 46,424/46,424, Roslyn 160,303/160,303, Go parser
  20,542/20,767 (98.9% recall / 99.1% precision); JS/TS/Vue/Svelte differential
  identified destructuring bindings (795/974 Vue, 895/1,031 Svelte misses),
  `module.exports` extras, and quoted ambient/module member differences; Rust
  syn 71,974 matched (98.86% recall / 96.45% precision; residual classification
  outstanding). C/C++ Clang reference with stripped includes is not a valid
  full-grammar oracle (thousands of semantic errors and fields/locals outside
  the outline contract); C/C++ evidence is legacy differential (not parity) +
  invariants + 243-fallback structural check (238 files, 5,578 decls, 0 bad).
- **7C Robustness** (`robustness/ROBUSTNESS-REPORT.md`): final 1,500,000-case
  mutation fuzz across 3 seeds = 0 panics/invariant/parse errors. Fuzzing found
  and fixed Rust block-comment EOF panic and Go grouped type/var/const malformed
  `}` infinite loops (regression tests added). Adversarial 16-case suite passes
  (deep nesting, 20k JSX, 62.4 MB/2.4M-decl minified C no stack overflow;
  bounded per-file memory caveat ~3.8x source for declaration vector). Linux-C
  0.91 GB multicore scaling 1.81 s -> 0.30 s (6.11x at 16 threads); all-13
  parser-only 3-repeat harness 181 MB/s aggregate over 4.255 GB processed.
- **7D Performance** (`performance/ALL13-EXTRACTION-REPORT.md`): paired full
  13-corpus extraction (1,418.3 MB, 83,302 files) wall **232.63 s -> 17.70 s
  (13.14x)**, parser sum 157.57 s -> 5.33 s (29.6x), fallbacks 13,497 -> 0,
  CPU 217.4 s -> 17.8 s (~12.2x), PSS lower on all 13 corpora. Single run per
  corpus/variant; host snapshots recorded.
- **7E Architecture** (`architecture/CODE-INTELLIGENCE-ARCHITECTURE.md`):
  keep Level-0 `code-outline` as fast path; do not make a full CST/semantic/CFG
  engine default. If pursued, use separate optional crates/features, selective
  materialization (span-anchored facts), LRU on-demand cache, and start with a
  bounded single-language (TS or Java) semantic/syntax spike; incremental
  intra-file parsing is an editor feature, not an indexing prerequisite.
- **7F** code fixes + Phase 8 candidate priorities
  (`recommendations/PHASE8-PRIORITIES.md`); plan/README updates and regression
  tests included. `code-outline` 95 tests, clippy `-D warnings`, crate fmt and
  deslop pass; full `zg-engine` lib tests result recorded in
  `phase7-20261216/verification/zg-engine-lib-tests.log`.

### Phase 8 — Track A Outline Completeness + Track B Deep Analysis Research (2026-12-16)

- **Track A — Outline Completeness**
  - **JS/TS/Vue/Svelte destructuring**: `src/js/members.rs` now indexes bound
    identifiers in object/array destructuring patterns (nested, aliases,
    defaults, rest, computed keys, array holes, type annotations, multiple
    declarators) and fixes a TypeScript non-null-assertion ASI swallow that
    consumed the following declaration. Differential against the TypeScript
    reference: element-plus-vue recall **87.20% -> 97.95%** (misses 974 -> 156),
    svelte **93.02% -> 99.65%** (1031 -> 51), kibana 98.82% -> 99.01%, vscode
    98.64% -> 98.67%; extras unchanged (17/27/430/4,449). Report:
    `phase8-20261216/track-a/JS-DESTRUCTURING-REPORT.md`.
  - **Rust syn residual classification**: raw 71,974 matched / 98.86% recall /
    96.45% precision is explained by impl-name spelling (last-segment vs
    generic/self type) and doc spans outside declaration ranges; with impl-name
    normalization **72,765 / 72,802 matched (99.95% recall)**, remaining 37
    reference misses are impl-target naming (tuple/slice/reference/trait
    object), and extras are intentional nested/local items and impl headers.
    No parser change justified. Report:
    `phase8-20261216/track-a/RUST-SYN-RESIDUAL-REPORT.md`.
  - **C/C++ verification method**: replaced the invalid stripped-include Clang
    oracle with a real-include libclang oracle restricted to outline contract
    categories and clean TUs (fmt: 60/70 clean, CLI11: 57/107 clean). CLI11
    clean subset 296/327 recall 90.5%, precision 98.3%; fmt raw 40.2% due to
    libclang template-parameter spelling / inline namespace macro scope, not
    missing files; residual causes documented. Report:
    `phase8-20261216/track-a/CPP-VERIFICATION-METHOD.md`.
  - **Coverage/diagnostics/silent-omission audit**: zero-declaration and JS
    residual audit across all corpora; expected categories (opaque test
    callbacks, template markup, macro-generated headers, package-info/data
    files) separated from real residuals (quoted/computed members, ambient
    modules, C/C++ macros); diagnostics only 20 Linux-C + 12 Chromium-C++ per
    pass (`UnclosedDelimiter` at EOF for preprocessor-brace splitting), 0
    invariant/panic/parse errors. Report:
    `phase8-20261216/track-a/COVERAGE-DIAGNOSTICS-AUDIT.md`.
  - **Multicore scaling research**: 6 P-cores (12 SMT) + 8 E-cores topology
    measured; preloaded parse-only plateau ~7.8x at 20 logical threads with
    2.44x CPU-work inflation; FS-read best ~6-8 threads (~5.2x), 10-20 threads
    no better on shared host; E cores ~0.64x P single-thread; no parser shared
    state/lock bottleneck; recommend bounded 6-8 worker pools, file-level
    parallelism, and quiet-host benchmark methodology. Report:
    `phase8-20261216/track-a/MULTICORE-RESEARCH-REPORT.md`.
  - `code-outline` 98 tests pass; strict Clippy/fmt/deslop pass; Phase 8
    all-13 parser gate total wall 23.27 s vs Phase 7 23.52 s; interleaved JS
    old/new deltas -1.4%..+1.5%; fuzz 2×500k cases 0 panics/invariants/parse
    errors; `zg-engine` release lib tests serially **879 passed, 0 failed, 34
    ignored**.
- **Track B — Deep Code Analysis Research (external prototype)**
  - Independent Python prototype `phase8-20261216/track-b/prototype/tsfacts/`
    (no production dependency): TypeScript-like lexer/parser -> fixed-width
    event stream -> lexical resolver -> facts for imports/exports, scopes,
    bindings, references, member/calls, assignments, CFG blocks/edges, and
    source-grounded evidence (byte span/line/column/snippet).
  - Four representations compared: direct fact extraction, event stream,
    compact AST arena, selective IR profiles. All full-fact modes are
    byte-identical on fixtures; direct/slective avoid intermediate memory;
    event stream +21.7% bytes, compact AST +29.9% (wider 48-byte nodes);
    selective `outline_like` retains 36.5% of full fact bytes, `rag_references`
    68.2%, `operations_cfg` 82.6%; evidence dominates fact payload (store spans
    + line index, hydrate snippets on demand). Report:
    `phase8-20261216/track-b/TRACK-B-REPORT.md`.
  - Recommendation: keep `code-outline` as fast path; if Phase 9 proceeds, use
    a bounded Rust fact/event prototype over a span-only scanner with selective
    profiles, not a universal lossless CST; semantic engine remains opt-in.
- All Phase 8 evidence lives under
  `~/.cache/zvec-grep/code-parser-20261215/phase8-20261216/` (worktree remains
  uncommitted on `experiment/code-parser-20261215`).

## 6. Current state and immediate next steps

The production code-indexing path uses the internal `code-outline` crate for all
supported language formats (C, C++, C#, Go, Java, JavaScript/TypeScript/TSX,
Python, Rust, Vue, Svelte script blocks). Its normal dependency tree is only
`memchr` and `unicode-ident`; `zg-engine` normal dependencies have no Tree-sitter.
The adapter and parser are covered by 98 code-outline tests, 879 serial release
engine lib tests (0 failed, 34 ignored), 13-corpus golden/invariant checks, and
Phase 7/8 qualification reports (correctness, robustness, 13-corpus
performance, architecture, Track A completeness, Track B research). The only remaining Tree-sitter dependency is a
test-only dev-dependency for the unrelated RAG research fixture; known residuals
are recorded in the README/Phase 7/8 reports (C++ macros/fields/out-of-line
scope, opaque bodies/templates, JS parent-scoped/quoted members, raw-span
conventions, Rust syn impl-name classification, Go representation conventions);
JS/TS destructuring was closed in Phase 8.

Immediate next steps are owner decisions, not further autonomous parser expansion:
Phase 8 is complete; track B remains an external research prototype awaiting
owner direction for a bounded Rust Phase 9 spike (if any).

1. Review and commit the Phase 4-7 working-tree changes on
   `experiment/code-parser-20261215` (still uncommitted); decide whether to
   remove or migrate the test-only RAG `csharp_facts` Tree-sitter dev-dependency.
2. Decide whether to start any Phase 8 candidate priorities from the Phase 7
   recommendations (P1 outline correctness gaps, real-compile-db Clang oracle,
   or bounded TypeScript/Java semantic spike); do not assume a full CST is wanted.
3. If an independent public use case and maintenance owner are assigned, decide
   whether to publish `code-outline` (dry-run passed; no upload/repo was created).
4. If tighter performance confidence is needed, repeat the paired mixed E2E and
   full-Ricons E2E under a quieter host; Phase 7 receipts preserve host drift and
   the single-run caveat.
5. Revisit optional lossless CST support only if a concrete consumer requires it;
   do not force that cost into outline/indexing mode.

## 7. Reference evidence

These sources inform the design; none is an apples-to-apples benchmark of this parser against the current zg pipeline:

- [Tree-sitter implementation](https://tree-sitter.github.io/tree-sitter/5-implementation.html) — deterministic LR is the common path; a custom parser must beat an optimized runtime, not a naive tree builder.
- [ast-grep GLR/layout investigation](https://ast-grep.github.io/blog/tree-sitter-glr-arena) and [end-to-end optimization report](https://ast-grep.github.io/blog/tree-sitter-end-to-end) — parser-only gains can diverge from lifecycle/application results.
- [Oxc performance notes](https://oxc.rs/docs/learn/performance.html) — arena and lexer fast paths are useful techniques, not proof of superiority over Tree-sitter.
- [rust-analyzer syntax architecture](https://rust-analyzer.github.io/book/contributing/syntax.html) — a language-specific example of resilient, lossless syntax representation for the future optional mode.
