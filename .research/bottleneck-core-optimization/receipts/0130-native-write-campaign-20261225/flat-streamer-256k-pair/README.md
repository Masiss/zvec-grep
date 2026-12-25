# FlatStreamer segment reservation: 4 MiB vs 256 KiB

Scope: Potion Code 16M v2 / Model2Vec / CPU; synthetic 127-file/1,213-entity and 4,300-file/43,013-entity workspaces; full index followed by six-file add, modify and delete. All mutation stayed under `.tmp/`; no production/canonical index was modified.

## Build labels and correction

The first directory named `candidate-256k` is **not** a 256 KiB build. Its wrapper called `native/build.sh`, which reset the COW source to the pin/patch stack and restored the 4 MiB constant before compiling. Treat it as a 4 MiB control (SDK SHA `10a642d2fdf32c9f4a758c7b7d4f78972c804b0a7b186cd451b195d34e96cb09`). The actual candidate was later compiled incrementally from that reset source without invoking the reset wrapper; `effective-candidate-256k` uses SDK SHA `38f01349bb8a9112c40d8e54301437004034b2802d9af3c8f99723202f101737`.

`baseline-4m` is an earlier, separately instrumented diagnostic build (native timeline contains extra `segment_finalize` events) and is **not** used in the matched A/B calculations. The valid pair is `candidate-256k` (4 MiB control) vs `effective-candidate-256k` (256 KiB), repeated once counterbalanced in `repeat2-*`; both valid pairs have the same 309 native-profile events per corpus and identical native write counters/work counts.

## Mechanism and disk results

`FlatStreamerEntity::adjust_segment_size` clamps the configured size to at least one block and page-aligns it. `alloc_segment` appends `meta_.segment_size`; `IndexMapping::append` extends the file with `truncate` and records the segment's padding/capacity. The default therefore controls reserved capacity, not document/vector work. The 256 KiB change leaves the entity/file/directory components unchanged and reduces `index/fragments_bf8b` logical growth:

| Operation | Corpus | 4 MiB net growth | 256 KiB net growth | Difference |
|---|---|---:|---:|---:|
| Initial | 1,213 entities | 9.182 MB | 5.758 MB | −3.424 MB (−37%) |
| Initial | 43,013 entities | 133.875 MB | 131.614 MB | −2.261 MB (−1.7%) |
| Add 6 files | either corpus | 5.615 MB | 1.683 MB | −3.932 MB (−70%) |
| Modify 6 files | either corpus | 5.487 MB | 1.555 MB | −3.932 MB (−72%) |
| Delete 6 files | either corpus | 0.129 MB | 0.129 MB | no change |

The key artifact is a short-lived `.proxima` file: 5,263,360 bytes at 4 MiB vs 1,331,200 bytes at 256 KiB (−3,932,160 bytes). For the large initial index, the main `.proxima` file was 26,193,920 vs 23,932,928 bytes. The 4 MiB reservation was therefore a real persisted-capacity overhead, especially for small/new fragments; the larger corpus has a smaller net saving because more of its payload fills the index.

This does **not** establish less physical I/O. Process `write_bytes` is mixed and largely unchanged: e.g. six-file modify medians are 26.38 vs 26.53 MB (small) and 26.30 vs 26.01 MB (large). `IndexMapping::append` uses file truncation for capacity; it does not explain the separate 18–26 MB process-write counter. Attribute that counter to storage files/syscalls remains open.

## Matched latency (two runs per variant; single shared host)

Values below are median engine time across two counterbalanced runs; each underlying value is retained in the JSON receipts. They are not enough to claim a latency improvement:

| Operation | Corpus | 4 MiB | 256 KiB | Change |
|---|---|---:|---:|---:|
| Initial | 1,213 | 809 ms | 866 ms | +7.0% |
| Initial | 43,013 | 3,945 ms | 3,534 ms | −10.4% (high variance) |
| Add | 1,213 | 214 ms | 213 ms | −0.3% |
| Add | 43,013 | 223 ms | 236 ms | +6.1% |
| Modify | 1,213 | 398 ms | 423 ms | +6.4% |
| Modify | 43,013 | 415 ms | 429 ms | +3.4% |
| Delete | 1,213 | 327 ms | 319 ms | −2.6% |
| Delete | 43,013 | 334 ms | 321 ms | −3.7% |

The small initial-index gate (≤730 ms) and large initial-index gate (≤3.140 s) remain unmet. The operation-to-operation spread is large enough that the apparent large-index improvement is not attributed to the segment-size change. Native write-profile work counters are identical between the valid control/candidate. In the first valid large-corpus pair only, `staging_write_total` was 2.292→2.304 s, `fts_finish_merge` 394→409 ms, and `forward_batch` 455→453 ms; second-pair timing differed, so see the finding for two-run medians. FTS prepared 1,755,479 tokens / 1,047,615 terms, wrote 86.0 MB in finish batches, and estimated a 31.9 MB final buffer; forward staging accounted for 125.0 MB of appended doc memory and 69.7 MB of evicted record-batch bytes. No work counter or batch count changed with 256 KiB. Native profile spans overlap and should not be added.

The second lifecycle pass's thread sampler emitted one `ProcessLookupError` while reading a disappearing `/proc/<pid>/task` entry at process exit. Engine/MCP times, process I/O counters, index inventories and search results were recorded; per-thread attribution from that pass is not used. A third initial-only pair using the official SDK is retained under `repeat3-initial-only/` for correctness/build provenance but excluded from latency comparison: the recorded host state showed load average 2.8–4.5, the installed `zg-2c93560` daemon at ~109% CPU, and other active processes; its full-index times were 1.53/6.98 s (candidate) and 1.11/5.11 s (control), far outside the earlier spread. This is direct evidence that the shared host was unsuitable for the extra timing pair, not a candidate result.

## Correctness and read guard

- Candidate indexes survived daemon shutdown/restart; MCP responses reported `freshness: fresh`.
- All eight candidate post-restart canary response texts matched the 4 MiB control exactly. Add/modified markers were present; old/deleted markers were absent. The large modified path uses `component_00003.rs` (the earlier checker expected the small-corpus 3-digit path; raw result itself was correct).
- A 4 MiB-default SDK reopened both 256 KiB-written workspaces and found the add/modify markers.
- Interleaved same-daemon warm query guard (8 samples per index, same 256 KiB SDK): 1,213-entity p50 26.5 ms (4 MiB) vs 24.6 ms (256 KiB); 43,013-entity p50 36.3 vs 34.6 ms. This is only a no-regression guard, not a read-side optimization or a general query-speed claim.
- Native SDK verification passed. The official pin-and-patch build/check for patch `0121-flatstreamer-segment-reservation-256k.patch` passed; SDK SHA is `38f01349bb8a9112c40d8e54301437004034b2802d9af3c8f99723202f101737`, identical to the directly compiled candidate. The build emitted existing warnings in untouched upstream files (`-Wshadow`, `-Wreorder`, unused parameters, initializer/variadic-macro warnings); none were in the changed `flat_streamer.h` line. See `promoted-native-build.log`, `promoted-sdk-sha256.txt`, and `promoted-source-size.txt`.

## Disposition

Promote 256 KiB as a **persisted-capacity reduction**, not as a demonstrated latency optimization. It materially lowers fragment index size, has no observed query-result or warm-query regression, and the old default SDK can read the new format. It does not reduce process write bytes consistently and does not close the full-index latency gates. The broader native write-path campaign remains open; next work must target measured finalize/FTS/forward/commit costs without deferral, and obtain per-component physical-write attribution before claiming reduced physical I/O.


Cleanup: after archiving the third-run evidence, removed only the two repeat3 synthetic scratch workspaces (221,356,572 and 215,671,424 logical bytes) and temporary patch-check folder (13,531 bytes). Raw receipt outputs and all referenced SDKs were preserved. Filesystem available space increased by 224,616,448 bytes. Exact paths and the open campaign status are in the finding and `STATE.md`.
