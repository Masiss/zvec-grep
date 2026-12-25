# 0124 — Zero-copy IPC bodies reduce sparse selected-row page-in

**Date:** 2026-12-25 09:25 +0700
**Status:** Accepted as a structural I/O reduction for the mmap IPC fetch path; no end-to-end latency claim.

## Result

Arrow's projected IPC reader was copying the projected body ranges into fresh
buffers before the engine selected its requested rows. With scattered row IDs,
that materialized almost every projected field buffer from every visited batch,
even though only a small output was retained. For a memory-mapped IPC body, the
reader can instead keep a zero-copy mapped slice alive and let the existing row
selection materialize only the requested values. `MADV_RANDOM` is also needed:
with normal mmap advice, kernel readahead still made the whole synthetic file
resident.

The controlled synthetic probe used eleven separately generated 54,278,354-byte
IPC files per condition. Each query selected 200 scattered rows across all 32
batches and four projected columns. Every run began with zero resident file
bytes. The projected batch buffers totalled 20,447,488 bytes; the selected
output buffers totalled 62,408 bytes. Exact entity/file IDs and metadata/payload
strings were checked for every selected row in all eleven files.

| Path (same sparse selection) | Median `read_bytes` delta | Median resident delta | Major faults (batch + output) |
| --- | ---: | ---: | ---: |
| Body-copy + `MADV_RANDOM` | 20,594,688 B | 20,594,688 B | 5,027 |
| Zero-copy + `MADV_RANDOM` | 2,998,272 B | 2,998,272 B | 731 |
| Zero-copy + normal advice | 54,280,192 B | 54,280,192 B | 16 |

Thus zero-copy plus random advice used **6.87× fewer** physical read bytes and
resident bytes than the matched body-copy control. Normal advice on the
zero-copy path read/resided in about **18.10× more** bytes than random advice.
The copy path with `WILLNEED` suppressed but random advice retained still read
20,590,592 bytes in the batch phase: suppressing prefetch alone did not remove
the body materialization. The candidate still touched more bytes than the
62,408-byte output because page granularity and scattered selections span
multiple pages; the result is not “output bytes only.”

## Implementation and verification

- `native/patches/0119-zero-copy-ipc-body-random-fetch.patch` adds an Arrow
  `MemoryMappedFile::ReadAtNoPrefetch` path and returns a mapped body slice from
  projected IPC reads instead of allocating/copying the selected body ranges.
  Non-mmap readers retain the existing copy fallback.
- `native/patches/0120-threadsafe-scoped-mmap-advice.patch` scopes
  `MADV_RANDOM` around mmap IPC open/fetch work. A mutex-protected active-user
  count keeps one concurrent fetch from restoring `MADV_NORMAL` while another
  fetch on the same mapping is still active.
- The native `mmap_store_test` suite passed **45/45**, including the added
  projected-read/full-table-laziness, single-row, and concurrent sparse-fetch
  assertions. Receipt:
  `receipts/0124-selected-row-residency-20261225/native-cpp-tests-final-retry/`.
- Docker native build and `native/verify.sh` passed. Final library SHA-256:
  `4f167fe25f177fb0b0ebfb4ab80bbe90f1461b8dfbd569dc0bdbcac0126f996f`;
  SDK stamp: `linux-x86_64-bc13922932a1af6e7da594fccb8d1cb4f3b32cfccbd74391266c5dbc36efb321`.
- A guarded, read-only canonical query used the same source HEAD, manifest
  (`6d8a5f2d…`), query, test binary, and disabled app read-cache/tracing for
  baseline SDK `round40` and the candidate SDK. Both produced the same retained
  first-result hash (`f45455b3…`) and 10 hits per query; the 4-second windows
  returned 13 baseline vs. 14 candidate queries. The canonical manifest/index
  and lock-file metadata were unchanged. Warm p50 was 220.0 ms vs. 225.5 ms;
  the counts and single samples are not a matched performance experiment. The
  candidate's process reported zero filesystem input after the baseline had
  warmed the OS page cache. No end-to-end improvement is claimed.

The probe and full receipts are under
`receipts/0124-selected-row-residency-20261225/`; the synthetic harness is under
`.tmp/probes/ipc-selected-row-residency/`.

### Targeted-cold canonical follow-up

A guarded read-only pair ran after a low-pressure window. Only the 31 scalar IPC
files actually touched by the prior query trace were targeted (1,559,608,822
bytes total); before each condition the helper applied `POSIX_FADV_DONTNEED`
and `mincore` verified **0 resident bytes**. It did not evict vector-index
files or use global `drop_caches`. No target file was open in another process.
The query manifest and index/lock metadata were identical before and after both
runs, and the first-result SHA-256 matched in both conditions.

| Condition | `/proc` process `read_bytes` | Target IPC resident bytes after run | Major faults | Query p50 |
| --- | ---: | ---: | ---: | ---: |
| Round67 baseline, 10 queries | 1,117,216,768 B | 689,895,940 B | 4,361 | 303,148.5 us |
| Round68 candidate, 11 queries | 33,841,152 B | 33,841,152 B | 8,251 | 277,635 us |

The **20.39x lower resident footprint in the specifically targeted IPC files**
is direct evidence that the candidate leaves substantially less projected body
materialized. Do **not** attribute the 33.0x process `read_bytes` difference or
the p50 difference to this patch: the baseline run also faulted vector-index
pages that remained warm for the candidate, although the scalar IPC files were
re-evicted before the candidate. Candidate random access also incurred more
major faults while transferring fewer bytes. The 10-vs-11 query counts and one
run per condition are not a latency experiment. The synthetic matched probe
remains the clean physical-read comparison (6.87x fewer bytes).

The first attempt (Round65) was a guard-only abort before any query because the
wrapper supplied a full HEAD where the diagnostic runner expects a 12-character
prefix. The corrected Round67/68 runs passed. Receipts are under
`receipts/0124-selected-row-residency-20261225/cold-canonical/`.

## Next

Keep this patch as a research candidate for the memory-mapped sparse fetch path.
The targeted-cold check supports reduced IPC materialization, but does not
isolate total physical reads from vector-index cache state or establish a
latency gain. Continue the separate Flat exact-scan investigation: this change
does not reduce vector-scan work, and the previous allocation-reuse and
batch-kernel probes had no repeatable wall-time benefit.

A new, unmeasured source-level lead is the full-heap loser path. After the
heap fills, `ailego::Heap::emplace` constructs an `IndexDocument` before
comparing its score with the root; `IndexDocument::operator<` compares only
score. Source audit found `IndexDocumentHeap` uses the default
`std::less<IndexDocument>` comparator (no setter/custom-comparator constructor),
while its threshold check occurs before forwarding to the base heap. A strict
`score < front().score()` precheck therefore appears equivalent for full heaps
and preserves equal-score behavior, provided the existing `score <= threshold_`
check remains first. Add direct parity tests for ties, threshold boundaries and
non-finite scores before measuring. This is a hypothesis, not an accepted
change or performance claim.
