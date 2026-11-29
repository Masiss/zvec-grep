# Metadata-share measurement (2026-11-29)

**What was measured.** For every fragment the indexing pipeline would embed, the
UTF-16 length of the metadata prefix (`symbol:`, `scope:`, `signature:`,
`doc:`) that `vector_content_for_fragment` prepends, versus the fragment content
it is prepended to. Chunk options are `index_chunk_options(Some(1024),
file_text)` (1 894 chars / 15 % overlap, 1 024 for token-dense files), extraction
is `extract_for_indexing`. Instrument: `zg-engine/src/extraction/metadata_share.rs`,
one `#[ignore]`d test, no assertions, stdout only, no product behaviour.

**Command** (both corpora; the ignored test prints one `METADATA_SHARE_JSON` line):

```
METADATA_SHARE_ROOT=<root> METADATA_SHARE_GLOB='**/*.rs|**/*.cs' \
  cargo test -p zg-engine --lib metadata_share -- --ignored --nocapture
```

Corpora: `~/.cache/zvec-grep/h3r10-index-fix-20261127/corpus-v2` (all 337 `.rs`),
`~/.cache/zvec-grep/rag-phase5-heldout-eval-20261127/work/csharp-corpus` (first
400 of 816 `.cs`; the 400-file cap is the sample boundary). Raw: `RESULTS.json`.
| corpus | files | fragments | metadata p50 | content p50 | ratio p50 | metadata > content | single-fragment ratio p50 | chunked ratio p50 |
|---|---|---|---|---|---|---|---|---|
| Rust | 337 | 5 668 | 90 | 306 | 0.320 | 23.8 % | 0.456 | 0.047 |
| C# | 400 | 10 870 | 66 | 43 | 1.517 | 68.7 % | 1.543 | 0.048 |

Ratio p90/p99: Rust 1.97/5.50, C# 1.64/3.61. Metadata truncated by the
`max_chars/4` budget: 297/5 668 Rust, 15/10 870 C#. Token figures at 1.85
chars/token are **estimates**: Rust metadata 48.6 vs content 165.4 tokens p50;
C# metadata 35.7 vs content 23.2 tokens p50. Percentiles are nearest-rank.

**What this means for metadata-lite embedding.** The threshold was: median
metadata share above ~35 % makes a metadata-lite re-embedding experiment worth
running, below ~20 % it is not. Rust lands at 32.0 % (single-fragment entities
45.6 %, aliases/modules/values far above 100 %), i.e. in the undecided band: the
shared prefix is material but not dominant, and cutting it changes 0.32 of the
embedded text on median. C# lands at 151.7 % (68.7 % of fragments carry more
metadata than content; field/property `value` entities are 65 % of fragments at
ratio 1.56), so for C# a metadata-lite variant is clearly worth a re-embedding
experiment. The per-type table in `RESULTS.json` shows the lever is entity
granularity plus `signature`/`doc`, not the `symbol:` line itself.

**Instrument status.** The module that produced `RESULTS.json` is preserved in this
directory as `metadata_share.rs`; the numbers come from runs at 20:19–20:20 on
`work/recover-rag-evidence-20261126`. A concurrent metadata-lite writer (E18) has since
rewritten the in-tree copy and changed `vector_content_for_fragment`'s signature, so the
instrument is currently adapted/reverted in that worktree and committing it is deferred
to the parent (to land after E18 merges or is reverted); the numbers above are unaffected.
Test-suite status: clean runs are 882 pass / 0 fail / 29 ignored, and 881 / 1 where the
single failure is a known `config::tests` lock flake that reproduces without this module
(2 of 5 isolated `config::tests` runs). The 20:23:41 suite run compiled during the E18
edits and is contaminated, not evidence.
