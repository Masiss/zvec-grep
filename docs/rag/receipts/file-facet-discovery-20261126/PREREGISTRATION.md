# Preregistration — file/facet discovery expansion v1

Date: 2026-11-26. One authorized offline arm; no tuning after results.

## Hypothesis

Current ranking cannot recover entities absent from the candidate pool. Adding a
small number of gold-blind file-identifier and query-facet FTS query groups to
the existing hybrid primary query will improve exact evidence recall, especially
C# D09/D10, without changing the index, model, ranker, selector, resolver or
24 KiB cap.

## Frozen inputs

- Cases and corpora from `fragment-coordinate-repair-20261126/final/frozen`.
- Isolated real copies under `work/{rust,csharp}-corpus`.
- Binary: `/home/masis/.local/bin/zg-6b6f294`, clean release.
- Model cache: `/home/masis/.cache/zvec-grep/rust-rag-20261126/model-cache`.
- Baseline packs: final `packs/{split}/G1K4`.
- Source/case hashes: `INPUTS.sha256`, `rust-source.sha256`,
  `csharp-source.sha256`.

## Arms

### C0 control

Exact prior command/environment:

- positional question;
- `--fuse --limit 50 --preview short --trace --mode direct --refresh off`;
- G1K4 flags: fragment flow/relevance, RRF-only rank, rank-only selection,
  24,576-byte cap, 64-item cap, budget selection, pack output.

### A — file/facet discovery expansion

Same command and environment as C0, plus at most four FTS query groups:

1. Up to two explicit query identifiers that exactly match a file stem,
   case-insensitive. Identifier extraction is the existing multi-route
   `explicit_query_ids` logic; generic/no-file-match identifiers are skipped.
2. If fewer than two file-identifier groups were added, add deterministic FTS
   facets from the existing `question_terms`/IDF receipt:
   - rare facet = top 3 remaining terms by descending IDF, lexical tie-break;
   - broad facet = next 5 remaining terms.
   Empty facets are omitted. No new vector query groups are added.

All groups use the existing engine fusion, ranker, selector and pack writer.
There is no post-hoc pool merge, reranking, resolver change or candidate pruning.
The operational expansion bound is four extra query groups at the existing
50-hit group limit; new file/fragment counts are recorded as diagnostics. The
hard delivered resource bound remains 24 KiB/64 items.

## Required checks before quality

1. C0 control must reproduce all 24 frozen packs byte-for-byte.
2. Every delivered pack must have status ok, zero gaps, valid hash/range/content,
   <=64 items and <=24,576 bytes.
3. R10 must remain 3/3; no C0 all-gold case may be lost.

## Quality gates

- At least one new C# all-gold case; D09 or D10 is the intended diagnostic.
- No Rust all-gold regression.
- Union exact-span count must not decrease in either split.
- Macro precision must not decrease in either split.
- Mean tokens <=1.10x C0 in each split.
- Report per-case bytes/items/tokens and discovery delta.

Any failed gate => NO-GO. No second variant, weight tuning, broader route,
reindex or production port is authorized by this preregistration.
