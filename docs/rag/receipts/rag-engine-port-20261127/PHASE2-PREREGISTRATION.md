# Phase 2 preregistration — multi-facet SQL source completion

Status: **FROZEN before implementation.** No Phase 2 result exists at this point.

## Motivation

HC04 has three indexed entities in one SQL function. C0 recalls only the first
and last. Identifier FTS or semantic manual expansion can recall the middle, but
those expansions are not generic. A generic prototype showed:

- the question parses into five facets: work-process, contract, leave,
  timekeeping, holiday;
- SQL-only vector lookup for every facet returns the same source as rank 1;
- the union of top-5 lookup hits for that source contains all three entities.

The detector fires only for HC04 among the frozen C# development and held-out
cases inspected.

## Exact policy

Flag: `ZVEC_RAG_FACET_SOURCE_COMPLETION=1` (default off).

1. Parse an enumerated `which ... records/rows/items/fields/data ...` list into
   3–6 facets, split on commas and the final `and`.
2. If no such list exists, do nothing.
3. Run one vector lookup per facet with limit 5, filtered to indexed
   `FileFormat::Sql` files.
4. Count how many facet routes put each source at rank 1. Select at most one
   source with support >=2; break ties by lower best rank, then path.
5. Union all lookup fragments from that source across all facet routes. Dedupe
   by fragment ID/source range and sort by source start.
6. Accept only if the source union is <=8 KiB and <=8 items. Otherwise no-op.
7. Merge those fragments into the normal fragment pool with all facet query
   group provenance preserved.
8. Selection order for C#:
   facet-source reserve -> existing C1 path reserve when eligible -> C0 fill.
   The selected facet source counts as present for C1.
9. Keep cap 24 KiB/64 items, model, index and ranker unchanged.

No table names, function names, synonyms, or HC04-specific paths are features.

## Interaction scope

Qualification uses:

- Rust: `ZVEC_RAG_ENTITY_CONTINUATION=1` only.
- C#: `ZVEC_RAG_PATH_FACET_RESERVE=1` and
  `ZVEC_RAG_FACET_SOURCE_COMPLETION=1` together.

All three flags enabled simultaneously remains outside this preregistration.

## Gates

- HC04 changes and becomes all-gold with its single exact span.
- The other 15 held-out C# packs are byte-identical to C1.
- No development C# C0/C1 case is lost; D09 and D11 stay all-gold.
- Held-out C# reaches 8/8 all-gold and 8/8 exact.
- Precision is >= C1; mean tokens <=1.10x C1.
- Rust 20 development+held packs are byte-identical to A1.
- All 40 packs have zero integrity/coordinate errors.
- Both new Phase 1 flags off remains 24/24 byte-identical to legacy.
- No source, index payload, model payload, corpus or gold mutation. The known
  `.complete` metadata marker is classified separately.
- Latency is measured; new-flag p95 may not exceed 1.20x C1 on the HC04 lane.
  If p95 is not measured, latency remains explicitly unqualified.

## Stop rules

- Stop on any non-HC04 pack change.
- Stop if HC04 is not all-gold.
- Stop on any C1/A1 regression or integrity error.
- Do not tune after seeing scores; a failure is REJECT for this frozen arm.

## Parent qualification

Build from the reviewed source, then replay the same 40 frozen cases and flag-off
parity. Reuse no scorer output from a previous binary as current evidence.
Preserve raw packs, traces, hashes, and before/after payload snapshots.
