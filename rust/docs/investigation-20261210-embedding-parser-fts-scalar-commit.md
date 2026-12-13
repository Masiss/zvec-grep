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

## 7. Deep dive: FTS and scalar internals

### FTS tokenizer (native pipeline)

Schema: `text` field, tokenizer `jieba`, filters `["lowercase"]`
(`domain/index.rs:262`; dictionary dir passed as extra param). The C++
pipeline's default cut mode is **search** (cppjieba QuerySegment):
dictionary-trie matching plus HMM segmentation of unknown runs, emitting
long words *and* overlapping sub-words. For code text this means:

- many small unknown runs (identifiers with underscores/digits) each pay
  an HMM Viterbi pass;
- token counts inflate vs mix mode (sub-word expansion), inflating both
  builder entries and final posting sizes;
- allocations: cppjieba `Word` strings are copied into `Token.text`
  (`jieba_tokenizer.cc:130-171`), then copied again by filter stages.

Measured split of FTS insert (subset, 60,668 docs): tokenize 1,527 ms
(66%), builder accumulate 553 ms (24%), spill writes 238 ms (10%).

### FTS seal (`bulk_finish`) phase split

Measured on the same subset (one segment, ~60k docs, total 1.82 s):
k-way merge + BitPacked encode 268 ms (15%), RocksDB batch writes
346 ms (19%), final `ctx_->flush()` **1,205 ms (66%)**. The flush writes
postings+positions+stat memtables to SST; with WAL already disabled
at the RocksDB context level (see section 10 correction) the bytes are
written to memtable then SST at flush, further compaction later. Extrapolated to Ricons scale (8 segments x
~160k docs), finish flushes alone are ~26 s of the 59.9 s forced-seal
step. (Correction, section 10: RocksdbContext already writes with
disableWAL=true everywhere, so there is no WAL to remove; the flush
share is SST data volume.)

Builder memory note: the 64 MiB spill budget estimates
`term + entry + positions` bytes; actual heap (unordered_map nodes,
per-term vectors) is materially higher, so spill timing is approximate.

### FTS query path

`search()` builds an iterator tree (term/and/or/phrase), walks candidates
with BM25 scoring and min-competitive-score pruning once top-k fills,
per segment; the collection merges segment results and fetches forward
rows for hits. Measured warm CLI latency on Ricons: open ~3.4 s (status
command), FTS execution ~1.2 s on top. Per-invocation CLI latency is
therefore dominated by collection open (8 segments x 3 collections,
scorer stats, mmap setup), not by the FTS walk itself; server mode
amortizes the open.

### Scalar (inverted) internals

Per collection, indexed scalar fields include entity_id/file_id (all
collections), fragments add symbol_name, symbol_type, file_name,
ancestor_directory_ids (array), files adds path_key and wildcard
relative_path (reversed-term index). Storage per term is a serialized
Roaring bitmap; updates go through `InvertedRocksdbValueMerger`
(PartialMerge/FullMerge deserialize + OR + serialize). Insert calls per
doc: one RocksDB `Merge` per scalar field (two for wildcard/reversed),
each a separate memtable insert (no WAL: contexts set disableWAL=true); array fields use one
WriteBatch plus a separate length-index write. An `insert_batch` API
(one WriteBatch for many docs) exists but the segment insert path does
not use it.

Measured (subset, string path): encode 12 ms vs Merge writes 682 ms —
98% of scalar insert cost is RocksDB write calls, not encoding. The
deeper cost driver is merge materialization for hot terms (e.g.
symbol_type="function" accumulates hundreds of thousands of operands;
every memtable flush/compaction deserializes, ORs and re-serializes
that bitmap). A bulk-mode scalar builder (accumulate value->id lists,
serialize once per term at rotation, like the FTS builder) avoids both
the per-doc Merge calls and repeated merge materialization; flush-side
cost today is negligible on the subset (0.06 s) because that work is
deferred into background compaction.

### Candidate directions added by this deep dive

- FTS: evaluate cut mode `mix` (fewer tokens, no sub-word expansion) and
  the `standard` tokenizer against jieba on code text, measuring token
  counts and recall on the existing query suites; bulk DB WAL is already disabled at the RocksDB context level (section 10);
  consider larger RocksDB memtables for bulk DBs to cut flush count.
- Scalar: bulk accumulator per field flushing serialized bitmaps once
  per block rotation (or per segment), reusing `insert_batch` shape but
  with direct Puts instead of Merge operands for builder-owned terms.

## 8. Can scalar writes be batched? Yes — two levels

**Level 1: reuse the existing `insert_batch`.** `InvertedColumnIndexer::
insert_batch(ids, values)` already builds one WriteBatch (Merge per pair)
and commits it with a single `db_->Write`. The segment insert path does
not call it today. Accumulating (id, value) pairs per field in the segment
and flushing every N docs (or at block rotation) removes the per-op
WAL append and call overhead — measured Merge writes were ~1.7 us/call
unbatched — while keeping exact Merge semantics, so it is safe for the
incremental path too. What it does *not* remove: merge operands still
materialize (deserialize/OR/serialize per hot term) at memtable flush
and compaction.

**Level 2: bulk builder with direct Puts (like the FTS builder).** In bulk
mode a segment is append-only with monotonic doc ids, so per field the
indexer can accumulate value -> Roaring bitmap (or sorted id list) in
memory and Put each term's serialized bitmap once at block rotation.
This removes both per-op writes and merge materialization for
builder-owned terms. Segment size is capped (65,536 docs), so scalar
accumulation per segment is ~65k x fields entries — no spill machinery
needed, unlike FTS. Caveats: an unsealed bulk segment reopened in the
same session would lose unflushed builder state (the FTS builder solves
this with spill runs + adoption; scalar would need the same adoption
discipline or accept the loss only across a crash, where the staged
generation is discarded anyway); reversed (wildcard) terms need a
parallel accumulation; array-length records can be Put directly too.

Expected effect from subset measurements: scalar insert is 29% of insert
CPU, 98% of it Merge writes. Level 1 plausibly cuts that 2-3x; level 2
4-6x, at the price of the reopen-adoption complexity.

## 9. Scalar builder key ownership (correction to section 8, level 2)

Section 8's level 2 as stated ("Put serialized bitmaps at block rotation")
is **wrong** without an ownership discipline, for a structural reason
verified in code and on disk:

- A segment has **one** scalar RocksDB (`scalar.index.<id>.rocksdb`,
  one `SCALAR_INDEX` persisted block per segment,
  `SegmentImpl::load_scalar_index_blocks`, segment.cc:4219), shared by
  all forward blocks of the segment (Ricons segment 3: `scalar.0.ipc` +
  `scalar.4.ipc` forward blocks, single `scalar.index.1.rocksdb`).
- The read path is a point lookup per term (`db_->Get(cf_terms_, term)`,
  inverted_column_indexer_search.cc:29) expecting one bitmap per term
  for the whole segment.

So if a builder flushes per-block bitmaps with Put, block 2 overwrites
block 1's bitmap for every shared term — silent data loss for earlier
docs. Direct Put is only sound under one of these ownership rules:

1. **Segment-lifetime builder.** The builder accumulates for the whole
   segment life and Puts once at seal, owning the complete final value
   of every key (exactly how the FTS bulk builder is safe today: one
   indexer per segment, CFs written only by `bulk_finish`). Periodic
   flushes, if any, must be cumulative supersets (rule 2), never
   block-local bitmaps.
2. **Cumulative builder.** State is retained across block rotations;
   each rotation re-Puts the cumulative bitmap per term. Every Put is a
   superset of the previous Put for that key, so overwrite is safe.
   Cost: hot terms are re-serialized per rotation (write amplification
   bounded by ~blocks/2 on those keys). Reopen of an unsealed segment
   must load existing bitmaps back into the builder to re-own the keys
   (one-time O(segment) cost; the trailing-empty-segment case is
   trivially empty).
3. **Per-block keyspace.** Key = term || block_id in the same CF.
   Requires read-path changes (merge N bitmaps per term lookup) and a
   format/compat story for existing single-key segments. Largest
   blast radius; not recommended.
4. **Merge batching (level 1).** `insert_batch` keeps RocksDB as the
   owner of accumulation; no ownership question at all.

Field-shape checks against these rules:

- **Multi-valued** (`ancestor_directory_ids`): entries are (value, doc)
  pairs like any other field; rules 1/2 apply unchanged. The
  array-length index is keyed by doc id — unique keys, builder-owned
  trivially.
- **Wildcard reversed** (`relative_path`): reversed terms live in a
  separate CF with the same one-bitmap-per-term layout; same rules per
  CF. Cardinality is per-file distinct paths, so bitmaps are short.
- **High-cardinality** (`symbol_name`, `file_name`, `path_key`): distinct
  terms approach doc count. Builder RAM is bounded by
  `sum(distinct key bytes) + postings * entry overhead`, **not** by doc
  count: a hashmap-of-vectors representation pays ~100 B/term node
  overhead (160k distinct symbol_names ≈ 16 MB+ for that field alone,
  before key bytes). A flat sorted-pairs representation (arena strings +
  (offset, len, doc_id) entries, sorted at flush) cuts that several-fold
  and makes the bound predictable — but it must still be byte-budgeted
  with spill, because:
- **The 65,536 doc cap does not bound observed segments.** It is the
  configured default (`DEFAULT_SEGMENT_MAX_DOCS`, enforced in
  `CollectionImpl::need_switch_to_new_segment`), yet Ricons fragments
  segments hold ~158k docs each (1.27M fragments / 8 segments) — the cap
  demonstrably does not bound per-segment builder state in practice.
  Any builder must budget by bytes/postings (like the FTS builder's
  64 MiB estimate), not by docs.
- **Reopen**: rule 2 reloads bitmaps from the DB (correct, one-time
  cost); rule 1 needs spill-run adoption like FTS (scalar postings are
  small enough that rule 2's load-back is simpler); level 1 needs
  nothing (the memtable is the state; DBs are WAL-free).

Conclusion: level 2 is viable only as rule 1 or 2 with byte budgeting —
the naive per-block Put is a data-loss bug. Level 1 remains the safe
incremental step.

## 10. Native follow-ups measured (scalar batching, tokenizer, WAL)

**Scalar level-1 batching implemented (patch 0012).** Per-column buffers
accumulate (id, encoded value) for scalar inserts in WAL-free (bulk)
segments and land as one WriteBatch of the same Merge operands at 1024
entries, at manager flush, and at seal (hook in `flush_special_values`,
before max_id persists). Array inserts unchanged. Subset measurement
(Esign_NET8, 117,455 docs, native timeline spans): `insert_scalar` wall
1.33 s -> 1.02 s (-24%); total subset index 18 s -> 16 s (includes host
variance). The remaining cost is encode + memtable Merge inserts
themselves; level-2 cumulative builder would additionally remove merge
materialization at flush/compaction (background), not insert wall.

**Tokenizer A/B (subset, insert_fts wall):** jieba `search` 2.24 s,
jieba `mix` 2.12 s, `standard` (UAX#29) 2.12 s — all within host
variance. Tokenizer choice is not the insert bottleneck at this
granularity despite the earlier tokenize/accumulate split (both
tokenizers allocate per-token strings and the builder dominate the
remainder). Recall spot-checks show no difference on the tested queries: the one
miss observed under `standard` (`DotNetCompatibility`) also misses under
jieba/search — that class name is simply not an indexed FTS token in the
fragment text — while whole-identifier and multi-word queries match
under both. Decision: keep jieba/search; no schema churn.

**WAL correction:** every `RocksdbContext` already writes with
`disableWAL=true` (rocksdb_context.cc create/open paths) — FTS and scalar
DBs never had WAL write amplification. The 66% `bulk_finish` flush share
is memtable->SST data volume (postings + positions), inherent to the
final layout, not duplication. No WAL patch needed; crash safety of
bulk segments rests on the staged-generation discard, as before.

## 11. Ricons e2e after fixes (2026-12-10, single run)

Fresh build, dist SDK with patch 0012, harness `real_workspaces_co_resident`
(index-only, 20 workers). Host: load 1.5 before / 16.4 after, browser
processes present — treat deltas <10% as noise.

| Metric | Before (bulk lane) | After (this round) | Delta |
|---|---|---|---|
| pass wall | 483.0 s | 482.1 s | ~0 (noise) |
| index_embedding | 385.1 s / 25,971 files | 360.6 s / 1,005,747 texts | -6% time; count unit changed |
| index_commit | 254.8 s / 26,150 files | 221.2 s / 2,129 flushes | -13%; batches now ~12 files/flush |
| index_prepare | 149.8 s | 175.3 s | +17% (parser now walks entity bodies) |
| ast_walk | 58.8 s | 82.1 s | +40% (descent cost; entities +2.3%) |
| index_optimize (seal) | 60.6 s | 68.4 s | +13% (~+2.3% fragments + variance) |
| entities | 1,140,020 | 1,166,508 | +26k nested functions now indexed |
| wake p50/p99 | 1.16 ms / 1.73 ms | 1.16 ms / 1.96 ms | no starvation |

Reading: wall is unchanged because gains (commit batching, embedding
clone removal, scalar batching) are offset by parser descent doing
strictly more work and by run variance. Stage aggregates overlap
(pipelined), so they do not sum to the pass. Bottleneck order is
unchanged: embedding > commit > prepare > seal. The commit count change
(26,150 files -> 2,129 flushes) is direct evidence the drain fix
restored real batching at scale. New index verified queryable (FTS +
hybrid + status).

## 12. Evening session: traversal campaign, release re-measurements, validity audit

Follow-up to sections 1-11. Full state and decisions live in
`rust/docs/refactor/refactor-checkpoint-20261209-night.md` section 10; this section records
the measurements.

### 12.1 Measurement validity: the stale-binary trap

`cargo build -p zg-cli` does not relink the `zg` binary (zg-cli is
library-only; binary crate is `zg`). Debug/release A/B timings taken
with `-p zg-cli` builds earlier this session are invalid (same Dec-10
morning binary throughout): the reported cursor-fix delta, flat-array
delta and ChildScan delta were load noise. Cargo-test-based results
(extraction/indexing/csharp_symbols) were always valid. Ricons harness
e2e numbers in section 11 remain valid (cargo-test harness builds
current sources). Re-measured below with `cargo build --release --bin zg`.

### 12.2 Release subset bucket decomposition (677 files, entities 57,921)

Per-stage timers now split ast_walk into scan/kind/resolve/classify-call/
extractors (and extractors into js_facts-adjacent kind bucket +
name/suffix/signature/doc). Two consistent runs:

| Metric | Run 1 | Run 2 |
|---|---|---|
| parse | 1.88s | 2.66s |
| ast_walk | 3.57s | 3.50s |
| - kind (is_scope/is_entity + should_*) | 1.39s | 1.37s |
| - - js_facts subset | 1.21s | 1.20s |
| - scan (needs_scan + ChildScan) | 0.17s | 0.16s |
| - resolve | 0.04s | 0.04s |
| - classify call | 0.004s | 0.003s |
| - extractors | 1.37s | 1.35s |
| - - suffix (+ scope join) | 0.80s | 0.79s |
| - - doc | 0.32s | 0.32s |
| - - signature | 0.24s | 0.24s |
| - - name | 0.004s | 0.003s |

Findings:

- `classify()` itself is negligible; kind-id dispatch (hashmap or flat
  bool table) would save <0.1s — not worth it, since the kind bucket is
  dominated by JS should-index subtree work (exported-object scan +
  `has_function_value` walks), now computed once per candidate and
  shared with classify/resolve (dedupe commit `082dff08`: resolve bucket
  1.20-1.80s -> 0.04-0.06s).
- Suffix cost is mostly JS `exported_object_variable_name` ancestor
  climbs (twice per JS entity) over deep bundle trees; signature/doc are
  genuine output-building costs.
- The subset is JS-bundle-heavy (227 JS files incl. 1.4MB pdf.worker.js);
  do not extrapolate JS-fact costs to Ricons directly.

### 12.3 Traversal structure experiments (release, correct binary)

- Flat-array preorder + frame stack (single cursor collection):
  ast_walk 4.73/4.82s vs recursive 5.14/4.60s — neutral, reverted.
  The collection pass costs what per-parent cursors saved; extractors
  unchanged. Flat + reverse-DP predicates (not yet tried) is the variant
  that could actually win by deleting per-candidate subtree searches.
- Iterative DFS with per-frame TreeCursor: 6.49/5.42s — slower, reverted
  (frame copies/moves of cursors cost more than call-stack locals).
- ChildScan (one direct-children scan per entity feeding should/resolve/
  classify/name/signature/scope) and JS-facts dedupe: semantics preserved
  (all gates pass, entities unchanged); perf effect of ChildScan alone
  is within noise, dedupe effect on the resolve bucket is unambiguous.

### 12.4 Thread attribution, re-measured (release, /proc sampler)

Wall 20.9s, total CPU 61.4s (~2.9 cores on 20). Driver thread 16.69s CPU
(busy 80% of wall); embedding compute pool 1.37s total. The driver
(inline prepare + synchronous commit flush + seal) is the critical path
on potion/direct mode; decoupling/parallel extraction bounds below are
in checkpoint section 10.6.

### 12.5 Open issue: engine_storage FTS failures

Four engine_storage tests fail on FTS-search-empty for small tempdir
workspaces, identically on SDK ff1ed136 and 0d493267 (patch 0013) and at
pre-session code — not caused by this session. Suspects: stage-D bulk
small-index/append/reopen path or environment drift since Dec-10
morning. Needs a minimal in-process repro bisecting SDK eras.

## 13. Ricons e2e rerun (2026-12-10 night, release harness, current code + SDK 0013)

Harness `real_workspaces_co_resident`, index-only, 20 workers, rebuild
overwrites `/home/masis/itc/Ricons/.zvec-grep/index`. Host load ~11 avg
(browser active) — single-run variance applies; treat deltas <10% as noise.

| Metric | §11 baseline (482s run) | This run |
|---|---|---|
| pass wall | 482.1s | **519.5s** |
| index_embedding | 360.6s | 386.0s |
| index_commit | 221.2s / 2,129 flushes | 265.9s / 2,143 flushes |
| index_prepare | 175.3s | 178.9s |
| index_prepare_extract | (in prepare) | 147.4s |
| code_parse | 54.3s | 53.5s |
| code_ast_walk | 82.1s | **76.0s** |
| - walk_extractors | n/a | 28.5s |
| - walk_kind (js_facts) | n/a | 27.2s (23.0s) |
| index_optimize / forced seal | 68.4s / ~60s | 59.6s / 56.4s |
| entities | 1,166,508 | **1,166,508** (identical) |
| wake p50/p99 | 1.16ms / 1.96ms | 1.17ms / 1.59ms |

Reading: no regression — wall within single-run variance of baseline
(host load was high during both runs). ast_walk is 7% below baseline,
consistent with (but not proof of) the ChildScan/dedupe work; parse and
seal are unchanged, pinning the machine as comparable. A debug-profile
harness run completed first at 1,235s; the inflation is profile-only
(native seal identical at ~64s in both), confirming §11 used release.
Artifacts: `~/.cache/zvec-grep/fts-bench/e2e-release.log`.

## 14. Tokenizer decision (code), parser verdict, arena experiment, final e2e

### 14.1 Parser investigation

Micro-benchmarks (release): `Parser::new` + `set_language` = 0.4us/op;
grammars are static compiled `LANGUAGE` constants (no per-file loading);
parse throughput 3.3 MB/s (308KB C# file) to 5.7-6.5 MB/s (1.4MB JS
bundle) — normal tree-sitter GLR territory, cost proportional to bytes.
Per-thread parser pooling (commit `dd718a42`, keyed by (format, jsx))
saves ~6% of parse time by keeping parser-internal pools warm. No other
parser pathology found; incremental parse for the update path remains a
future option (not applicable to fresh rebuilds).

### 14.2 Tokenizer comparison (measured, not assumed)

Probes: cppjieba QuerySegment (production config), zvec StandardTokenizer
via zg A/B, ICU 78 word-break (host probe), Rust `unicode-segmentation`.

- **jieba**: Vietnamese with diacritics is shredded (`Nguyễn` ->
  `[Nguy][ễ][n]`) because the Chinese dictionary/HMM has no Vietnamese —
  search only works by symmetric shredding, with single-character tokens
  diluting BM25. Japanese query `形態素` missed entirely in zg A/B.
  Every punctuation mark becomes an indexed token. English/code ASCII
  handling is good (letter runs whole, dotted paths split).
- **Standard (zvec UAX#29)**: Vietnamese/Korean/Japanese(phrase)/
  Chinese(phrase) all hit; `snake_case_value` whole; but UAX#29
  MidLetter/MidNumLet rules glue dotted paths into one token
  (`DbContext.Users.FindAsync`), so member-name queries miss.
- **ICU**: best quality everywhere (dictionary segmentation for ja/zh,
  whole Vietnamese syllables, whole snake_case), but adopting it means
  a heavy dynamic dependency in a deliberately static SDK.
- **Rust unicode-segmentation**: same profile as Standard (vi/ko/code
  good, ja/zh per-character).

zg A/B on a 15-query i18n battery (vi/ko/ja/zh/code/dotted/quoted):
jieba 11/12 on the original 12 (missed `形態素`), standard 11/12
(missed `DbContext`), **code 15/15**. Subset (677 files) commit stage:
jieba 12.50s vs standard 5.57s vs code ~5.6-6.0s (interleaved runs);
RSS 862MB (jieba) vs 629MB (standard).

### 14.3 CodeTokenizer (patches 0014+0015, profile stages G+H)

New `"code"` tokenizer sharing StandardTokenizer's decode, Unicode
property tables, scanners and emission machinery in one translation
unit; the only behavioral delta is in `punctuation_connects`: under
`kCode`, MidLetter/MidNumLet no longer join letter sequences (dotted
paths and `::` namespaces break), while numeric-internal
`.`/`,`/`'` still connect (`3.14159`, `1,000.5` whole), single quote
between letters still connects (`don't`, `rock'n'roll`), and quote
delimiters (`'quoted-string'`) break naturally because the far side is
not a letter. Underscore (ExtendNumLet) joining unchanged.
`FTS_CONFIG.tokenizer` switched `jieba` -> `code` (commit `3487c908`);
existing indexes must be rebuilt. Stage H fixes a fall-through bug in
the rewritten `punctuation_connects` (Hebrew double-quote rule) found
in self-review. A jieba ASCII fast-path prototype (token-stream
identical on 27,595 valid-UTF-8 files) was implemented and then
discarded when the direction changed to `code`; saved at
`/tmp/jieba-fastpath-stageG-candidate.patch` for reference.

### 14.4 CSR arena experiment (subagent-built, reverted)

Flat arena collection + reverse-DP subtree flags
(`contains_function_declarator/class_body/function_value`) feeding
should-index/classify via `Option<SubtreeFlags>` (outline keeps legacy
searches). Extraction suite 75/75. Interleaved subset A/B vs recursive
(2 runs each, parse as load gauge): raw ast_walk -18% but
parse-normalized ~+6% (noise/order effects); js_facts only ~-5%
normalized because the exported-object scan, not `has_function_value`,
dominates that bucket. Verdict: neutral with added complexity (per-file
HashMap, retained ERROR pre-scan) — reverted, same discipline as the
flat/iterative experiments. A future variant would need DP for
exported-object membership itself; ceiling at Ricons scale is js_facts
23s of 519s wall, so not pursued now.

### 14.5 SIGBUS episode (indexing suite)

`pipelines::indexing` SIGBUSed in `abandoned_rebuild_...` repeatedly
during a window of extreme concurrent load (subagent cargo builds +
two Docker SDK builds + browser). Bisected: passes alone; fails in
suite with stage-G lib + jieba config + pooling disabled; passes with
stage-F lib; passes 2x in subset and full-suite (112) with stage-G+H
lib in calm conditions. Conclusion: most consistent with a RocksDB
mmap/file-lifecycle race under heavy concurrent IO load, not with the
tokenizer refactor (which cannot produce SIGBUS from the jieba path).
Monitor: if it recurs in calm conditions, re-bisect against stage F.

### 14.6 Final e2e (release harness, code tokenizer, SDK stage G+H)

pass **483.6s** (baseline 482.1s; earlier rerun 519.5s under load 11;
this run load ~14) — wall indistinguishable from baseline within
single-run variance. Commit 184.2s (vs 265.9s rerun, 221.2s baseline),
embedding aggregate 362.2s, prepare 216.1s (parse 67.2s load-inflated),
ast_walk 94.6s, optimize 62.6s. Entities identical 1,166,508.
SDK: sha256 `490520c8...`, stamp `linux-x86_64-e3f56fe5...`, patches
0001-0015, profile stage H.

## 15. Walk-context threading: ancestor climbs eliminated (ast_walk halved)

Commit `b38ac4c9`. The recursive walk now threads a `WalkContext`
through descent: `in_export` flag, exported-object variable name for
the enclosing object frame, and a per-frame wrapper-doc cache.
`scope_suffix` (JS) and the JS pair exported check consume the context
instead of `closest_ancestor` climbs per entity; `extract_doc_ctx`
reads wrapper docs from the frame stack (legacy climb retained for
outline/remapped entities). No arena, no representation change —
the walk already traversed these ancestors; the context simply stops
extractors from re-climbing them. Semantics preserved: extraction 75,
indexing 112, i18n battery 15/15, subset entities identical (57,921),
Ricons entities identical (1,166,508).

Interleaved release A/B on the 677-file subset (2 rounds each,
parse-normalized): ast_walk -54%; `code_walk_suffix` 0.79-0.98s ->
0.001s; `code_walk_js_facts` 1.20-1.48s -> 0.07-0.09s (gate removes
ancestor climbs for the majority of declarators outside export
subtrees; pair scans remain for genuinely exported objects);
`code_walk_kind` -82% (pair exported-check now O(1));
`code_walk_doc` -45% (wrapper cache).

Final Ricons e2e (release harness, code tokenizer + walk context,
host load ~11): pass **360.4s** vs 483.6s (code tokenizer only) and
482.1s (jieba baseline). ast_walk 38.0s (was 94.6s/76.0s),
walk_extractors 8.1s (was 35.5s; signature alone now 5.4s),
prepare 135.4s, commit 148.4s (was 184.2s), embedding aggregate
265.3s (wait accounting shrinks as the driver speeds up), parse
52.9s and seal 61.7s unchanged as load gauges. This is the largest
algorithmic win of the session: -25% wall with no parallelism added.
Remaining ast_walk at Ricons scale (~38s) is mostly signature/doc
string building and residual iteration — the floor for further
traversal work; exported-object pair enumeration is now the largest
JS-side remainder inside what is left of js_facts.

## 15. Four-scout audit + independent cross-review; seal recovery fixes (stage I)

Owner-directed audit (2026-12-12): four parallel scouts (extraction/arena,
FFI/storage, native FTS+scalar+seal, pipeline/embedding/driver) followed
by an independent reviewer re-reading every cited line (verdicts:
CONFIRMED / OVERSTATED / WRONG / UNVERIFIABLE). Full reports under
~/.pi/agent/sessions/--home-masis-src-zvec-grep--/subagent-artifacts/
(f1d8d6ea reviewer output). Bottom line (reviewer): architecture
structurally sound, serious local defects at seams; no scout finding was
fabricated, corrections were about reachability/scope/magnitude.

Confirmed and FIXED in this round:
- FATAL: FTS bulk seal deleted spill runs before checking merge/statistics/
  flush outcomes; retry then sealed stats over partial postings silently.
  RunReader could not distinguish clean EOF from truncation (tail dropped
  silently). flush_batch cleared failed batches. close() deleted unfinished
  runs. Fixed by patch 0016 (stage I): ftell-based EOF-vs-truncate probe,
  truncated reader fails merge loudly, runs deleted only after all steps
  succeed, durable $BULK_SEALED marker written last, open() refuses bulk
  segments with statistics but no marker, close() keeps unfinished runs.
  SDK sha 74ef3975..., stamp 7263d0e4....
- Scalar InvertedIndexer::seal swallowed per-column failures (returned the
  compaction status) — now returns the first column failure (same patch).
- split_embedding indexed vectors[position] unchecked (driver panic) and
  silently substituted vector 0 on missing positions — now validated,
  batch fails with a reason (608c7850).
- code_entity_metadata cloned 4 strings/entity from temporaries — now moves
  (608c7850); snapshot gate re-verified byte-identical.
- FFI: zvec-rust add_string copied every fragment text into a CString for a
  length-delimited C API — new add_string_bytes passes ptr+len directly;
  owners metadata encoding hoisted out of per-chunk prepare (was
  O(chunks x entities)) — following commit.

Corrections to earlier statements (reviewer section B): u32 truncation in
arena is latent LOW (64 MiB per-file cap makes it unreachable), not
correctness-fatal; child_name clone waste is ~1/4 of claimed scope;
scope_suffix ancestor climbs no longer exist post-arena; "embedding
stalls while driver prepares" is submission coupling, not a total stall,
and its wall share is unmeasured by reading; ZVEC_SCALAR_BATCH does NOT
aggregate (one Merge per entry) — enabling it would not have helped.

Still open (ranked): driver polled-futures + drain barrier + sync commit
under store mutex (decoupling, designed); FFI convert deep-copy in native
(needs SDK-side change or new cAPI); scalar never aggregates by value
(cumulative builder, stage-G design); FTS spill term duplication +
raw-then-varint positions; metadata/text materialized 3-4x through
prepare->embed; fingerprint recomputes model JSON per fragment; walk
timers double-count nested buckets; arena collect O(nodes x depth) parent
search (second-order). Latent traps to document before parallel work:
unsynchronized bulk accumulators on BOTH FTS and scalar sides.
