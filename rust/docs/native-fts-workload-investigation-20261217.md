# FTS workload investigation across Rust → native — 2026-12-17

Diagnostic build: temporary Rust counters in extraction/write + existing native counters; temporary source reverted after diagnostic E2E. Diagnostic binary sha256 `ba58f4bb3a0c9cb0851bfda69d62dca81bb558ebf1a3c268692e540a21f9cac8`; E2E artifact `real-e2e-diag-20261217/`; native SDK final7 `58a46b21…` includes scalar fix 0070. Host was loaded (index pass 141.16s), so only counters are used here, not latency.

## Entity/chunk/fragment counts
- `entities = 398,412 = 259,165 code/markdown entities + 139,247 plain-text chunks`.
- code/markdown `text_fragments`: 259,165 calls → 329,322 fragments; 16,662 entities split into >1 fragment; extra fragments **70,157**; full-range 242,503, byte-range 86,819.
- plain-text chunks: 5,802 non-empty file calls (+2 empty) → 139,247 chunks, each one fragment.
- total fragments = 329,322 + 139,247 = **468,569** = FTS rows = vector rows.
- `index_prepare_chunking=264,969` is chunking-call count, not chunk count: 259,165 `text_fragments` calls + 5,802 plain-text chunk calls + 2 empty = 264,969.

## Text duplication (Rust lexical text before native FTS)
- Total lexical text rows 468,569; total bytes **448,011,925** =
  - content bytes **321,421,872**
  - metadata bytes **126,121,484** (28.15%)
  - one trailing newline per row: 468,569 bytes.
- Content overlap from chunk ranges:
  - code/markdown: fragment content 148,692,190 vs raw input 132,312,510; overlap **16,379,680 B** (11.02% of fragment content / 12.38% of raw input).
  - plain text: content 172,729,682, overlap **27,972,178 B** (16.19%).
  - total repeated overlap **44,351,858 B** (~13.8% of content bytes).
- Metadata values are prepended to every code/markdown fragment's lexical text; same metadata is also stored in scalar fields and included in embedding content representation.
- Exact duplicate lexical texts (two 64-bit hashes over lexical parts): unique **245,018**; duplicate rows **223,551 (47.71%)**; duplicate bytes **154,674,404 (34.53%)**. Corpus clone itself has many duplicate files; exact duplicate split across file copies vs within-entity not separated.
- Tokenization: native `fts_tokenize` calls **468,569 = every fragment row**, no text dedup/cache in Rust or native. Overlap bytes, per-fragment repeated metadata, and exact duplicate lexical rows are therefore tokenized again each row. Exact token count attributable to duplicates/overlap not separately measured.

## Prepared/input/merge postings counter semantics
Same conceptual unit: one `(term, doc)` bulk posting entry (with tf/positions), but different instrumentation scope:
- `fts_prepared_terms = 22,866,396` grouped terms across all rows.
- `fts_prepared_run_postings = 20,489,258` terms placed into sorted runs for 1,057 successful field-batches.
- `fts_run_build_fallbacks = 3` field-batches use per-row grouped path (`insert_bulk_grouped_one`) which does **not** increment `fts_input_postings`.
- `fts_input_postings = 22,167,620` = sorted-run input + `insert_bulk_one` raw/prepared-token path; excludes grouped fallback.
- `fts_merge_postings = 24,544,758` = all entries popped in final merge. Reconciliation:
  - `24,544,758 − 22,167,620 = 2,377,138`
  - `22,866,396 − 20,489,258 = 2,377,138` (grouped fallback entries missing from input counter).
  - remaining `22,167,620 − 20,489,258 = 1,678,362` comes from `insert_bulk_one` path counted by input.
- Thus no evidence of postings multiplying; the apparent +2.377M is counter-scope omission.

## Batch-write 2.056GB vs final buffer 516MB
- `fts_final_buffer_estimated_bytes = 515,793,106` is sum of in-memory `bulk_est_bytes_` at finish start (7 memory indexers + 1 spill indexer): term bytes + BulkEntry + raw uint32 positions + one-time 64 B per first term; spill files earlier total 255,117,131 B.
- `fts_finish_batch_write_bytes = 2,056,348,442` is WriteBatch throttle accounting across 8 finishes/128 flushes: per doc-term positions put it adds `doc_term_key.size + packed_positions.size + 64`; per term posting put `packed.size + term.size`. It covers both CFs and repeats term keys.
- Arithmetic: `24,544,758 × 64 = 1,570,864,512` B = **76.39%** of the 2.056GB counter is fixed +64 accounting per posting entry. Remainder `485,483,930` B (~485MB) is key+payload accounting for both CFs, same order as 515.8MB final-buffer estimate. Not evidence of repeated serialization/materialization.

## Scalar fix 0070 verification (same diagnostic E2E)
- `scalar_prepared_rows`: **6,860,632 → 3,682,847** (−3,177,785 rows, −46.3%) = `scalar_batch_rows` exactly.
- `scalar_prepare`: wall 3.29s → 2.42s; CPU 2.40s → 1.79s (−25.3%) under heavier host load.
- Dispatch semantics unchanged: scalar_batch_rows 3,682,847; input merge ops 7,051,938 → grouped 1,123,302 (~84.1% eliminated); errors0; C API final7 85/85 fallback + 85/85 bulk; E2E rc0.
