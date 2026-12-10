# Scalar level-2 design: cumulative rotation builder (native)

Status: **design only, not implemented.** Context and measurements are in
`investigation-20261210-embedding-parser-fts-scalar-commit.md` (sections
5, 8, 9, 10). This document describes the current design, the proposed
design, and the impact difference, for an owner decision.

## 1. Verified constraints (from code and on-disk layout)

1. One scalar RocksDB per segment (`scalar.index.<id>.rocksdb`, a single
   `SCALAR_INDEX` persisted block), shared by all forward blocks of the
   segment (Ricons segment 3: `scalar.0.ipc` + `scalar.4.ipc`, one scalar
   DB). Segments rotate at collection level by doc count / buffer size.
2. Read path is a point lookup per term (`Get(cf_terms_, term)` ->
   serialized Roaring bitmap of doc ids), plus `MultiGet` and range scans
   for filter queries. One bitmap per term per segment is the format.
3. All RocksdbContext writes already use `disableWAL=true`. Durability of
   a bulk segment comes from flushes and from the Rust lifecycle (staged
   generation discarded on crash), not from WAL.
4. Range-stat CF (`cf_ranges_`) is written only at seal by
   `generate_statistical_indexes()` scanning `cf_terms_`; the insert path
   never touches it.
5. Scalar fields in our schema: per collection — file_id (u32),
   entity_id (string), fragments add symbol_name, symbol_type, file_name
   (strings) and ancestor_directory_ids (array); files add path_key and
   wildcard relative_path (reversed-term CF); directories add
   parent_directory_id. Array inserts already use one WriteBatch per doc
   plus a doc-keyed length record.
6. Bulk activation signal already exists and is proven by the FTS lane:
   `!options.enable_wal_` at segment create (fresh WAL-free segments are
   append-only, single-writer, discarded whole on crash).

## 2. Current design (mutable Merge + level-1 batching, patch 0012)

Per doc, per scalar field: encode value, then one RocksDB `Merge`
(mutable path) or one buffered entry flushed as a batched Merge at 1024
entries / manager flush / seal (level 1, shipping). The merge operator
(`InvertedRocksdbValueMerger`) stores operands in the memtable; at
memtable flush and at every compaction it deserializes the existing
Roaring bitmap, ORs the operands, and re-serializes.

Costs (subset measurements): insert_scalar is 29% of insert CPU; 98% of
it is the Merge calls themselves (encode is noise). The deferred cost —
merge materialization for hot terms (symbol_type="function" accumulates
operands for ~every doc) — is paid later by background compaction, where
it is invisible to insert spans but steals CPU during the whole run.

## 3. Proposed design: cumulative rotation builder

Activation: same `!enable_wal_` segment-create signal as FTS bulk and
scalar level 1. Only fresh bulk segments; sealed/snapshot/reducer and
incremental (WAL-on) segments keep today's Merge path untouched.

### State (per InvertedColumnIndexer, i.e. per field)

- A **window buffer** of (term, doc_id) pairs since the last rotation:
  term bytes in an arena (`Vec<uint8>` + (offset,len) entries), so memory
  is `sum(term bytes) + 16B/entry`, byte-budgeted (reuse the FTS builder
  budget discipline, 64 MiB) with sorted-run spill to a segment-local
  temp file when the budget is exceeded (k-way merge at flush, as FTS).
- A parallel reversed-term window for fields with a reversed CF
  (store reversed bytes directly; sorting by reversed bytes is what the
  merge wants anyway).
- Array fields: each array value is its own pair in the same window;
  array-length records are doc-keyed (unique keys) and Put directly in
  the flush batch.

### Insert path

`insert()` encodes and appends (term, doc_id) to the window. No RocksDB
call. `insert_null` unchanged (in-memory bitmap).

### Rotation flush (manager flush at block rotation, seal, close — the
existing choke points, hooked in `flush_special_values` as level 1)

1. Sort window pairs by (term, doc_id); k-way merge with any spill runs.
2. Group by term. For each distinct term: `Get` the existing bitmap
   (batch these as `MultiGet`), OR in the window ids (roaring add-many
   after deserialize, or `merge_or` with a serialized array bitmap),
   serialize, and stage a `Put` in one WriteBatch.
3. Same for the reversed CF with reversed terms.
4. One `Write` commits all Puts; `update_max_id` advances; window clears.
   On failure the window is retained and the flush can be retried
   idempotently (OR-ing the same ids again is a no-op).

### Why this is ownership-safe (the section-9 rule)

The builder is the sole writer of the segment's scalar DBs for the
segment's whole life (fresh segment created empty; single writer under
the collection write lock; no deletes pre-seal in bulk mode). Every Put
writes `existing ∪ window` — a superset of whatever a previous rotation
Put for that key — so overwrite can never lose earlier docs. This is
rule 2 (cumulative) from the investigation, with the cumulation done
against DB state at flush time instead of retaining all bitmaps in RAM:
RAM is bounded by one rotation window, not by the segment.

### Reopen semantics

- Clean close: `close()` flushes (manager flush) -> all windows landed.
- Crash mid-build: staged generation is discarded by the Rust lifecycle.
- Reopen of an unsealed bulk segment in-session (trailing empty segment
  after optimize rotation): builder starts empty, DB already holds
  cumulative bitmaps; new inserts append fresh windows. No adoption
  machinery needed (contrast FTS, which must adopt spill runs because
  its final layout is written only at seal).
- Orphan spill files from a crashed attempt die with the staged dir.

### Reads during build

None by construction (fresh build runs under the store write lock; the
segment is not queryable until sealed/published) — same assumption the
FTS bulk lane already relies on. Defensive option if ever needed:
flush window on first search entry.

## 4. Alternatives considered

| Option | Verdict |
|---|---|
| Segment-lifetime builder, Put once at seal (+ spill adoption like FTS) | Rejected: adoption complexity to solve a problem the rotation flush doesn't have; RAM/disk heavier. |
| Per-block keyspace (`term‖block`) | Rejected: read-path change + format compat for existing segments; largest blast radius. |
| Stay at level 1 (shipped) | Baseline. Zero new risk; merge materialization cost remains in background compaction. |
| Cumulative rotation builder (this proposal) | Recommended if implemented: bounded RAM, no adoption, reader untouched. |

## 5. Impact: current (level 1) vs proposed (level 2)

| Dimension | Level 1 (current) | Level 2 (proposed) |
|---|---|---|
| Insert CPU | Per-posting Merge call + memtable operand insert (measured 1.02 s subset) | Per-posting arena append (cheap); per-distinct-term Get/OR/Put per rotation. Hot terms: O(docs) merges -> O(1) per rotation. High-cardinality: similar op count, Put < Merge. |
| Background compaction CPU | Repeated deserialize/OR/serialize per hot term at every flush/compaction — deferred, invisible, steals run CPU | Plain KV compaction; final bitmaps written once per touching rotation. **Main expected win.** |
| Write bytes | Each posting once + compaction rewrites operands into bitmaps | Hot terms rewritten per rotation (~2x average amplification on those keys); cold terms once. |
| RAM | 1024-entry buffers (trivial) | One rotation window, byte-budgeted with spill (≤ ~64 MiB + spill files) |
| Latency | Smooth per-op | Rotation tail: distinct-term MultiGet+OR+Put batch per 64 MiB block — amortized, bounded |
| Query/read path | — | **Unchanged** (same CFs, same serialized bitmaps) |
| Format/compat | — | **Unchanged**; mixed Put-then-Merge on reopened segments is semantically fine (OR is commutative) |
| Complexity/risk | Shipped | ~300-400 lines C++ in column indexer(s) + flush protocol; risk concentrated in flush correctness (idempotent retry), spill path, array_len/reversed corners |

Expected magnitude (to be verified before adopting): scalar insert wall
maybe -30-50% vs level 1 on subset; the larger and less visible win is
removing merge materialization from background compaction during long
builds, which subset wall-clock may only partially show. Gate: implement
behind the existing activation signal, measure subset timeline
(insert_scalar + total duration) and Ricons e2e; keep level 1 as the
fallback if gains are noise-level, exactly as the tokenizer experiments
were dropped.

## 6. Rollout sketch (if approved)

1. Patch 0013 in the profile tree: window buffers in
   `InvertedColumnIndexer` (plain + reversed + array pairs + len puts),
   sort/merge/spill helpers local to the inverted column code (no shared
   framework with FTS), flush protocol at the existing choke points.
2. Focused correctness: engine_storage, index_corruption_recovery,
   noop_fast_path suites; schema-change/snapshot and optimize/reducer
   paths exercised by existing tests (builder off there); reopen tests
   mirroring the FTS bulk ones.
3. Subset timeline comparison (insert_scalar wall, seal time, total),
   then Ricons e2e. Adopt only on measured gain.
4. No Rust changes; no format changes; no new flags.
