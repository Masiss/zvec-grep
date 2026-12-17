# Native FTS representation/tokenization reuse + scalar fault tests — 2026-12-17

## Patches
- `0071-fts-shared-grouped-metadata-prefix-reuse.patch`
  - Shared immutable grouped FTS representation for exact duplicate lexical texts within one staging batch; positions/doc lengths remain per row and term strings/positions are shared, then terms are released after sorted-run construction.
  - Transient Doc hint / C API `zvec_doc_set_fts_prefix_length` (not persisted) carrying the metadata prefix byte boundary for byte-range fragments.
  - `TokenizerPipeline::preserves_newline_boundary()` restricts metadata-prefix splitting to standard/code tokenizers with token-local filters (`lowercase`, `ascii_folding`, `stemmer`).
  - Per-staging-batch metadata prefix tokenization/group cache: tokenize/group prefix once, tokenize/group suffix, merge sorted grouped term lists with suffix positions shifted by prefix token count. Cache is counted in the existing 64 MiB staging preparation budget and freed before dispatch. Unsupported pipelines, non-newline boundaries, and budget failures fall back to full-text tokenization.
- `0072-scalar-fault-injection-test-hook.patch`: test-only env hook `ZVEC_TEST_SCALAR_WRITE_FAIL_AT=N` around scalar column RocksDB Write/Merge paths; scalar write failures return an error without changing persistence semantics.
- `0073-fts-metadata-and-scalar-fault-tests.patch`: C API tests for metadata-prefix query/phrase parity and scalar fault/retry + fresh-staging poison.

## Verification
- Series `0001..0073` applies cleanly from pin `8f6d600`; resulting `src/` matches the verification build tree byte-for-byte; tests patch compiles against final SDK.
- Final SDK `recall-oracle/sdk-fault0073/libzvec_c_api.so` sha256 `fbf73ac77d35835a2e3d553abbabdb8fb2df96682e470d4b112afe16ab133dd8`; `native/verify.sh` PASS.
- C API suite: **88/88 fallback**, **88/88 bulk**.
- Final real HIS_EMR E2E: index rc0 (13,911 files / 398,412 entities), query phases rc0, E2E_DONE.

### FTS work reduction (same corpus, final counters)
| Metric | Pre-reuse baseline | Final 0071–0073 | Delta |
|---|---:|---:|---:|
| `fts_prepared_tokens` | 48,658,142 | 36,139,922 | **−12,518,220 (−25.73%)** |
| `fts_prepared_terms` | 22,866,396 | 16,972,762 | **−5,893,634 (−25.77%)** |
| `fts_batch_rows` | 468,569 | 468,569 | same |
| `fts_prepared_run_postings` | 20,489,258 | 20,489,258 | same |
| `fts_merge_postings` | 24,544,758 | 24,544,758 | same |
| `fts_final_buffer_estimated_bytes` | 515,793,106 | 515,793,106 | same |

Diagnostic baseline counters showed 468,569 fragment rows with 223,551 exact duplicate lexical texts (47.71% rows, 34.53% lexical bytes), 44.35MB chunk overlap, and 126.12MB repeated metadata. The within-batch shared cache reused 79,888 rows in the share-only run (17.1% of rows; −5.16M tokens); metadata prefix reuse reduced the remaining tokenization/grouping work. No persistent cross-batch cache was added to avoid increasing RAM; cross-batch duplicate texts remain an open bounded-cache / upstream-dedup decision.

### Scalar fault injection/retry tests
- Ordinary collection upsert with injected failure at the 2nd scalar write: partial per-row success/errors; retrying only failed rows succeeds and fetch returns all documents.
- Fresh staging 1024-doc array scalar batch: first flush commits, injected 2nd flush failure returns per-row errors and poisons staging; subsequent upsert rejected; `finish_staging` rejected; fresh-staging marker remains (no publish).
- Final SDK fallback + bulk suites both 88/88.

## Not implemented (explicit boundary)
- Overlap region token/position reuse is not enabled. Byte-range chunks cut at arbitrary character offsets and plain-text chunks are separate entities; naive prefix/suffix token reuse can change token boundaries and positions. Safe reuse requires source-range/segment-aware representation plus boundary verification; no retrieval-contract or granularity change was made.
- Decoupling FTS granularity from vector fragments remains research-only per owner direction.
