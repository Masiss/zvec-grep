# Uncovered gold spans — extraction blind spot or pool-visibility artifact?

Read-only. No code changed, nothing built, no `zg` over the 240 cases. Inputs: the 240 dumps re-extracted to
`/tmp/uncovered/` (deleted after use) and both corpus indexes read directly from `.zvec-grep/index/entities/0/scalar.0.ipc`
(Arrow IPC decoded without pyarrow; `entities.payload.source_range` is the canonical range) — the *whole* entity table,
not the pools. Gold spans: v3.1 (32) + B64 (64) + H1/H2/H3 (144) = 301. `zg --status` reports 337/337 rust files,
matching the `files` table (4 881 rust / 15 045 csharp entities).

## Reconciliation with CEILING.md (17)

| step | count | why it moves |
|---|---|---|
| CEILING.md row 2 (dumps, per case) | 17 | only entities *that case's* pool happened to carry |
| ∪ over all 240 dumps + full index | 10 | 7 spans are covered by an entity another case's dump carries (`ArgAction` in `H2-SR05`/`H1-HR04`, `CoreService` in `H3-TC2x`) — pool visibility only |
| BOM-corrected coordinates | **9** | benchmark offsets include a UTF-8 BOM, index ranges do not ("BOM included"; 134/180 gold files) → `H3C15` 48–857 == entity 0–854 |

## The 17 (from CEILING.md), re-diagnosed

| # | case | path: bytes | class | verdict |
|---|---|---|---|---|
| 1 | B64-rust20 | clap_complete/examples/dynamic.rs 0–467 | whole file = `function command` 0–467 | dump artifact |
| 2 | H1-HC15 | .../Base/LocalService.cs 680–1095 | inside `class HrmLocalService` (2 050 B) | dump artifact |
| 3 | H1-HR03 | clap_derive/src/derives/args.rs 28380–28733 | leading `\n`; `collect_args_fields` 28381–28733 | benchmark suspect |
| 4 | H1-HR19 | clap_builder/src/builder/action.rs 12499–13019 | inside `class ArgAction` (3 671 B) | dump artifact |
| 5 | H1-HR20 | clap_derive/src/dummies.rs 1244–1849 | exact `function subcommand` | dump artifact |
| 6 | H1-HR24 | clap_complete/src/engine/complete.rs 15573–15890 | leading `\n`; `complete_value_candidates` 15574– | benchmark suspect |
| 7 | H2-SC23 | .../CbGlones/CbGloneMany.cs 5568–6259 | inside `class CoreService` (5 975 B) | dump artifact |
| 8 | H2-SC24 | .../Procedures/ProcedureCommand.cs 182–1034 | inside `class CoreService` (2 462 B) | dump artifact |
| 9 | H2-SR02 | clap_mangen/src/render.rs 255–578 | leading `\n`; `function about` 256–578 | benchmark suspect |
| 10 | H2-SR11 | clap_builder/src/error/format.rs 695–1648 | trait tail + doc block + `#[non_exhaustive]` + `struct KindFormatter`; 2 entities cover 693/953 B, 258 B doc/attr gap | benchmark suspect |
| 11 | H2-SR18 | clap_complete/src/aot/shells/bash.rs 2422–3697 | leading `\n`; `all_subcommands` 2423– | benchmark suspect |
| 12 | H2-SR20 | clap_builder/src/error/context.rs 1100–2183 | inside `class ContextKind` (1 167 B) | dump artifact |
| 13 | H3-TR13 | clap_complete_nushell/src/lib.rs 6505–7817 | leading `\n`; `generate_completion` 6506– | benchmark suspect |
| 14 | H3-TR22 | clap_mangen/src/render.rs 3310–4202 | leading `\n`; `render_synopsis_option` 3311– | benchmark suspect |
| 15 | v31-H3C15 | DB/Views/EmployeeBaseViews.sql 48–857 | BOM shift; entity 0–854 covers | benchmark suspect |
| 16 | v31-H3C16 | DB/Store/sp_UpdateOrgTotalEmployee.sql 1139–2980 | SQL has no adapter → window chunking; 2 overlapping windows cover 1 841/1 841 B | chunk artifact |
| 17 | v31-H3R02 | clap_builder/src/derive.rs 4412–4827 | `trait CommandFactory` 4412–4801 + 26 B of the *next* item's doc comment | benchmark suspect |

Heads: `\npub(crate) fn collect_args_fields<'a>(` · `\nfn complete_value_candidates(` · `\npub(crate) fn about(roff: &mut Roff, cmd: &clap::Command) {`
· `    fn format_error(error: &crate::error::Error<Self>)` · `\npub trait CommandFactory: Sized {`.

## Verdict

- **Real extraction blind spots for code: 0 / 17.** Every rust/csharp span sits in an emitted `function_item`,
  `trait_item` or `class_declaration` — exactly the rust `entity_types` in `code/adapter.rs` — and those exist.
- **dump artifact 7** — the entity exists in the index *and* in another case's pool; CEILING.md's per-case view
  over-counted. The "lower bound" caveat points the wrong way: the true number is below 17, not above.
- **benchmark suspect 9** — 6 spans start one byte early on a `\n` (the recorded `spans[].text` begins with it: the
  builder sliced from the previous line break); 1 is a +3 BOM mismatch; 1 spans two items; 1 runs 26 B into the next
  item's doc comment.
- **chunk artifact 1** — SQL is `[Code]` but has no `grammar()`/adapter (`code.rs` → window fallback), so a span straddling a stride can never have one covering entity.

Residual real gap is doc-comment/attribute bytes only: **292 B over 301 spans (99.86 % of gold bytes covered)** — and
even those doc bytes are not lost: they ride in `metadata.documentation` (`FromArgMatches`, `KindFormatter`) which
`vector_metadata_text` prepends to the embedded chunk (`extraction/service.rs:146-158`). `#[...]` attributes are in
neither entity nor metadata, but carry no answer text in any of the 9 spans.

## What it would cost to fix

Nothing, for gold-span retrieval: a gap pass for the non-C# languages would not have recovered a single one of the 17 —
the defects are span coordinates, not extraction. The structural gap is real but orthogonal: **9.5 %** of the rust
corpus (247 731 / 2 595 285 B) sits outside every entity in **3 322** segments (736 ≥ 40 B, 342 ≥ 100 B, 188 ≥ 200 B),
dominated by `#[...]` attributes (1 638), `///`/`//!` docs (290), `use` lines (163). C#, which runs
`append_csharp_gap_entities`, has 11 707 B left in gaps (922 gap entities of 15 045), so extending that pass to Rust
(`code.rs:110-119` gates on `adapter.language() == CSharp`) is localized: about **+736 entities (+15 % of 4 881)** at a
40 B threshold, ~2.4 k with none (estimate from this census, not a measurement) — buying searchability of attributes and
comments, ~9.5 % more embedded bytes, one more entity class, and nothing for the 301 gold spans.

Coverage: span bytes and neighbours read from disk, both full entity tables read (ranges + metadata), dumps→index
15 689/15 689 ids (0 missing). Not done: per-span `zg` query (the index read *is* the store `zg --status` reports), re-index, harness.
