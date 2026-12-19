# Native FTS reuse / overlap / fault-injection checkpoint (2026-12-17)

## State
- Repository / worktree: `/home/masis/src/zvec-exp-parse` (branch `exp/parse-20261214`), no native source edits in `/home/masis/src/zvec-grep`.
- Base commit: `474bb4c8f66cb02103bcfcc2d801c2eca4e35af9` (Rust worktree changes and new native patches are uncommitted).
- Not committed, pushed, installed or released.
- Native patch series: `native/patches/0001..0078` (74 patch files, contiguous through 0073 plus 0074..0078) applies cleanly from pin `8f6d600db769dcabf92f7af11a8242453b7ae5bf` and reproduces the build `src/` and current `tests/c/c_api_test.c` byte-for-byte.
- New patch SHA-256:
  - `0074-fts-rust-hinted-grouping-source-overlap.patch`: `ee2d3a27…676a1a2`
  - `0075-fts-fault-injection-hooks.patch`: `6895a1bb…a8acc7d`
  - `0076-scalar-insert-atomic-and-precommit.patch`: `73707e9e…aab362c`
  - `0077-fresh-staging-fts-seal-failure-propagation.patch`: `5fe97b85…99af7e1`
  - `0078-fts-hint-fault-and-scalar-posting-tests.patch`: `d538cc69…aa8b9`

## Implemented
### 0074 — Rust-hinted FTS grouping and source-aware overlap
- Rust `storage/fragments/write.rs` derives a transient FTS lexical group id from the existing prepared-input `input_fingerprint` (same duplicate-detection mechanism used by the embedding pipeline), not a new cross-batch dedup cache; attaches it to the existing byte-range/full-file lexical parts through C API transient doc hints (`zvec_doc_set_fts_*`).
- Native FTS staging groups by the Rust group key, verifies exact lexical equality before sharing, and distributes a shared prepared representation (terms/positions/doc_length) to matching rows while preserving each row's own postings/positions. Falls back to independent tokenization on missing key/mismatch/resource budget.
- Source-aware overlap: when Rust supplies a validated source span (line-aligned token boundary, compatible tokenizer config), native tokenizes/ groups the common source once and reuses token/position prefix/suffix; boundary lines are tokenized independently. Removes the earlier standalone exact-text hash-map dedup in native staging so duplicate groups originate from the Rust plan; non-hinted rows still tokenize normally.
- Metadata prefix reuse remains conservative (validated newline-boundary prefix; fallback full tokenization), no persistent or cross-batch cache added.

### 0075 — FTS fault-injection hooks
- Native deterministic fault hooks at FTS spill serialize/write, finish merge, and finish batch write; no production behavior change when disabled.
- Used by tests to prove failed FTS seal/finalization poisons disposable fresh staging instead of publishing partial indexes.

### 0076 — Scalar failure atomicity and retry
- `InvertedColumnIndexerWrite`: forward and reversed postings for one row are emitted in one atomic RocksDB WriteBatch (string and reversed columns); a failed batch leaves neither side behind.
- `SegmentImpl::internal_insert`: scalar index insertion commits before id-map/forward-row side effects for ordinary writes; rejected scalar doc leaves no visible doc_id or shifted forward row, so retry cannot collide with a ghost row. Fresh-staging deferred lanes remain unchanged.

### 0077 — Fresh-staging FTS seal failure propagation
- Deferred rollover seal failure in fresh staging sets `staging_failed_` and returns the error instead of warning and reporting a successful publish; collection finish cannot publish a partial staging generation. Non-fresh staging preserves the existing deferred warning path.

### 0078 — Regression/fault tests
- `tests/c/c_api_test.c` covers: Rust-hinted grouped FTS parity and newline-overlap parity against ordinary tokenization; fresh-staging FTS spill/merge/write failure modes poison without publish; scalar batch write failure + retry + all scalar postings parity via delete-by-filter; fresh-staging scalar failure poison; existing fresh-staging rollover/seal regressions.

## Verification
- Native SDK `/home/masis/.cache/zvec-grep/native-ingest-fix-20261215/impl-20261215/sdk-0076/libzvec_c_api.so`:
  - SHA-256 `abf6c439f937cc23c485d28d314816e9c2cc36dc258ea894c73f4ea565cf9e75`
  - `native/verify.sh` PASS; static OpenSSL linked; no new unresolved ABI symbols.
- C API suite with that SDK:
  - fallback: **90/90 pass, 0 fail**
  - bulk HNSW (`ZVEC_HNSW_BULK_BUILD=1`): **90/90 pass, 0 fail**
  - Includes all new FTS hint/overlap/fault-injection and scalar retry/posting tests.
- Rust: `cargo check` for `zg-engine`/`zvec-rust` with `ZVEC_LIB_DIR` passed; release test binary rebuilt with current Rust worktree changes: `runtime_starvation-03c148042a2055c2` SHA-256 `07c3632013…e5ce`.
- Real HIS_EMR E2E (`real-e2e-final0078-20261217`) with SDK-0076 and rebuilt Rust binary:
  - index phase rc=0, **13,911 files / 398,412 entities**, wall **108.16s** (pass), `/usr/bin/time`: user **1112.16s**, sys **11.05s**, max RSS **2,142,880 KiB** (~2.04 GiB); query HIS_EMR rc=0 (4 queries, non-empty), Ricons rc=0 (1 query, non-empty).
  - native profile: `fts_prepare` wall 32.47s / CPU 25.52s; `fts_tokenize` 10.22s/8.01s; `fts_group` 7.49s/6.12s; `fts_prepare_runs` 8.76s/7.13s; `fts_finish` 19.58s/10.50s; `fts_merge_postings` 24,544,758; `fts_input_postings` 22,318,246; `fts_spill_bytes` 255,117,131; `fts_final_buffer_estimated_bytes` 515,793,106; `staging_batch_errors=0`; `fts_token_fallback_rows=0`.
  - Host state before/after recorded in `real-e2e-final0078-20261217/index/identity.txt` (immediate post-run loadavg includes the just-finished 20-worker indexing pass; CPU PSI before 0, memory PSI before 0; used/available RAM before 9269/6404 MiB).
- Evidence root: `/home/masis/.cache/zvec-grep/native-ingest-continuation-20261216/real-e2e-final0078-20261217/` and logs `logs/run-real-e2e-final0078-query.log`, `logs/c-api-0076-fallback3.log`, `logs/c-api-0076-bulk.log`, `logs/cargo-build-runtime-new-hints.log`.

## Remaining / not done
- Native/HNSW deferred items from prior checkpoint (B4/B5/B6 beyond eligibility, optional lock redesign) are not changed in this slice.
- Rust full workspace tests / clippy were not run in this slice; only `cargo check` and the targeted release `runtime_starvation` binary + real E2E were run because native build is the active gate.
- No commit/push/install/release performed.
