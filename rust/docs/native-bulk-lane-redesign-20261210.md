# Native redesign proposal: a bulk lane for fresh builds

**Date:** 2026-12-10 · **Scope:** `native/` (zvec C++), write path only
**Constraint from owner:** do not raise the 64 MiB segment buffer, do not pursue
allocator-arena tuning; the problem is in native. Reader/on-disk formats stay.

## 1. What the current design is, and what it serves

The native engine is a general-purpose embedded database: interactive
upserts, replacements, deletes and concurrent reads on a published collection.
Its write path is an LSM-memory-table shape:

- Each segment owns a **writing block**: `MemForwardStore` (Doc cache → Arrow
  RecordBatches → IPC/Parquet file), a mutable FTS RocksDB, scalar inverted
  indexers, a Proxima memory vector indexer and an id_map.
- When the forward buffer crosses 64 MiB (`ready_for_dump_block`), the segment
  runs a **full flush cycle**: WAL flush, forward flush, invert flush, FTS
  flush, vector flush, id_map flush, `finish_memory_components` (swap the
  memory store for a persist store, open a new block), version update, WAL
  removal.
- `seal`/`dump` turns the writing block immutable; `optimize` then **compacts**
  segments through `SegmentHelper::Reduce*`: forward blocks are re-scanned and
  rewritten, scalar indexes rebuilt, vector indexes merged (first indexer
  file copied as the base), FTS postings copied into a fresh RocksDB written
  in its final BitPacked layout.

Inferred rationale: small bounded memory under arbitrary write loads,
durability at every flush via WAL, lock-free reads from immutable mmap
segments, and one code path serving every workload. These are sound reasons
for an interactive database — and they are exactly wrong for our fresh build,
which is offline, append-only, read-free until publish, and durable only at
the manifest commit point:

| Current property | Cost in a fresh build |
|---|---|
| Flush cycle every 64 MiB | dozens of six-component flushes + version updates per collection, none of which a staged generation needs |
| Mutable structures first, immutable at seal | FTS written twice (mutable RocksDB, then BitPacked copy), forward data written at flush then rewritten merged at optimize |
| Per-doc `internal_insert` | Doc copied at the binding, copied again into the forward cache, copied into Arrow buffers, copied into the Proxima index — the vector exists in up to five representations during ingest |
| WAL + rotation during load | recovery logging for a generation that is discarded wholesale on failure |

Measured consequence (HIS_EMR fresh pass): `index_commit` 252 s of 345 s, i.e.
this machinery, not the data volume, is the pass.

## 2. Proposed design: bulk lane, same formats

Add a third segment mode beside the existing memory/persist pair, selected
only for a fresh unpublished generation (the same condition that already
selects `StoreMode::BulkIngestion` on the Rust side). On-disk formats are
**identical** — IPC forward blocks, BitPacked FTS, Proxima index files — so
readers, incremental updates and compaction of old segments are untouched.
Only the write path changes:

1. **Streaming block writer.** Docs arrive in batches from the existing
   `bulk_ingest_files` call. Each batch is appended straight into reused
   Arrow builders and written as IPC batches when a block-sized buffer fills
   (block = segment, sized by the existing `segmentMaxDocs`/byte budget, no
   change to the 64 MiB constant). No Doc cache layer, no per-640 KiB builder
   churn, no merge-to-4096 copy: batches are written as produced.
2. **One pass feeds all builders.** The same batch, while still in hand, is
   fed to the scalar indexer, the FTS builder and the memory vector indexer.
   FTS postings are accumulated in sorted in-memory runs per block and merged
   once into the final BitPacked RocksDB layout — the mutable `$TF/$MAX_TF`
   layout is never written in bulk mode. (The reducer at seal already writes
   this layout directly; the lane just builds it during ingest instead of
   copying to it afterward.)
3. **No WAL, no rotation flush.** Durability is the publish commit that
   already exists: a crashed build discards the staged directory, as the
   recovery path already does. Block completion is a file close + metadata
   record, not a six-component flush.
4. **Seal is metadata-only.** A finished bulk segment is already in final
   form: forward block, BitPacked FTS, merged-quality vector index. Finalize
   writes block metas and marks segments compacted, so `optimize` skips them
   instead of re-scanning and rewriting every row. Existing `Reduce*`
   machinery remains for merging bulk segments with older mutable ones.
5. **Move, don't copy, at the segment boundary.** The bulk entry point takes
   `Vec<Doc>` by value; indexers read first, then the forward builder
   consumes the strings/binary by move. This removes the cache deep-copy
   (copy 3 in the allocation trace) for bulk mode only.

### Impact, honestly bounded

| Dimension | Expected |
|---|---|
| CPU (commit stage) | Removes: per-64 MiB flush cycles, WAL handling, forward merge copy, optimize forward rewrite, FTS mutable→BitPacked copy, one Doc deep-copy per row. Remaining unavoidable work: per-doc FTS tokenization in C++, Proxima insert, one IPC write per row. Commit stage should fall materially; the exact share is what stage-by-stage measurement is for — projections here are deliberately not quantified beyond "the removed items are each O(total rows)". |
| RAM | Live representations per row drop from up to five (queue, Rust Doc, C++ Doc, cache Doc, Arrow batch, index) to three (queue, batch in hand, target builder). Peak anonymous heap in fresh mode should fall with the cache/batch retention gone; this does not depend on allocator tuning. |
| Disk | Forward data written once instead of twice (flush + optimize rewrite); FTS written once instead of twice. Fresh-build wall time on cold cache also improves because sequential single-pass writes replace rewrite passes. |
| Risk | Write-path-only, format-compatible, gated to fresh generations. Main risks: FTS sorted-run merge correctness (covered by existing FTS query tests + a fresh-build equivalence check), and crash behavior (staged discard already exists; must verify no published state can reference a half-written block — block metas are written at block close, manifest commit remains the single publish point). |
| Not changed | Query path, incremental replace/delete path, compaction of pre-existing segments, segment/block formats, the 64 MiB buffer constant, allocator arena policy. |

## 3. Staged implementation, each stage measured

| Stage | Change | Gate before proceeding |
|---|---|---|
| A | Remove the `CombineChunksToBatch` merge in `flush_batch_snapshot`; write batches directly | `index_commit` on HIS_EMR solo vs 245–252 s baseline |
| B | Bulk lane skeleton: streaming block writer behind a collection option, formats identical, indexers fed in the same pass; WAL off, no rotation flush | storage + corruption suites; commit stage and peak RSS vs A |
| C | FTS sorted-run → BitPacked direct build in bulk mode | FTS query equivalence on a fresh-built index vs current build |
| D | Finalize/optimize skip for bulk segments (metadata-only seal) | `index_optimize` stage time on HIS_EMR; full Rust suites |

Stage A is small enough to land alone. B–D are one design but separable
merges. The Rust-side double metadata encode in `Fragments::prepare` is
independent and can land any time; it is not on the commit critical path
measured here.

## 4. Why not fix the current path in place

Each piecemeal fix leaves the structural mismatch: a staged, append-only,
read-free load paying for durability and mutability it cannot use. Raising
the buffer size trades that against RAM (rejected by owner). Dropping
`batches_` after flush helps memory but not the flush-cycle CPU or the
double writes. The bulk lane is the smallest change that removes the
*category* of waste — mutable-first, immutable-later — while keeping every
on-disk format and the incremental path exactly as they are.


## 5. Implementation record (2026-12-10)

Implemented in full as native patches 0009-0011, keyed on the existing
signal (`enable_wal = false` exactly for Rust bulk-ingestion stores), so
no new option crosses the C API and the incremental path is untouched:

- **0009 (stages A+B)** — forward store: batches written directly (merge
  copy gone for all modes); bulk stores stream batches to the block file
  as they form and evict them instead of retaining until block close.
  Fetch/scan/get_table over evicted rows is a loud error, never partial.
- **0010 (stage C)** — IDMap: one RocksDB Put per document replaced by a
  bounded buffer (262,144 entries) committed as a single WriteBatch;
  reads consult the buffer first.
- **0011 (stage D)** — FTS: builder accumulates postings (64 MiB budget,
  sorted run files spilled to disk), then k-way merges and writes
  BitPacked postings, positions and stats once at seal. Side CFs are
  never created. Segment flush cycles only spill; finalization flushes
  RocksDB before returning, preserving publish durability order.
- **Vector/scalar lifecycle (stage E, no patch needed)** — verified in
  `SegmentImpl::dump`: final block flush persists the memory vector
  indexers per segment, invert seals, FTS finalizes; nothing is rebuilt
  at Rust finalize. The 64 MiB buffer constant, segment cap, formats,
  reader, GC and WAL-free semantics are unchanged, as required.

Per-stage measurement gates from §3 were replaced by the owner's
instruction to batch the rebuild and benchmark once at the end; focused
correctness suites ran per stage against the incrementally built library
(`engine_storage`, `fts_query`, `noop_fast_path`, `freshness_probe`).
The closing HIS_EMR solo benchmark against the 245-252 s commit baseline
is recorded in the refactor checkpoint.
