# Round26 — dense read-only doc-ID synthesis and route access traces

Date: 2026-12-24. Branch `research/bottleneck-core-optimization-20261223`, source base checkpoint `baea8c4cdbf4`; native pin `8f6d600db769dcabf92f7af11a8242453b7ae5bf`.

## Access-path cause

`SegmentImpl::ensure_doc_ids_loaded()` scanned scalar forward IPC on read-only open to reconstruct local-row/global-doc-ID mapping. FTS and vector routes both reach this shared mapping path; this explains why the routes previously showed similar scalar IPC scans. Separately, before the route-lazy current patch 0107, collection open eagerly loaded vector blocks even for FTS-only requests, producing Proxima mappings/residency.

## Patch 0111

`native/patches/0111-readonly-dense-docid-range.patch` (SHA-256 `c5732703c1b3eb010fa8b527a7decb701391e04970e27e692ea828e33ef2723e`) adds a metadata proof for dense persisted scalar-block ranges: each nonempty block must contain global doc IDs, have `max-min+1 == doc_count`, stay within the segment count, and be adjacent to the prior block. Only read-only opens with an empty in-memory map use synthesis. Sparse or inconsistent ranges keep the existing scan fallback. The same proof gates the `doc_count` range shortcut, preserving exact counts on gaps.

The pre-0111 native stack passed 4/5 focused regressions; `CollectionTest.Feature_FtsOptimizeAcceptsGlobalDocIdGaps` failed with 600 vs expected 1,200. The 0111 candidate passed 5/5, including this sparse-gap case. Evidence: `round25-baseline-gap-test.log`, `native-focused-tests.log`, and `round26-candidate-tests.log`. The candidate suite emitted one non-failing `MemoryLimitPool reinitialization rejected` error log; all assertions passed.

## SDK provenance and verification

- Build source: pinned native tree plus current ordered patch series, built/tested inside Docker image `zvec-grep-sdk:20.04`, image ID `sha256:ab3eaf057626627b0da43b4b663a24ccb9fbce2024bf048d99b15bf69d75ac4e`; the old host CMake tree was not used.
- SDK stamp: `linux-x86_64-ea170c5ce9ce0fff6ae87b4bd8da0371885226e8b33cefcaa52599cbd3a9a6cd`.
- `libzvec_c_api.so` SHA-256 `56d6ea125e10fa3c418045d49941cfc30de4e57ba731cf7fc187d9c41bf53bbe`; native `collection_test` SHA-256 `20c390ef588a4a5564d8ddcd76ae55189a8a8546e6c7bfbf1476503537fe9856`.
- `native/build.sh --check` and `native/verify.sh` passed. `cargo fmt --all --check`, `git diff --check`, and clang-format checks on changed native ranges passed.

## Direct current-index route results

Both query runs used `/home/masis/itc/Ricons/.zvec-grep` directly, not a clone; full before/after content comparison passed (746 files, 3,062,476,583 bytes). Manifest SHA-256 was `6d8a5f2db673139320d4b511041b910119844975cb4f05542f6d71c093bcda22`. Query validity passed: FTS 7/7 positive, vector 4/4 positive, max 10 hits. FTS first-result hash matched `280c4f044ede4ff8b7e1fea1c645e8e138d928b998e9e889d32568db0a89d26a`. Vector hash matched the prior Round25 batched candidate observation, but no baseline-vector parity claim is made because earlier vector receipt hashes disagreed.

| Route | Dense synthesis events/query | IDs synthesized/query | IPC scans | Vector-index opens/query | IPC open counts/query |
|---|---:|---:|---:|---:|---:|
| FTS | 8 | 484,922 | 0 | 0 | 19 recall + 12 unscoped |
| Vector | 9 | 499,438 | 0 | 20 unique Proxima files | 18 recall + 14 unscoped |

These synthesized counts exactly match preceding full-scan cardinalities (Round25 FTS 484,922/query; Round25 vector 499,438/query). Current route trace mapped lengths were ~815.65 MiB FTS recall + 671.89 MiB unscoped; vector ~815.16 MiB recall + 731.34 MiB unscoped, plus ~403.8 MiB Proxima mappings/query. Mapping length is not physical I/O or resident-page count. The runner hashed all index files before each query; the Round26 run cannot establish cold-page residency deltas.

This resolves the access path: current FTS no longer opens Proxima; vector does. The two retrieval routes still share post-recall file/entity loading, hence similar forward IPC. No latency speedup is claimed; the round demonstrates eliminated scan work and route-specific opens, not a cold-cache benchmark.

## Provenance clarification

Round22 “fresh clones” were filesystem CoW copies of the already-indexed Ricons store, not a fresh index build per run or a dataset clone. The owner had reindexed Ricons before Round22; those CoW sources had 746 files / 3,062,476,583 bytes. The earlier Round21 snapshot (before reindex) had 1,151 files / 4.62 GB. Round26 used the current canonical index directly. Historical Round22 demand paging used off-stack `0107-readonly-mmap-demand-paging.patch` (SHA `d5542bbe…`); current stack 0107 is route-lazy. See `round22-summary.md` and the native finding for full distinction.


## Disposable-artifact cleanup

After verification, removed only these `.tmp/build` artifacts: `round26-native-build/` (empty), `round26-native-tests/` (empty), `round26-patch-check/` (279,612 apparent bytes), `round26-segment.cc.before` (248,961), `round26-segment.cc.after` (251,646), `round27-rank-projection-baseline-runtime-test` (29,626,352), `round27-rank-projection-baseline-binary.sha256` (352), and `cargo-target/release/deps/runtime_starvation-round27-baseline` (29,626,352). Total apparent file bytes removed: 60,033,275; the active `round26-dense-docid-sdk`, Rust target needed for verification, and all receipts were preserved. `df -h` remained 460G total / 440G used / 20G available (96%) before and after.
