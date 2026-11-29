# Metadata discriminability audit (gold hidden during fact construction)

## Order of operations

1. `metadata_audit.py` SHA-256 `37a3c25b…` built candidate facts from **question + saved trace + source bytes only** (`metadata-audit-facts-gold-hidden.json` SHA `5e159fad…`). Gold, assertions, answer keys and case IDs were not inputs to this phase.
2. Only afterwards were labels joined from gold (`metadata-audit-labels.json` SHA `72d694b0…`) to identify useful (oracle-needed) and noisy (top-ranked but unnecessary) fragments.

Visible core facts: `rank`, fused `score`, `path`, `entity_id`/`fragment_id`, byte length, `matched_by`, query-group rank, path-hit, query-symbol hits, v4 anchor count, op-site term count.

Cases: v4-accepted `H2R14` / `H2C10` (v2.1); v4-missed `H3R03` / `H3R10` / `H3C11` (B64/v3.1, already-saved traces only, no new tuning); TES-sufficient `H4R01` / `H4C01` (v4.1).

## What the facts show

| Case | Useful fragment visible facts | Top noisy fragment visible facts | Discriminable under common contract? |
|---|---|---|---|
| H3R03 | rank 207, score .178, path-hit, 3 anchors, 4 op-terms | rank 3, score .912, same path, path-hit, 4 anchors, 5 op-terms | **No** — useful is worse on every core fact |
| H3R10 | ranks 55/139, scores .416/.230, path-hit, 5 anchors, 4/2 op-terms, one vector-only | ranks 3/5, scores .943/.859, path-hit, 4/6 anchors, 2/5 op-terms | **No** — noisy has better rank and comparable/better counts |
| H3C11 | ranks 80/152, scores .313/.230, same entity_id as each other, 2/3 anchors, 1/2 op-terms | rank 2, score .503, path-hit, 3 anchors, 2 op-terms | **No** — same symbol/path contract, useful is lower-ranked |
| H2R14 | no gold-useful fragment (TES sufficient); v4 accepted rank 93 over top rank 2 | rank 2, score .938, 4 anchors | **No benefit to label** — acceptance was a tie artifact |
| H2C10 | no gold-useful fragment (TES sufficient); v4 accepted rank 43 over top rank 3 | rank 3, score .846, 6 anchors | **No benefit to label** — acceptance was a tie artifact |
| H4R01 / H4C01 | no missing assertion | baseline and top unselected overlap on path/symbol facts | Not testable; no opportunity |

Concrete overlap examples: in H3R03 both useful and noisy fragments are in `help_template.rs`, both hit `bin/template/help`, and the noisy fragment has more anchors and a 69× better rank. In H3R10 `mod.rs:11849-12659` and the useful `mod.rs:6088-7599` share `clap/complete/completion/registration/shell` symbol hits and path scope; rank/score favor the noisy one. In H3C11 the useful fragments and top noisy fragment are in `ContractResignController.cs` with `contract/resign/status/evaluation` symbols; rank favors noisy.

## Conclusion

Under the current common contract (path, symbol co-occurrence, entity identity, rank, score, anchor/op counts), useful and noisy fragments are **not distinguishable**; on B64 missed cases the useful fragments are systematically lower-ranked and no richer in visible metadata. Adjusting score weights cannot recover a signal that is absent or inverted.

Therefore:

- The offline counter-selector trial is **not run**. The condition “metadata truly separates fragments” failed.
- `blind_symbol.py` SHA `fbc2fe95…` and confirmation manifest `SYMBOL-CONFIRM-FROZEN.json` SHA `d6375ab4…` are preserved as a **NOT-ADMITTED** artifact; they are not used, not ported, and their confirmation batch was not run.
- TES and `blind_v4.py` remain unchanged; no further tuning was performed on B64.

## Specific extractor fact to add (proposal, not yet a selector)

The missing visible fact is **which query clause is actually executed at a code site**, not merely which symbols are mentioned. Proposed deterministic extractor output, to be frozen before any new selector:

- `clause_sites`: split the question into clauses; for each clause derive object tokens; emit a per-clause count of code windows where an object token co-occurs with an operation cue (`if`/`else if`, assignment, call-with-arguments, `=>`, template/string literal).
- `decision_branch`: boolean for questions asking “distinguish / versus / which case”, satisfied only if the fragment contains the concrete branch test(s) (e.g. `if (status == 1)`, `else if (status == 2)`, `if args.is_empty()`).

Examples from the audit: H3R03 useful has `bn.replace(' ', "-")` under the subcommands clause; noisy has only `template.split('{')` / `"bin" =>`. H3R10 useful has `args.drain(...)` + `if args.is_empty()` + both write calls; noisy has doc/history windows. H3C11 useful has `if (status == 1)` / `else if (status == 2)` with the exact templates; noisy has generic editor/helper code. This fact is absent from the current extractor; it must be validated on a new question batch, not fitted on B64.

## Pre-port evidence status

None of the three requested port gates has been satisfied: (1) quality on a fresh batch with separate opportunity/rescued/loss counts — not run; (2) p95 selector and full-query time, allocation, pack size — not measured; (3) cross-language/transfer and missing-metadata modes — not run. No port is authorized by this audit.

No engine, source, index, model, daemon or TES change; worktree remains clean apart from the two pre-existing untracked plan docs.
