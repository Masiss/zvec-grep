# Fresh-build allocations across the Rust/C++ boundary

**Date:** 2026-12-10 · **Source:** `.local/native/zvec-native-profile` (patched
tree behind `dist/native/linux-x86_64`, pin `8f6d600` + patches 0001–0008)
**Measurements:** `~/.cache/zvec-grep/co-resident-20261210/` (HIS_EMR solo pass,
13,912 files, 384,433 entities, 452,627 fragments)

Rust measurements said *where* the time and memory go (`index_commit` 73% of a
fresh pass; 2,250 MiB anonymous heap of which ~1.5 GiB retained-free). This note
traces what each row is copied into on the way, which copies are removable, and
which structures outlive their need. Line references are to the patched tree.

## One row's journey in a fresh build

```text
Rust pipeline            Entity + IndexedFragment (f32 vector, texts)
  │  Entities::prepare   encode_doc            → zvec-rust Doc          copy 1 (Rust)
  │  Fragments::prepare  fragment_doc + text   → zvec-rust Doc          copy 1 (Rust)
  │                      fp16 encode, hex decode fingerprint
  ▼  C API upsert
C++ Doc                  binding-layer construction                     copy 2
  │  SegmentImpl::internal_insert
  ├─ id_map_->upsert(pk, doc_id)               RocksDB-backed map
  ├─ memory_store_->insert(doc)                cache_.emplace_back      copy 3
  │     cache fills at max_buffer/100 (640 KiB at default 64 MiB)
  │     → Arrow builders copy strings/binary                          copy 4
  │     → RecordBatch retained in batches_                             copy 4 lives on
  ├─ invert_indexers_->insert(doc)             scalar indexes
  ├─ fts_indexer_->insert(doc)                 tokenizes text AGAIN in C++
  └─ memory vector indexer insert              Proxima provider copy    copy 5
Segment flush (every 64 MiB of forward bytes, `ready_for_dump_block`)
  WAL flush → forward flush → invert flush → FTS flush → vector flush
  → id_map flush → finish_memory_components (swap store, new mem block)
  → version update → WAL removed
Forward flush detail (`flush_batch_snapshot`):
  batches merged to 4096 rows (Table::FromRecordBatches +
  CombineChunksToBatch)                                             copy 6
  → ChunkedFileWriter: Arrow IPC (mmap mode) or Parquet             copy 7
Finalize (seal + optimize rotation, `segment_helper.cc`)
  forward blocks re-scanned and rewritten merged
  vector index: first indexer file copied + rest merged (FLAT/HNSW)
  FTS: FtsRocksdbReducer copies all postings into a new RocksDB,
       written BitPacked (mutable layout $TF/$MAX_TF/$DOC_LEN discarded)
  scalar indexes rebuilt from the forward scan (research reuse path
  exists behind ZVEC_RESEARCH_SCALAR_REUSE, off by default)
```

A fragment's vector alone exists as: Rust `f32` (1 KiB) → fp16 bytes in Rust Doc
(512 B) → C++ Doc binary (512 B) → forward-cache Doc copy (512 B) → Arrow batch
(512 B) → Proxima memory index (512 B) → IPC file → merged index file. Not all
at once, but the pipeline queue, the two Doc layers and the Arrow batch overlap
for the full flush window.

## Allocated and copied many times

| Copy | Where | Why |
|---|---|---|
| Rust Doc encode | `Entities::prepare`, `Fragments::prepare` (`storage/`) | every entity/fragment, incl. a **second** `serde_json::to_value` of the same metadata inside `Fragments::prepare`'s owner map |
| Per-file hash maps | `Fragments::prepare` rebuilds `owners` and `fragments` maps **per file per chunk** | same entities re-hashed repeatedly within one file's chunks |
| C++ Doc + cache copy | binding upsert, then `cache_.emplace_back(doc)` | `insert` takes `const Doc&` and copies; bulk path could move |
| Arrow builder copy | `append_doc_to_builder` at 640 KiB cache flushes | strings and binary copied out of cached Docs |
| Batch merge copy | `flush_batch_snapshot` → `CombineChunksToBatch` to 4096 rows | IPC writer accepts successive batches; merging is pure copy |
| IPC/Parquet serialize | `ChunkedFileWriter::write` | necessary write, but a further full copy of every batch |
| FTS re-tokenization | `FTSColumnIndexer` insert, per doc | Rust produced FTS-ready text; C++ tokenizes again, then one cross-CF `WriteBatch` per doc plus stat-CF puts |
| Vector index insert | memory vector indexer (`SegmentImpl::internal_insert`) | Proxima provider copies fp16 bytes at insert time |
| Seal/optimize re-copies | `segment_helper.cc` Reduce* | forward rewrite, FTS postings RocksDB→RocksDB copy, first vector indexer file `CopyFile`d as merge base |

## Buffers that could be reused

1. **Arrow builders in `MemForwardStore`** are created fresh per cache flush
   (`create_builder()` per 640 KiB). Builders support reset/reuse; the schema
   field builders are the allocation-heavy part. Small win, easy.
2. **`flush_batch_snapshot` merge**: write pending batches directly to the IPC
   writer instead of combining to 4096 rows. Removes copy 6 entirely.
3. **Rust `Fragments::prepare`**: hoist the owners/fragments maps and the
   metadata JSON encode out of the per-chunk call (they depend only on the
   file's entities, not the entry chunk), and share the metadata encoding with
   `Entities::prepare` instead of doing it twice.
4. **Doc accumulator coalescing** (done in this change series): one
   `bulk_ingest_files` call now writes 1024-row slices across files instead of
   per file, removing most upsert-call overhead on the Rust side. The C++
   per-doc insert cost itself is unchanged.

## Structures that live longer than needed

- **`MemForwardStore::batches_`** are retained in RAM until the segment flush
  rotation, *including after they have been written to the IPC file*
  (`flushed_batches_` tracks progress; nothing drops them). Bounded by the
  64 MiB buffer per collection-segment, so this is tens of MiB per collection,
  not the gigabytes in `/proc` — but in a fresh build the staged generation is
  never queried, so retention there is pure cost. A bulk-mode store could drop
  flushed batches.
- **FTS mutable layout**: insert-time side CFs (`$TF`, `$MAX_TF`, `$DOC_LEN`)
  exist only until dump converts postings to BitPacked. The reducer already
  writes the final layout directly; the mutable phase is the expensive one.
- **Insert-time vector index**: vectors live in the Proxima memory provider
  from insert until flush/merge. Necessary for the final index, but it means
  vector bytes are resident three times over during ingest (forward batch,
  memory index, Rust queue).
- **WAL** is removed at every segment flush and recreated; in fresh builds it
  is already skippable per collection (`enable_wal` in the Rust open options,
  from the 4B work) — worth confirming it is off for every collection in the
  fresh path, since flush cycles are frequent.

## Rust vs C++ allocation attribution

`/proc` cannot split the anonymous heap by language — both allocate through
glibc. What can be said from `process.mappings` + `mallinfo2` on HIS_EMR
(ingest end): anonymous 2,250 MiB (live ≈656 MiB then, peak live 1,252 MiB;
retained-free peak 2,058 MiB), `native_index` file mappings 171 MiB, model
table mmap 124 MiB, code 27 MiB.

By construction: Rust owns the pipeline's prepared commits (entities, fragment
entries, f32 vectors, FTS texts), the zvec-rust `Doc` buffers, and embedding
results in flight. C++ owns the forward cache Docs and Arrow batches, RocksDB
memtables (FTS, id_map), Proxima index memory, and IPC writer buffers. The
retained-free mass is allocator-level — every thread's arena (tokio workers,
compute pool, rayon) keeps its own free lists — which is why `MALLOC_ARENA_MAX=2`
cuts peak retained-free by ~35% across three runs without changing live bytes.

## Reducible temporary representations in fresh build, ranked

1. **Segment flush cycle every 64 MiB** (`DEFAULT_MAX_BUFFER_SIZE`, per
   collection): each rotation runs six component flushes + version update.
   HIS_EMR's fragments collection alone crosses this dozens of times. Raising
   `max_buffer_size` for bulk ingestion trades bounded RAM (64→256 MiB per
   collection) for far fewer flush cycles. The knob exists on
   `CollectionOptions`; the Rust binding does not expose it yet.
2. **Batch merge copy in forward flush** (above): write batches directly.
3. **Drop flushed batches in bulk mode** (above).
4. **Rust double metadata encode + per-chunk hash maps** in
   `Fragments::prepare` (above). Pure Rust, no native rebuild.
5. **FTS double write**: mutable RocksDB at insert, BitPacked copy at seal.
   A bulk-only insert layout matching the reducer's output would remove one
   full copy of all postings; largest win, largest C++ change.
6. **Scalar index rebuild at optimize** already has a research reuse path
   (`ZVEC_RESEARCH_SCALAR_REUSE`, off by default); evaluating it on the fresh
   path is a measurement, not new code.

Items 1–3 need a native rebuild to validate; 4 is Rust-only. The commit-stage
time they explain is the 73% `index_commit` share measured on HIS_EMR — most of
which is this flush cycle and per-doc C++ insert work, not the write calls
themselves.
