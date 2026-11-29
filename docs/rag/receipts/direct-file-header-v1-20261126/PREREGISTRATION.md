# Preregistration — direct exact-file/header route v1

Date: 2026-11-26. One offline pack-policy arm on frozen C# benchmark v2.

## Hypothesis

D10's target files are already in the v2 candidate pool but arrive too late for
the 24 KiB C0 pack. A small gold-blind direct route for explicit query identifiers
that exactly match file stems can deliver the relevant class/type header before
C0 fill, including one referenced type file, without reindex or broad query
expansion.

## Frozen inputs

- Benchmark: `csharp-sql-benchmark-v2-20261126`.
- Cases: `frozen/csharp-cases-v2.json` with explicit BOM-aware byte gold.
- Corpus/index: self-contained v2, generation
  `d9bc5400-05b9-404e-a0cc-0fbf167872e9`.
- C0 packs: benchmark v2 `packs/csharp/C0`.
- No index/model/source/gold changes.

## Arm A policy

For each case:

1. Extract explicit identifiers using the existing multi-route logic.
2. Select at most two identifiers that exactly match a file stem,
   case-insensitive. Choose the lexically first path for duplicate stems.
3. For each selected file, create one source window:
   - if the identifier is a C# `class/interface/struct/enum` declaration, start
     at that declaration keyword;
   - otherwise start after a UTF-8 BOM if present, at byte 0 otherwise;
   - end at start + 1024 bytes or EOF, adjusted inward to a UTF-8 boundary.
4. From the first window, find at most one additional identifier matching a file
   stem and add one window from that file, using the same rule.
5. Hard cap: two files, two windows, 1024 bytes each.
6. If all direct windows are already fully covered by the C0 pack union, return
   the C0 pack unchanged.
7. Otherwise insert direct windows first, then replay C0 items in original order.
   Subtract already-covered byte intervals from each C0 item and append only
   remainders that fit the existing 24 KiB/64-item caps.

This is a bounded pack-prefix policy, not a reranker. No resolver, model, query
route or index change is introduced.

## Gates

- All 12 packs valid: status ok, zero gaps, valid hash/range/content, <=64 items,
  <=24,576 bytes.
- Packs for cases without a direct-file match remain byte-identical to C0.
- No C0 all-gold loss; D09 and D11 remain all-gold.
- D10 becomes all-gold with 2/2 exact spans.
- Overall C# all-gold >=3/12 and exact >=5/25.
- Macro precision >= v2 C0.
- Mean tokens <=1.10x v2 C0.
- Input/source/index hashes unchanged.

D07/D12 have no explicit file identifier in the frozen question and are expected
to remain unchanged; this arm does not guess the omitted proc name.

Any failed gate => NO-GO. No second variant or production port is authorized.
