# Consultation — how should the query pipeline be arranged, given what we measured?

You have reviewed this pipeline twice today. This note is narrower: **structure**, not direction.
We are implementing one mechanism (`ZVEC_RAG_MEMBER_COMPLETE`) and want the plumbing to be right
before it is measured, because the cost of putting it in the wrong place is a wasted 240-case run.

## The pipeline as it exists (query path only)

`rust/crates/zg-engine/src/pipelines/indexed_search/`

1. `pipeline.rs` — recall (FTS + vector), fusion, then per-candidate loading.
2. Load step replaces a candidate with **the whole entity** it belongs to (`loaded` rows carry
   `entity_range`), so a 34 KB C# class arrives in one piece.
3. `context.rs::context_item_target` — for each loaded candidate, produce a **delivery target**: if
   the fragment covers the entity, deliver the entity; else deliver the fragment's byte slice
   (`content_range`). This is where a 1.8 KB window comes from a 34 KB class.
4. Ranking and **selection** (`selection.rs`) run in passes over the same candidate set — the trace
   shows `context_group_items` rows for offered windows, then `context_selected` rows, then the pack.
   `fragment_recovery.rs` has `A0`/`Final` handling and a `targeted` submodule.
5. Overlay (`direct_file.rs`) can read a file directly and add ranges outside the normal pool.
6. Writer emits the pack under **24 KiB / 64 items**, with overlap clipping against accepted ranges.

Traces (`rag_stage_trace_v1` + the JSONL dump) let us attribute every gold byte to: delivered,
offered-but-dropped, loaded-but-unwindowed, never-loaded.

## What we measured, so you can weigh structure

- 240-case set: delivered 161 751 B of 212 667; selector band 22 582; slice band 14 447;
  recall band 13 887 (8 098 file hit / 5 789 file absent / 513 index gaps).
- The slice band is **99,96 %** inside already-loaded entities, in regions no window covers; 63 % of
  it is within 2 KB of the nearest window; 70 % is in two 34–41 KB classes.
- 0 of 22 000 recall-band bytes have a lexical handle in the question (no basename, no identifier
  from the gold span), so name-driven lookups cannot fire; median question↔span token overlap is 11 %.
- Packs are effectively full (median 3 B free), so any byte added must evict something.
- Budget: query peak RSS 534 MiB, 0.87 s per query; cap for the product is 800 MB, CPU only.
- A cross-encoder over 60 candidates cost 13,5 ms/pair (116 MiB) and did **not** beat RRF.

## The new mechanism, as implemented

`context.rs`, inside `context_item_target`: after the fragment's byte range is parsed, extend it
outward **inside the same entity**, forward first, by at most 2 048 B, snapping to UTF-8 boundaries.
Flag `ZVEC_RAG_MEMBER_COMPLETE`, off by default. Downstream stages are untouched.

## Questions

1. **Is `context_item_target` the right seam?** The alternative is a post-selection expansion that
   only spends budget left over. The trade-off: pre-selection expansion competes for the 24 KiB and
   can evict better items; post-selection expansion is a no-op in practice because the pack is full.
   Which do you pick, and what is the argument you would accept as evidence either way?
2. **Three passes over the same candidate set** (`group_items` → `selected` → `writer`, plus
   `A0`/`Final` in `fragment_recovery`): is this structure earning its cost, or is it duplicated
   work that can be collapsed without changing output? If it can be collapsed, what invariant would
   you use to prove the output is byte-identical before and after?
3. **Where should overlap clipping happen** so we stop spending bytes twice? Today it happens at
   acceptance time; the trace shows 73 items in / 85 out on a recent arm, with 31 825 rows
   re-ordered and 0 substantively changed.
4. **Overlay**: reading a file directly can reach bytes the pool never had. Should it run before
   selection (so its bytes compete normally) or after (as an admitted top-up)? What breaks in each
   case for the `G_lost` guard?
5. **What should we instrument first** so that this run and the next one are comparable? We have
   per-item fate (`visits`, `fate`, `reason`), per-case packs, and stage dumps. Name the one field
   you would add and why it decides the next experiment.

Answer decision-first, under 700 words, no restating our numbers back to us. Read code only where it
changes the answer. Read-only: no edits, no builds, no retrieval.
