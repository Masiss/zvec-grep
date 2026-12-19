# Native FTS reuse / fault-injection handoff (2026-12-17)

Supersedes `native-fts-reuse-faults-checkpoint-20261217.md` (which stopped at 0078).

## 0. Fast state
- Status: **PARTIAL** — implementation/evidence through native patch 0083 is in the working tree;
  full Rust workspace verification has real lint/format debt still failing; no commit/push/install/release.
- Worktree: `/home/masis/src/zvec-exp-parse` (branch `exp/parse-20261214`).
- Local HEAD = `474bb4c8f66cb02103bcfcc2d801c2eca4e35af9`;
  local `origin/exp/parse-20261214` ref = same SHA (no new commit made).
- Working tree: **56 modified tracked files + 13 untracked** (before this handoff is counted);
  `git diff --numstat` totals **+2,276 / −758** tracked lines.
  Do not discard these changes.
- Native patch series: `native/patches/0001..0083`, **79 patch files**
  (`0019..0022` are absent from the series naming). All 79 apply cleanly from upstream pin
  `8f6d600db769dcabf92f7af11a8242453b7ae5bf` in a clean temp archive and reproduce build
  `src/` byte-for-byte (`diff -qr` empty).
- Additional existing worktrees (not created in this slice):
  `/home/masis/src/zvec-grep` (`main`, `4502132f`) and
  `/home/masis/src/zvec-grep-code-parser-20261215` (`experiment/code-parser-20261215`, `4502132f`).
  They were not modified.

## 1. Current native patches 0074–0083

- `0074-fts-rust-hinted-grouping-source-overlap.patch` — Rust-derived transient grouping key
  (`input_fingerprint`) + validated source-span reuse; native verifies exact equality and preserves
  per-row postings/positions; fallback full tokenization.
- `0075-fts-fault-injection-hooks.patch` — deterministic hooks at FTS spill/merge/batch write.
- `0076-scalar-insert-atomic-and-precommit.patch` — scalar forward/reversed postings one atomic
  WriteBatch; scalar commit before id-map/forward side effects; no ghost row on rejected insert.
- `0077-fresh-staging-fts-seal-failure-propagation.patch` — FTS deferred seal failure poisons
  fresh staging instead of reporting success/publishing partial.
- `0078-fts-hint-fault-and-scalar-posting-tests.patch` — regression/fault tests in C API suite.
- `0079-fts-reuse-counters-and-merge-overlap-optimizations.patch` — FTS reuse counters;
  sorted-run k-way merge (preserves row/term tie order) instead of global sort of all term refs;
  skips building overlap cache for later exact duplicates; sorted-offset fast path.
- `0080-scalar-row-tombstone-post-scalar-failure.patch` — row tombstone on post-scalar-insert
  failure path (`ZVEC_TEST_FAIL_AFTER_SCALAR_INSERT` test hook); prevents old scalar postings
  resurfacing across reopen/retry.
- `0081-fts-sorted-run-full-range-fastpath.patch` — direct full-range encode fast path when the
  final sorted run contains the whole requested range.
- `0082-fts-post-commit-tombstone-tests.patch` — C API test for 0080/0076 failure → reopen →
  retry → delete-by-filter posting parity.
- `0083-fts-reopen-empty-bulk-trailing-segment-mutable.patch` — fixes reopening an empty bulk
  collection whose trailing FTS segment must be mutable; includes empty-bulk regression test.

Patch SHA-256 (latest five):
- 0079 `279681ce2195c7bd3d1beff3c34cdc521aea4ae0cf45e3d4846a5eb37d740328`
- 0080 `0fc832f2e3bef82b35e999fa048c1dfbacdc6b84859bdf01c0cf036e9ce32243`
- 0081 `65f14a9966a98b779b2d0acd8842cd77fc0bf84f7a28acf5e42f56592eaab978`
- 0082 `608d1c87bb7d9ef9ebd3a47f1193e2aef3e1733f90734b1813bd8b4d7ff61577`
- 0083 `578ece8c3017693fe586d21d7a0bb4565d88e15a8b29a124286d362b58803fd9`

## 2. What was actually observed: 0074 is not yet a net win

Same real HIS_EMR corpus: 13,911 files / 398,412 entities. Single runs; host states are in the
run directories; treat wall differences with uncertainty, CPU user is the stronger signal.

| Metric | 0073 baseline | 0080 hinted | 0081 final |
|---|---:|---:|---:|
| Index duration | 134.50s | 140.93s (+4.8%) | 137.57s (+2.3%) |
| User CPU | 1378.69s | 1409.81s | 1460.24s (+5.9%) |
| Sys CPU | 18.92s | 18.69s | 17.30s |
| `time` wall | 136.97s | 143.20s | 139.93s |
| Max RSS | 2,043,020 KiB | 1,991,108 KiB | 2,069,420 KiB |

Counters 0073 → final 0081:
- prepared tokens 36,112,132 → 36,103,748 (−8,384; −0.02%)
- prepared terms 17,804,597 → 17,798,892 (−5,705; −0.03%)
- input postings 22,210,656 → 22,318,246 (+107,590; +0.48%)
- merged postings 24,544,758 → 24,544,758 (identical)
- duplicate reuse: 79,932 rows / 5,165,563 tokens / 1,907,032 terms
- overlap reuse: 155,404 rows / 21,083,057 reused tokens / 1,428,992 boundary tokens;
  cache 28,711 sources / 21,767,797 tokens; skipped duplicate rows 79,932;
  **fallback rows 232,978 (~49.7%)**
- metadata prefix reuse: 77,530 rows / 7,235,933 tokens / 4,416,277 terms

Verdict: reuse mechanisms trigger and preserve output cardinality/postings, but current
overlap/prefix wiring adds cache/boundary/fallback overhead that exceeds savings on this corpus.
0079/0081 reduce merge/sort overhead relative to 0080 (`fts_prepare` CPU 35.87s→32.27s;
tokenize 10.82s→9.26s in those runs), but final 0081 remains slightly above 0073 in this
single-run comparison. **Do not claim 0074 as a throughput improvement yet.**
Next choice: gate/disable the overlap/prefix hint path by default, or continue optimizing it
specifically (fallback is half the rows; prefix reuse only ~16.5% of rows).

## 3. 0076/0080 correctness evidence

C API test `test_scalar_post_commit_failure_tombstone_and_retry` passes:
- fail injection after scalar insert commits;
- fetch hides the ghost row;
- close/reopen preserves the tombstone;
- retry succeeds;
- `delete_by_filter` verifies scalar forward/reversed posting parity for all rows,
  including the retried row.

C API results:
- SDK-0083 fallback: **92/92 pass, 0 fail** (`c-api-0083-fallback/summary.txt`).
- SDK-0082 bulk (`ZVEC_HNSW_BULK_BUILD=1`): **91/91 pass, 0 fail**.
- SDK-0083 bulk rerun was **not run**: suite preflight requires ≥10 GiB free; disk had 8.2 GiB
  (`df`: 460G total, 99% used). Do not bypass the preflight; rerun when space is freed.

## 4. Build / verification results — accurate status

- Native SDK-0083:
  `/home/masis/.cache/zvec-grep/native-ingest-fix-20261215/impl-20261215/sdk-0083/libzvec_c_api.so`
  SHA-256 `42aa386f6ef97714a510a6b273c6191cd1ab470e2f26c54eb1822349b63c365d`.
  `native/verify.sh` PASS at build time; log reports `SDK symbols OK`.
- `cargo test --locked --workspace -- --test-threads=1`: **PASS** (full serial run, log
  `logs/rust-full-test.log`, ~8m30s). Serial was used because the known native close/reopen
  `LOCK` test flake occurs under high parallel test threads; default-parallel full run failed
  consistently in `storage::store::tests::initializes_schema_only_in_empty_storage`, while focused
  and serial runs pass. Root cause of that pre-existing flake remains untouched.
- `cargo build --locked -p zg --release` with SDK-0083: **PASS** (release build cache/log
  `logs/rust-release-build.log`; ~1m48s compile).
- `cargo fmt --all -- --check`: **FAIL** — rustfmt diffs on **127 files**
  (`logs/rust-fmt-check.log`, 22,405 lines). Many are baseline/unrelated formatting differences;
  formatting was not applied in this handoff.
- `cargo clippy --locked --workspace --all-targets -- -D warnings`: **FAIL** — latest run after
  fixing touched crates still reports **229 pedantic-lint errors across 77 files**
  (`logs/rust-workspace-clippy3.log`), mostly existing lint debt in `zg-engine`
  (including untouched files such as `profiling.rs`, `config.rs`).
  Fixed clippy issues in touched `zg-host-native`, `zg-zvec-fp16`, `zg-observability`;
  did not perform an unrelated 77-file lint/format sweep.
- Focused tests after final lint/import edits:
  - `cargo test --locked -p zg-host-native --all-targets`: **50 passed** (29+11+10, 0 failed).
  - no-op fast-path suite after fixes: **11/11 pass**.
  - `cargo check --locked -p zg-host-native --all-targets`: clean.
- Full verification script was modified in cache (not repo) to SDK-0083 and serial tests:
  `/home/masis/.cache/zvec-grep/native-ingest-continuation-20261216/scripts/run-rust-full-verify.sh`.
  Its stage order is tests → clippy → fmt → release build, so it currently stops at clippy.
  **The full script has not produced a green end-to-end run** due to clippy/fmt debt above.

### Real bugs fixed during Rust verification (already in working tree)
- `zg-engine/src/pipelines/indexing/pipeline.rs` + `service.rs`: added
  `PlanOptions.allow_read_only`; read-only no-op preflight was unconditionally rejected by
  `plan.read_only`, forcing every 'no-op' pass through full publication.
- `zg-engine/src/storage/store/open.rs`: `IndexStore::close` now drops native collections before
  writing `health.json` (and drops the earlier temporary `Arc` clone), so the trust fingerprint
  describes finalized native files instead of stale pre-drop state.
- Test expectations updated for fixed FTS tokenizer `code` (`engine_storage.rs`, `zg-cli`
  status fixture etc.); `outline_context`/staging-related test edits from preceding work remain.
- Clippy/docs/import cleanup in touched `zg-host-native`, `zg-zvec-fp16`, `zg-observability`.

## 5. Evidence paths
- Task cache root: `/home/masis/.cache/zvec-grep/native-ingest-continuation-20261216/`
- Receipt: `receipts/native-0074-0076-0083-verification-20261217.md`
- Real E2E A/B: `real-e2e-fts-ab0080-20261217/` (baseline0073, hinted0080)
  and `real-e2e-fts-final0081-20261217/final0081/`.
- Earlier 0078 E2E: `real-e2e-final0078-20261217/` and
  `logs/run-real-e2e-final0078-query.log`.
- Logs: `logs/build-native-final0083.log`, `logs/rust-full-test.log`,
  `logs/rust-host-native-tests.log`, `logs/rust-workspace-clippy3.log`,
  `logs/rust-fmt-check.log`, `logs/rust-release-build.log`,
  `logs/rust-noop-focused3.log`.
- Native source build mirror:
  `/home/masis/.cache/zvec-grep/parse-20261214/native-work/rebuild-source`.
- C API test source mirror:
  `/home/masis/.cache/zvec-grep/native-ingest-fix-20261215/impl-20261215/build-source`.

## 6. Open items / exact next actions
1. **Decide 0074 policy**: currently enabled in the working tree despite measured net
   overhead. Either gate/disable overlap+metadata-prefix hints by default until optimized, or
   pursue the next optimization (reduce fallback/cache cost). Owner decision needed; do not
   silently treat it as a win.
2. **Rust lint/format debt**: 229 clippy pedantic errors (77 files) and 127-file rustfmt diff
   block a green `run-rust-full-verify.sh`. Decide whether to fix/allow lint debt (many touched
   files are pre-existing baseline debt) or waive those stages; do not weaken tests to pass.
3. **C API 0083 bulk**: free ≥10 GiB (preflight threshold) and run
   `scripts/run-c-api-0083.sh bulk`; current fallback is 92/92, 0082 bulk 91/91.
4. **Known parallel test flake**: native close/reopen `LOCK` race in
   `initializes_schema_only_in_empty_storage` under default parallelism; serial full test pass
   is recorded. Investigate separately before claiming default-parallel clean.
5. **Delivery**: everything is uncommitted/unpushed and not installed/released. After owner
   approval and verification decisions above, commit/push the native patches and Rust worktree
   changes (check `git status` first; do not include `/home/masis/src/zvec-grep`), then rerun
   full verification and C API bulk.
6. **Deferred from earlier plan** (not blockers for this FTS slice): deeper HNSW B4/B5/B6,
   collection lock redesign, broader memory/allocation work. Existing HNSW 0001–0069 series is
   untouched by this handoff.
