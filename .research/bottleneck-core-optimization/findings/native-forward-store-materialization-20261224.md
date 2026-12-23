# Native forward-store materialization revalidation (2026-12-24)

This revalidates, rather than replaces, the open native-storage lane in
`b1-query-diagnostic-20261223.md`, `b3-query-fetch-materialization-20261223.md`,
and `canonical-storage-amplification-20261223.md`.

## Identity and baseline

- Worktree is clean before this note on branch
  `research/bottleneck-core-optimization-20261223`, HEAD `1b271dde80f9d8ef4a70512209250e75b16d9185`;
  `git show 8401c69d..1b271dde` confirms it only records research evidence.
  Main remains `da31f436` with pre-existing changes untouched.
- Pinned native source: `8f6d600db769dcabf92f7af11a8242453b7ae5bf`.
  Round21 SDK SHA-256:
  `ca6bbb043a9212400369e782344895772c3beb19641da517af42ed3c50ff0463`.
  It passed `native/verify.sh` and its runtime library path was resolved, but
  its custom `.stamp` (`round21-hnsw-clean-close-dirty-guard`) fails the normal
  `native/build.sh --check`. Round21 included the one-off HNSW close-guard patch
  SHA `7ff2eb46…b87048f`, explicitly saved under its receipt and **not** in
  `native/patches`; do not silently treat it as part of the normal patch stack.
- The checked-in patch inventory currently has 100 patches ending at 0104;
  `native/README.md` still says 86 and needs a separate doc update if the stack
  changes. A matched new IPC experiment should build baseline and candidate
  against the same normal stack (and not mutate the Round21 SDK).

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

## Candidate boundary

Use projected readers for normal IPC scan and fetch, derive batch row counts
from a one-field reader, retain no table on open/fetch, and reserve full
`ToTable()` for explicit `get_table()` callers. Keep schema order, row order,
duplicate IDs, LOCAL_ROW_ID behavior, irregular batch boundaries, and error
propagation. First add focused native tests (including out-of-order projected
fields and lazy full-table fallback), then build/reprofile against a matched
normal-stack baseline. No performance claim until valid result/index equality
and resource evidence pass. Lazy projection necessarily defers validation of
unrequested payload buffers; assess and document that error-surface tradeoff
rather than claiming it is unchanged.
