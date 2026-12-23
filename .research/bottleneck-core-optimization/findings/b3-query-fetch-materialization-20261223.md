# B3 — query fetch materialization copies (2026-12-23)

## Source finding

The B1 rank-view path still moved every candidate's canonical payload through
redundant materialization layers:

1. `zvec_collection_fetch` / query result conversion deep-copied each `zvec::Doc`
   from its local result `shared_ptr` into the C wrapper (`*doc_ptr = *doc`).
2. `Doc::get_string` (`CStr` scan + owned `String`) copied the whole payload; then
   JSON decoding into `Entity` copied/allocated canonical content again.
3. B1's `load_search_rank_data` decoded full `Entity` values (including content)
   only to discard content after extracting `source_range`, metadata, and
   fragment IDs.

Native read-only IPC forward-store open also materializes the entire forward
table through Arrow `MemoryMappedFile::ReadAt`, which calls
`MemoryAdviseWillNeed` for every requested buffer. This pages the full payload
column(s) into RSS on open even before candidate rows are touched; it is the
next isolated native hypothesis, not part of this candidate.

## Candidate A — native C API move-on-conversion (NO-GO, archived)

Patch `.receipts/query-fetch-copy-20261223/native-doc-move.patch` moves
exclusively-owned local result docs instead of deep-copying. Built a host-local
SDK from `.tmp/build/round11-native-source` (`a41167ed...`). It cannot pass the
repository release `native/verify.sh` GLIBC<=2.31 gate on this host (host
gcc/glibc link requires GLIBC 2.44 and static libcrypto is unavailable), so it is
not a durable candidate.

Matched-order synthetic full/compact runs showed no isolated RSS win (compact
max RSS 460,548-462,400 KiB baseline vs 468,140-468,808 KiB with the rebuilt
library; RSS delta dominated by the rebuilt library) and noisy latency. A
32-row batch copy is not the dominant retained byte cost. Reverted from the
active native source tree; patch and receipts are retained for reference.

## Candidate B — borrowed payload fields + rank-only entity projection (kept)

Changes (`crates/zg-engine`, `crates/zg-zvec-fp16`):

- Added `zg_zvec_fp16::string_field_bytes` to borrow a zvec string field
  (`zvec_doc_get_field_value_pointer` + length) for the document lifetime.
- Added `storage::zvec::string_field_ref`; switched entity/file/directory
  decoders to borrowed fields instead of an intermediate owned payload string.
- Added borrowed decoding for entity/file records (`decode_borrowed`) so JSON
  parsing reads directly from the native-backed slice.
- Added `Entities::fetch_rank_rows` + `codec::decode_rank_entity`: validates the
  same content (non-empty text/image, UTF-8 fragment slices, fragment ranges,
  duplicate/identity fields) and builds only id/file/range/metadata/fragment IDs,
  without retaining content allocations. `load_search_rank_data` uses it.
- Regression tests cover rank/full parity on escaped text, corrupt content
  validation, fragment emptiness, and mismatched indexed identity.

## Verification and synthetic evidence

Pinned SDK: Round21 `ca6bbb04...50ff0463` (passes `native/verify.sh`); fixture
`b1-rank-view-synthetic-v1` (307 x 1 MiB, four files, 307 fused candidates, top-K
10), read-only, refresh off. Result SHA-256 `c35b24a8...c829` identical in all
runs; all 128 index file hashes identical before/after every condition.

| Compact condition | runs | max RSS KiB | user CPU s | stage interval s |
|---|---:|---:|---:|---:|
| B1 baseline binary `15126492...` | 5 | 460,548-462,400 (median 461,728) | 1.93-2.60 (median 2.25) | 1.971-2.669 (median 2.31) |
| Candidate B binary | 3 | 451,704-452,824 (median 452,608) | 1.79-1.90 (median 1.85) | 1.911-2.021 (median 1.956) |

Directional single-host evidence under load ~2.5-4: ~9.1 MiB lower max RSS
(~2.0%) and ~15-18% lower stage/user CPU on this memory-amplifying synthetic
path; run order was not counterbalanced, so this is not a representative E2E
claim. Correctness: `cargo test -p zg-engine --lib -- --test-threads=1`
(905 passed, 0 failed, 33 ignored); `cargo fmt --all --check` pass.

## Next bottleneck

Native IPC forward-store open eager paging (`ToTable` + Arrow
`MemoryAdviseWillNeed`) dominates the B1 compact RSS floor (~452 MiB vs ~309 MiB
fixture payload). Test an opt-in/read-only lazy mapped RandomAccessFile that
returns zero-copy slices without `MADV_WILLNEED`, measure on a subset query so
only touched rows are paged, and verify result/immutability parity.

## Candidate C — lazy native forward-store mmap (NO-GO, archived)

Patch `native-lazy-mmap.patch` replaced `MmapForwardStore`'s Arrow
`MemoryMappedFile` with a lazy mmap `RandomAccessFile` whose `ReadAt` returns
mapped slices and whose `WillNeed` is a no-op. Rebuilt host-local SDK from the
same tree; reverted and removed candidate SDK after measurement.

- Synthetic subset (24 fused candidates, compact): baseline max RSS
  158,672-162,468 KiB, stage 194-260 ms; lazy candidate 161,012-161,212 KiB,
  stage 182-228 ms. No RSS win; latency differences are host noise.
- Root cause: `MADV_WILLNEED` populates the page cache, not process RSS;
  baseline smaps showed only touched forward pages resident, and the subset
  already read only touched rows. Removing `WillNeed` therefore removes
  syscalls, not resident copies.
- Native source tree restored to pinned state; `libzvec.a` restored from
  `.tmp/build/libzvec.a.before-lazy`; candidate SDK removed.

## Diagnostic caveat (query timing traces)

`run-current-query-diagnostic.sh` writes `ZVEC_DISCOVERY_TRACE_FILE` stage
traces by default. `dump_stage` builds and serializes full candidate rows
inside the fusion/load/ranking timing spans, so trace-enabled receipts contain
large diagnostic overhead (4.5 MiB / 18,792 rows for 18 queries) and must not
be treated as production query cost. Runner now accepts
`ZG_MEASURE_STAGE_TRACE=0` (default remains 1 for existing receipts).
