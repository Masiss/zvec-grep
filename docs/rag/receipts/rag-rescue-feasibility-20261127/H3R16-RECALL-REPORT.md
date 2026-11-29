# H3R16 narrow recall probe (offline, no engine port)

## Correction accepted

The earlier “2/11” answer used a mixed-version set from this workspace, not the 11 B64 cases in `~/.cache/zvec-grep/rag-blind-b64-20261127/` (`results.json` records 11 `changed:true` rows, each with `pack.json` and trace). That result is withdrawn as evidence about B64 or blind_v4. The confirmation batch where blind_v4 abstained did not prove B64 swaps useless. No-port decision stands. No selector was rerun here.

## Symbol-mapping uniqueness test

- Broad exact FTS `from_arg_matches` (frozen binary, isolated HOME/TMP, fixed corpus/model cache): 8 files, many `from_arg_matches*` candidates. CamelCase `FromArgMatches` → snake_case `from_arg_matches` alone is **not** unique.
- Bounded lookup using the question's own `dummy` term plus the exact symbol: `--fts from_arg_matches -g '*dumm*'` returns one file (`clap_derive/src/dummies.rs`) with 3 candidate functions; exactly **one** candidate has both symbol `from_arg_matches` and `impl clap::FromArgMatches for #name`.
- Correct candidate: `clap_derive/src/dummies.rs` bytes `[730,1230)`, 500 B, source SHA-256 `f3217ddec1c671e37c6efbc471cda390b0a98092c1bc8b019b02ed3379dca498`.

Receipts: `h3r16-recall/from_arg_matches.stdout` SHA `365c32a9…`, `h3r16-recall/bounded-dummy.stdout` SHA `51aff10f…`.

## Bounded-lookup simulation

Rule simulated (not ported): at most one exact FTS follow-up, scoped by the query term `dummy`; append the single matching candidate **after** the original pool as rank 367 (original H3R16 pool has 366 ranked candidates); no re-fusion, no reranking, no route expansion, no cap change, no schema change.

Measured:

| Quantity | Result |
|---|---:|
| Original pool rank range | 1–366 (unchanged) |
| Correct fragment enters pool | **yes**, appended rank 367 |
| Original TES pack | 2/5 assertions, 24575 B, 35 items |
| Valid one-drop swaps with appended candidate | 13 |
| Minimal chosen drop | `clap_builder/src/derive.rs:8076-8842` (766 B) |
| Final oracle pack | **5/5 assertions**, 24309 B, 35 items, 0 integrity errors |

Provenance: `h3r16_recall_probe.py` SHA `6dfcc111…`, `h3r16-recall/recall-pack-result.json` SHA `b01a4f9b…`.

This is **offline feasibility**: the correct fragment can enter a bounded pool and a valid pack can keep it. It does not prove the production TES selector would select it; that would require a separate engine-arm qualification, not done here.

## Scope control

- H3R15 and the missing parts of H3C03 are **not** assumed to share this cause; no fix applied to them.
- Indexing untouched. The `env/` discovery defect in H3R10 remains a separate, proven indexing issue; v3.1 fixes it only in the test corpus.
- Selector untouched; blind_v4 not promoted; TES unchanged; no schema change.
- Worktree remains at `3178c8f` with the two pre-existing untracked plan docs.
