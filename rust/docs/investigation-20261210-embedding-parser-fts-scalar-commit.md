# Investigation record: embedding, parser, FTS, scalar, commit lifecycle

Date: 2026-12-10. Scope: diagnosis only; nothing below is implemented yet.
Evidence: code reads with file:line, microbenchmarks, a native-timeline
subset run (Esign_NET8, 677 files / 55,920 entities), an ERROR-tree probe
over 3,000 Ricons .cs files, and end-to-end HIS_EMR/Ricons runs.

## 1. Embedding flow (how it works today)

1. **Prepare** (tokio workers): read file -> extract (tree-sitter parse +
   walk) -> fragments. Each fragment gets `embedding_content` and an
   `embedding_fingerprint` (computed when the model reports a stable
   identity; model2vec always does, `model.rs:185`).
2. **Admission** (`RunState` in `pipelines/indexing/pipeline.rs`): files are
   grouped into batches bounded by Budget (rows/bytes) and by the model's
   `max_batch_size` fragments. `flush_batch` submits the batch as one
   embedding future; `drain_one_if_full` bounds in-flight futures to the
   scheduler's current concurrency.
3. **Dedup** (`plan_embedding_dedup`, pipeline.rs:2285): within one batch,
   fragments with identical content are embedded once. Key is the verified
   fingerprint when present, otherwise a same-pass SHA-256 of a JSON
   serialization of the content (serde path; not taken by model2vec, whose
   fingerprint is always computed in prepare).
4. **Admission again**: `embed_with_retry` acquires an `EmbeddingScheduler`
   permit (adaptive AIMD, pipeline.rs:2837+), then `ModelRuntimeLease`
   acquires a manager semaphore permit. Two independent limiters with the
   same configured value (default 2) gate the same work.
5. **Compute** (`ModelComputeRuntime`, models/runtime/compute.rs): the whole
   batch is one `run()` closure on the shared rayon pool (12 threads).
   `embed_model2vec_texts` par-iters per text: tokenize -> f64 mean-pool ->
   normalize -> narrow to f32. Inside `Model2VecEmbeddingModel::embed`,
   texts are copied with `into_owned()` when no prefix applies
   (model.rs:243) — required by the closure's `'static` bound.
6. **Split + commit**: `split_embedding` assigns vectors back (cloning the
   vector per duplicate fragment) on the driver thread; `apply_outcome`
   records `index_embedding` timing for the whole span (dedup planning +
   permit waits + pool queue + compute + split), count = files in batch.

### Where embedding time actually goes in production

Microbenchmark (12k real fragments, pool=8): tokenize ~6 us/text (HIS) /
3.8 us/text (Ricons), fused ~12-16 us/text. At that rate 1.27M Ricons
fragments are ~15-20 s of wall time on a dedicated pool. The production
aggregate is 385.1 s (Ricons run). The difference is **not compute**:

- the recorded duration includes scheduler-permit waits, pool queueing,
  dedup planning and split cloning on the driver thread;
- prepare (20 tokio workers), native commit and the compute pool all
  oversubscribe 20 cores at once, inflating elapsed times of everything;
- batches are one file to a few hundred fragments, so per-call overheads
  (fork/join, lease acquire, progress reporting) are amortized over far
  fewer texts than in the 12k-text microbenchmark.

Clone inventory per fragment text on the model2vec path:
prepare materialization (owned, necessary) -> dedup `contents.push(clone)`
(pipeline.rs:2324) -> `dedup.contents.clone()` whole-batch clone
(pipeline.rs:2413, redundant) -> `into_owned()` in embed (model.rs:243,
forced by `'static`). Plus per-duplicate vector clones in split and
model/fingerprint String clones for dedup keys.

## 2. Parser (extraction/code.rs): two confirmed bugs

### Bug A: nested/local functions never become entities

`local_function_statement` is in the C# adapter's `entity_types`
(adapter.rs:62) and classified `Function`, but `walk_code_node`
(code.rs:241) only recurses into scopes and into non-entities. A method
(entity, non-scope) is a leaf: its body is never walked, so local
functions inside it are unreachable. Same shape for Python nested defs
(the `wrapper` inside `deco`) and JS nested declarations. Verified
empirically: on a probe workspace, `ComputeHash`/`Normalize` (local
functions) and Python `wrapper` produce no symbol; queries return the
enclosing function instead. No test covers local functions.
`resolve_entities` does not compensate (returns `[node]` for methods).

### Bug B: ERROR trees are extracted silently

`extract_code` never checks `tree.root_node().has_error()` (contrast
`outline.rs:107`, which retries TSX). Consequences measured on probes:
C#14 extension blocks on grammar 0.23.5 yield a fabricated symbol named
`extension`; syntactically broken files yield partial/garbage entities
instead of the text-chunking fallback every other failure path takes.
Prevalence probe (tree-sitter-c-sharp 0.23.5 over 3,000 Ricons .cs
files): 7 files (0.23%) have ERROR trees.

### Walk cost structure (58.8 s on Ricons vs parse 54.3 s)

- `named_children` (adapter.rs:459) allocates a `Vec<Node>` per visited node.
- Breadcrumb is a `Vec<String>` deep-cloned per scope and per entity.
- `extract_name` / `extract_signature` / `extract_doc` re-traverse subtrees
  and allocate Strings per entity (1.14M entities on Ricons).

Other parsers checked briefly: `outline.rs` script-block path handles
TS/TSX errors explicitly; markdown/text extractors are simple line-based
code with no tree to misread. Native SQL query parsing was not audited.

## 3. Commit lifecycle (pipeline): a real accounting bug

`CommitSink::flush` (pipeline.rs:1462+) **never calls
`budget.drain_commits()` after a successful non-empty flush**. The only
production call site is the empty-queue early return. `admit_commit` runs
on every `submit`, so `queued_files/rows/bytes` only grow: after the
first queue fill, `commit_needs_flush_before` is permanently true and
every subsequent submit flushes first and then (via `commit_fills_queue`)
flushes again immediately — **batching degenerates to one native batch
per file for the rest of the run**. This also matches the historical
native-commit count variance noted in `ricons-measurement-20261210.md`
(2042-2975 for identical work). The empty-queue drain at window/pass-end
resets counters too late to matter.

Related lifecycle facts:

- Flush is synchronous on the driver loop: while native writes run,
  admission of new prepare/embedding work stalls (stages are coupled
  through the single `RunState` loop, not independent queues).
- Timing counts are files, not work units: `index_commit=254.8s/26150`
  reads as per-file cost while elapsed covers batched flushes; the
  `documents` detail field counts an estimate including file/directory
  rows (directory rows counted as an upper bound from path components).
- Publish order is sound: commits flush -> storage close (seal) ->
  freshness sidecar (generation-keyed, `write_if_settled`) -> manifest.
  A crash between sidecar and manifest degrades to a full freshness
  scan, not corruption. Cancellation is checked after close, before
  publication.

### Vector reuse is O(F x R) worst-case

`reuse_existing_vectors` (pipeline.rs:1946): for each fragment it scans
all rows of the file (`row_ids` find_map with a HashMap get per
candidate) until a fingerprint match; when a file changed, the common
case is a full scan per fragment. It also `hex::decode`s the fingerprint
per fragment. An index by input fingerprint built once per
(file, model) makes it O(F+R). Fresh builds are unaffected (no rows).

## 4. FTS: insert cost is tokenization; seal cost is the merge

Config: single `text` field on fragments, tokenizer `jieba`, filter
`lowercase` (domain/index.rs:262); indexed text is `index_text(fts_text)`
(NULs swapped to spaces, fragments/mod.rs:1137).

Insert-path breakdown (native timeline + env-gated counters, subset run,
60,668 fragment docs, insert CPU 2.33 s of which):

| Part | ms | Share |
|---|---|---|
| jieba tokenize (`process`) | 1,527 | 66% |
| Builder accumulate (per-doc hashmap + positions) | 553 | 24% |
| Spill writes | 238 | 10% |
| **`bulk_finish` at seal (one segment)** | **2,029** | — |

`bulk_finish` (k-way merge of spill runs + BitPacked encode + positions
puts + stats + RocksDB flush) costs ~2.0 s per 60k docs on the subset;
extrapolated to Ricons scale (1.27M fragments over ~8 segments) this is
~35-45 s — the bulk of the 59.9 s forced-seal step. Note the finish also
re-reads every spill byte written during insert.

Query path: a CLI `--fts` call measures 4.6 s wall of which index open
(`--status`) is 3.4 s; execution itself is ~1.2 s warm across 8 segments.
Open cost dominates per-invocation CLI latency (server mode amortizes it).

## 5. Scalar (inverted) indexes: cost is per-field RocksDB Merge calls

Indexed scalar fields: fragments — file_id, entity_id, symbol_name,
symbol_type, file_name, ancestor_directory_ids; entities — file_id,
entity_id; files — file_id, path_key, relative_path (wildcard/reversed);
directories — directory_id, parent_directory_id (adapter list in
storage/{fragments,entities,files,directories}/mod.rs schemas).

Insert path (inverted_column_indexer_write.cc): non-array string fields
do one `db_->Merge` per field per doc (plus a second Merge for reversed
wildcard fields); array fields use one WriteBatch per doc. Measured on
the subset (string path): encode 12 ms vs Merge writes 682 ms — **98% of
scalar insert cost is RocksDB Merge/Write calls**, encoding is noise.
Aggregated over the subset, scalar = 29% of insert CPU (1.33 s), behind
FTS (51%) and ahead of forward (11%) and vector (5%).

A batched API already exists (`insert_batch`, one WriteBatch for many
docs) but the segment insert path never calls it; bulk mode could
accumulate (value, id) pairs per field and flush via `insert_batch`,
mirroring the FTS builder pattern. Flush-side cost of scalar indexers is
negligible (0.06 s on the subset timeline).

## 6. Candidate fix directions (recorded, not implemented)

Ordered by value/risk; none of this was changed by the investigation.

1. **Commit budget drain** (one line in `CommitSink::flush` after a
   successful `commit_bulk_files`): restores real batching for the whole
   run. Also fix the two timing counts to count flushes/texts instead of
   files, and rename `documents` to the row estimate it is.
2. **Parser walk reachability**: descend into non-scope entity bodies to
   find nested entities (breadcrumb extended by the parent entity name);
   add tests for C# local functions and Python nested defs.
3. **Parser ERROR fallback**: `has_error()` -> existing text fallback,
   plus a profile counter so prevalence is visible per run (0.23%
   measured on Ricons C#).
4. **Embedding clones**: drop the redundant `dedup.contents.clone()`;
   replace the SamePass JSON-serialization key with a direct content
   hash. Keep the single `into_owned` forced by the pool's `'static`
   bound, or revisit that bound separately.
5. **Vector reuse index**: build fingerprint->row map once per
   (file, model); cache the hex decode.
6. **FTS insert**: jieba tokenization is 2/3 of FTS insert cost; options
   are a faster C++ tokenizer path for ASCII-dominant text (reuse the
   same eligibility discipline as the Rust fast path) and avoiding the
   per-doc `unordered_map` in the builder by sorting token spans.
   Seal cost: the finish merge re-reads all spill bytes; larger spill
   budget trades RAM for less re-read, or write final postings
   incrementally per run when runs are term-disjoint (they are not).
7. **Scalar insert**: bulk-accumulate per field and flush through the
   existing `insert_batch` at block rotation, like the FTS builder.
8. **Stage decoupling**: move commit flushing off the driver loop behind
   the existing bounded queue (Budget stays the backpressure), so
   prepare admission does not stall during native writes; this also
   makes per-stage timings mean compute rather than waiting.
9. **AST walk allocations** (perf, separate from bug 2): cursor
   iteration without per-node Vec, O(1) breadcrumb clones via a
   persistent chain/interned names.

Deferred by owner: forced-seal cost (item 6 partially covers it).
