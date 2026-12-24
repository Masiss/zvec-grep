# Native forward-store materialization revalidation (2026-12-24)

This revalidates, rather than replaces, the open native-storage lane in
`b1-query-diagnostic-20261223.md`, `b3-query-fetch-materialization-20261223.md`,
and `canonical-storage-amplification-20261223.md`.

## Identity and baseline

This section records the initial pre-Round26 snapshot; its patch inventory below is historical. The latest Round26/27 state and patch identities are appended at the end of this finding.

- Current research worktree branch is
  `research/bottleneck-core-optimization-20261223`, HEAD
  `baea8c4cdbf441285f7bdbcffde160239cfda848`. Main remains `da31f436` with
  pre-existing changes untouched.
- Pinned native source: `8f6d600db769dcabf92f7af11a8242453b7ae5bf`.
  Round21 SDK SHA-256:
  `ca6bbb043a9212400369e782344895772c3beb19641da517af42ed3c50ff0463`.
  It passed `native/verify.sh` and its runtime library path was resolved, but
  its custom `.stamp` (`round21-hnsw-clean-close-dirty-guard`) fails the normal
  `native/build.sh --check`. Round21 included the one-off HNSW close-guard patch
  SHA `7ff2eb46…b87048f`, explicitly saved under its receipt and **not** in
  `native/patches`; do not silently treat it as part of the normal patch stack.
- At the time of this initial report, the patch inventory had 102 patches,
  ending at 0106. Patch 0105 was an unqualified IPC performance candidate;
  patch 0106 fixed read-only mmap writeback. The then-numbered 0107
  demand-paging experiment was archived off-stack after cold/cache-on tests
  showed no net win. The later patch series reused 0107 for route-lazy vector
  open; see the Round26 addendum for distinct filenames and hashes.

## Mechanism and previous rejection

- `MmapForwardStore::open_ipc()` invokes `RecordBatchFileReader::ToTable()`;
  `scan_ipc()` reads batches through the full-schema reader and then selects
  columns. Ordinary doc-ID scans request one field. The B1 finding records the
  measured 400 raw / 307 fused / 307 loaded / 10 returned query path; this is
  distinct from the aggregate index-wide 4.546 GB process-read count, which
  has not been fully attributed by file class.
- Arrow 21 source confirms `IpcReadOptions::included_fields` creates a sorted
  inclusion mask before `LoadRecordBatchSubset`; only selected top-level field
  loaders are scheduled. This is a real selected-buffer path, unlike the
  failed Round4 `0105` candidate that kept a narrow table and later also
  materialized the full table. Round4 was slower in all three cache-off pairs
  (mean +5.1%, throughput -3.0% to -6.0%) and sampled PSS rose 92.8% / 98.5%
  in two warm pairs. Preserve that NO-GO evidence; do not retry the dual-table
  lifecycle.

## 0105 implementation boundary

Patch 0105 uses projected readers for normal IPC scan/fetch, derives batch row
counts from a one-field reader, retains no table on open/fetch, and reserves
full `ToTable()` for explicit `get_table()` callers. Its tests preserve schema
order, row order, duplicate IDs, LOCAL_ROW_ID behavior, irregular batch
boundaries, and error propagation. Lazy projection necessarily defers
validation of unrequested payload buffers; assess and document that error
surface rather than claiming it is unchanged. The patch's performance remains
unqualified because the only matched run showed no latency win.

## Round22 implementation and isolated revalidation

Patch `0105-mmap-forward-store-ipc-projection.patch` was implemented against the
pinned native source, with a projected lazy reader and native regression cases.
The focused `mmap_store_test` suite passed 43/43. A normal-profile matched SDK
pair was built with the same Round21 close-guard overlay: stack 0001–0104 SHA
`3892c8f6…7ad658d5`; stack 0001–0105 SHA `bcd391a9…19465b03`. Both passed
`native/verify.sh`.

The owner authorized rebuilding `/home/masis/itc/Ricons`; details and receipts
are in [`receipts/native-forward-ipc-projection-20261224/round22-summary.md`](../receipts/native-forward-ipc-projection-20261224/round22-summary.md).
The baseline SDK rebuilt the workspace with its stored scan rules and the
available local Potion cache: 26,170 scanned/added, zero failures, then CLI
status reported 100% coverage. Manifest SHA is
`6d8a5f2d…93bcda22`; no query was run against the active workspace after rebuild.

Baseline and candidate were then run against separate, byte-identical Btrfs
CoW clones. The ten query results were identical after excluding the expected
clone-root-specific `absolute_path`; normalized result SHA
`a18d5b50…d449fb5d`. A single 4-second cache-off pair did not show a latency
win: baseline p50/p99 343.6/860.0 ms, candidate 359.9/1274.6 ms. Candidate max
RSS was ~7% lower in that one run, which is not enough to claim improvement.

## Read-only mmap root cause and resolution

Both SDKs initially rewrote the same 20 Proxima/HNSW files on query-only runs
against disposable clones. The active rebuilt Ricons index was not queried.
`strace` attributed the writes to native `Index::open`: read-only state was not
translated to copy-on-write storage mode, so Proxima files opened `O_RDWR` and
were mapped `MAP_SHARED` with write permission. The Index-level close guard
could not prevent mapped writes.

Patch `0106-readonly-mmap-no-writeback.patch` now makes read-only MMAP opens use
`MAP_PRIVATE` and disables flush-back; `IndexMapping::refresh` and `flush` skip
persistence work in that mode. The API comment for `StorageOptions` records the
writable-COW versus read-only-discard behavior. Patch SHA-256:
`29bceb6428381a58f894bc8590313f2df3925e898c54b876df218365f3d6c0c9`.

Validation: the focused `IndexInterface.CopyOnWrite` native test passed with
byte-for-byte no-mutation assertions over Flat, HNSW and Vamana. The final SDK
passed `native/verify.sh`; an isolated query clone had identical pre/post
746-file inventory/content, and `strace` confirmed `.proxima` `O_RDONLY` plus
`MAP_PRIVATE` mappings with no `pwrite64`/`msync` writeback. Detailed receipt:
[`round22-summary.md`](../receipts/native-forward-ipc-projection-20261224/round22-summary.md);
full native test log is next to it. Patch 0106 is validated in the research
build but is not installed in the user's running `zg`/server, so future query
experiments must use an SDK built with 0106 and disposable clones.

The earlier HnswStreamer-close metadata theory was rejected: instrumentation
showed that close path was not invoked by the query; no such prototype change
is in 0106. Keep 0105 experimental: its single matched pair showed no latency
win, and no performance qualification is claimed.

## Read-only demand-paging experiment (0107; no-go for default)

After 0106 made read-only MMAP private, 468 mappings still requested
`MAP_POPULATE`, with 1,269,497,856 bytes of virtual mapping length. Experiment
patch 0107 suppressed population only for non-writeback read-only COW and
preserved writable-COW behavior. It passed the native regression and SDK symbol
checks; its trace had 468 private mappings, zero `MAP_POPULATE`, and no
writeback. Patch SHA-256:
`d5542bbe149fe819db2d771806d71fa426bebff7088b5b64f744ce3792da8a2e`.

The first order-reversed cache-off pair appeared to improve warm p50 by
36–49%, but the normal runner hashes the full 3.06 GB index immediately before
query and therefore warms the OS page cache. A follow-up used clone-local
`POSIX_FADV_DONTNEED` after the snapshot. With session cache off, 0107 vs 0106
first query was 1,448.8 vs 1,265.4 ms, warm p50 204.1 vs 293.1 ms, and sampled
max RSS 1,732 vs 1,368 MiB. With daemon-style read-session cache on, first
query was 1,219.1 vs 1,158.0 ms, warm p50 54.1 vs 50.7 ms, and throughput 27
vs 29 queries. Sampled process `read_bytes` reached 2,054.8 MiB in all four
cells. Result SHA and index content stayed identical. Host snapshots show an
unrelated agent `zg` server using ~112% CPU; measurements are directional.

Decision: **NO-GO for 0107 in the default stack**. Its cache-off warm benefit
does not transfer to the daemon-style cache-on path, cold first-query latency
regressed in both modes, and no I/O reduction appeared. Preserve the patch and
all evidence only in the Round22 receipt. See `demand-paging-validation.txt`.
Per-file attribution now finds ~1.70 GiB Arrow/IPC and 404 MiB Proxima resident
versus 11.6 MiB RocksDB. Next separate fragment recall from entity rank-row
fetch; details and safeguards are in
`findings/cold-query-read-amplification-20261224.md`. Do not start stages 2–4.


## Round26 superseding update — route-aware open and dense doc IDs

The Round22 forward-store and demand-paging findings above are historical. Since then the default patch series grew to 107 patches through 0111. Historical patch number 0107 was reused: the archived Round22 demand-paging variant is `0107-readonly-mmap-demand-paging.patch` (SHA `d5542bbe…`, off-stack/no-go); the current stack's 0107 is `0107-readonly-route-lazy-vector-open.patch`. Do not infer identity from the number alone.

“Fresh clones” in the Round22 notes meant disposable filesystem CoW copies of the already-indexed Ricons store, used for route/cache experiments; it did not mean a newly constructed index per run or a cloned source dataset. The owner had reindexed Ricons before Round22; its clone source had 746 files / 3,062,476,583 bytes. The earlier Round21 snapshot, before that reindex, was 1,151 files / 4.62 GB. Round26/27 queried the current canonical `/home/masis/itc/Ricons/.zvec-grep` directly, with no clone. The current manifest was unchanged by each run (746 files / 3,062,476,583 bytes; manifest SHA `6d8a5f2db673139320d4b511041b910119844975cb4f05542f6d71c093bcda22`).

Patch 0111 (`c5732703…`) addresses a different source of read amplification. `SegmentImpl::ensure_doc_ids_loaded()` previously scanned scalar IPC to construct the local-row/global-doc-ID map in both route modes. It now synthesizes the dense range only after persisted block metadata proves per-block contiguity, adjacency, and count; sparse/inconsistent indexes retain the original scan. The same proof gates the `doc_count` range shortcut, and the existing sparse-gap test exposed/corrected an undercount (600 vs 1,200) in the old fast path. No persisted schema changes.

Round26 on the direct current index: FTS 7/7 queries had hits and returned 10 max; vector 4/4 had hits and returned 10 max. Both native traces had zero `ipc_scan_open`; dense synthesis reproduced the prior scanned cardinalities exactly (484,922 IDs/query FTS; 499,438 vector). FTS had zero Proxima/vector-index opens after route-aware 0107; vector opened the same 20 unique Proxima files/query (about 403.8 MiB virtual mapped length). Shared candidate/result loading explains the similar fragment IPC footprint: FTS mapped 19 recall + 12 unscoped forward-store files/query; vector mapped 18 + 14. These mapped lengths are not physical-read or page-residency measurements. The runner hashes the full index before each query, warming file cache; this round attributes open/scan behavior, not cold page residency.

SDK provenance: pinned source `8f6d600db769dcabf92f7af11a8242453b7ae5bf`; built with `zvec-grep-sdk:20.04` image `sha256:ab3eaf057626627b0da43b4b663a24ccb9fbce2024bf048d99b15bf69d75ac4e`; SDK stamp `linux-x86_64-ea170c5ce9ce0fff6ae87b4bd8da0371885226e8b33cefcaa52599cbd3a9a6cd`, library SHA `56d6ea125e10fa3c418045d49941cfc30de4e57ba731cf7fc187d9c41bf53bbe`. `native/build.sh --check`, `native/verify.sh`, and the five focused native regressions pass. Evidence is in `receipts/native-dense-docid-range-20261224/round26-summary.md`.

A subsequent safe file-rank projection candidate was measured separately and reverted; details and no-go decision are in `receipts/native-file-rank-projection-20261224/round27-summary.md`. The remaining large projected row set is entity rank metadata/payload. Source audit confirms code metadata feeds symbol-aware ranking and `decode_rank_entity` validates content/fragment boundaries, so omitting either without an equivalent representation changes ranking or corruption detection.


## Round28 matched measurement for 0111 (directional)

One adjacent FTS pair used the same binary, query protocol, direct current index, and no-session-cache setting with the Round25/0110 SDK as baseline and Round26/0111 as candidate. Both returned the same first-result SHA and passed index-content checks. Baseline: 7/7 positive, first-query wall clock ~310 ms and reported `search_total` 257 ms, p50/p99 249.122/311.087 ms, 15 scalar IPC scans/query and 1,429 scan batches/query, reconstructing 484,922 IDs. Candidate: 9/9 positive, first-query wall clock ~220 ms and reported `search_total` 194 ms, p50/p99 189.532/223.363 ms, zero scans/batches, synthesizing the same 484,922 IDs from 8 metadata events/query. Total IPC mapped-length sum fell 1.558→1.453 GiB/query; unscoped fell 780.10→671.89 MiB/query. The baseline scan materialized 3.700 MiB scalar ID buffers/query while mapping the full forward-store files.

This is one paired but non-randomized run; candidate ran second and each full-index content hash prewarmed file cache. Treat the 23.9% p50 reduction as directional evidence for the scan-elimination mechanism, not cold-I/O qualification or a general speedup claim. Full receipts: `receipts/native-dense-docid-range-20261224/round28-summary.md`.
