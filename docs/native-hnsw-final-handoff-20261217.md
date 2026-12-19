# Native ingest/HNSW handoff — 2026-12-17

## State
- Worktree: `/home/masis/src/zvec-exp-parse` on branch `exp/parse-20261214`
- Base HEAD before delivery commit: `8c45d170cfa10bb1e3d5fbbe7445cb5bbd3b85c7`
- Remote: `origin https://github.com/Masiss/zvec-grep.git` (branch push tracked in delivery report)
- Patch series: `native/patches/0001..0069` (69 patch files), fresh apply from pin `8f6d600db769dcabf92f7af11a8242453b7ae5bf` reproduces `src/` and `tests/` byte-for-byte.
- New patch `0069-hnsw-context-probability-regression-bloom-guard.patch` sha256 `984d2b4e50e835c67c4585e8ffe35ede94f3fdc15ff03dcea8190285617b3b60`:
  - adds `HnswContext::filter_negative_probability()` test getter;
  - fixes bounded retry for distinct Bloom hash offsets (previous unbounded loop hung for `max_doc_cnt < 5`, incl. empty/1-doc graphs);
  - adds regression tests `HnswContextUpdateTest.AppliesUpdatedBloomNegativeProbability` and `BloomFilterInitWithTinyDocCountDoesNotHang`;
  - synchronizes pending `tests/c/c_api_test.c` test-suite changes into the patch series.
- `native/verify.sh` modified earlier to require patched API symbols; included in delivery commit.
- Cached external artifacts (not committed): `/home/masis/.cache/zvec-grep/native-ingest-continuation-20261216/real-e2e-final6-20261217`, `/home/masis/.cache/zvec-grep/native-ingest-continuation-20261216/receipts/`, SDKs, TSan artifacts. Working tree still has pre-existing modified Rust files unrelated to this native delivery commit; preserve them.

## Verification
- Context regression (gtest built with host gtest against rebuilt `libzvec_core.a`): **5/5 tests pass** (3 existing HnswDistCalculator + 2 new HnswContextUpdate tests).
- TSan final6 (`tsan-v11/libzvec_c_api.so` sha256 `88a80a691b2f60be36336dfda8952aa54181c935371504aada66c19edd619f1f`, built from 0069 source):
  - bulk build cases c2048_d64_s7, c4096_d64_s42, c2048_d128_s123: rc=0, **0 ThreadSanitizer warnings** each;
  - concurrent query case q1024_d64_s42 (4 threads × 4 queries on seal-built collection, bulk HNSW): rc=0, **0 warnings**, all queries returned hits.
  - Raw logs: `logs/build-tsan-sdk-v11.log`, `logs/run-tsan-v11-final6.log`, `logs/run-tsan-v11-query.log`.
- Final6 release SDK `recall-oracle/sdk-final6/libzvec_c_api.so` sha256 `bba79b3fffbee7496997e816c8fbb36dbf9c085b95c2613a93ae4d0c4ba951b5`; `native/verify.sh` PASS (static OpenSSL, no `libcrypto.so.1.1` NEEDED).
- C API + fault/publish suite final6: **85/85 fallback**, **85/85 bulk-enabled** (`logs/c-api-final6-modes.log`).
- Rebuilt Rust test binary: `rust-target/release/deps/runtime_starvation-03c148042a2055c2`, sha256 `0a23ebee79a17df1806ca1d99413e96d49c9957eea952842167dee283ff8a987` (built with `ZVEC_LIB_DIR` final6 SDK, cargo release, offline).

## Full-pipeline E2E profiling (final6 SDK + new Rust bin)
- Artifact: `/home/masis/.cache/zvec-grep/native-ingest-continuation-20261216/real-e2e-final6-20261217/`; script `scripts/run-real-e2e-final6-query.sh`.
- Index real HIS_EMR corpus: rc=0; files 13,911 / entities 398,412 / failed 0; pass wall **105.71s**; total process wall 1:45.74, user CPU 1149.16s, sys 10.49s, max RSS 2,045,600 kB.
- Index timings: prepare 68.70s (extract 58.29s; code_parse 36.01s; ast_walk 16.93s; arena_collect 8.41s), embedding 11.86s (407,436 unique inputs / 468,569 requests), streaming 90.45s, commit 92.94s (982 bulk commits), optimize 12.65s, forced seal 11.95s.
- Resource profile: fragment_write summed 71.36s wall across 982 commits; entity_write 8.59s; fragment_prepare 4.20s; entity_encode 2.74s; fragment_owners 1.13s. `bulk_commit_start` shows queue_full bursts; queue-full transitions handled without failed files.
- Native write profile: staging_write_total wall 80.27s / thread CPU 50.32s; staging_prepare 43.62s / 30.30s; fts_prepare 32.10s (tokenize 11.59s, group 10.69s); collection_lock_held 26.16s; staging_dispatch 25.00s; fts_finish 18.91s / 10.72s; fts_finish_merge 10.04s; fts_finish_batch_write 5.75s; forward_batch 6.60s; scalar_batch 4.02s; vector_batch 2.17s; fts_batch 6.65s; rollover 1.87s; idmap_batch 0.45s.
- Query hisemr: rc=0, 4 queries, all hits=10, empty=0; query times 1.23–1.68s (p50 1.277s / p99 1.678s; wake p99 1.31ms).
- Query ricons: rc=0, 1 query, hits=10, query time 7.36s (wake p99 1.26ms).
- Host identity: load before index 0.6–1.0; CPU PSI low initially, memory PSI 0; treat timings as single-run host-shared evidence.

## Remaining / deferred
- HNSW B4/B5/B6 and deeper build batch/cache optimization; B7 parameter tuning intentionally not done (keep M=50, efC=500, FP16/cosine).
- Forward/Arrow deeper materialization/copy removal pending isolated profile.
- Scalar/RocksDB deeper encoding/bitmap/write-amp pending profile.
- FTS deeper spill/merge/final-write profile pending.
- IDMap dedicated fault-injection beyond existing C API coverage.
- Broader collection lock redesign not pursued (no contention evidence).
- No install/release performed; no release artifact deployed.

## Next action
Owner review of delivery commit; decide whether to open any deferred optimization lane. Preserve dirty Rust working-tree changes until separately reviewed/committed.
