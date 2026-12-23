# Round 9 — synthetic incremental-maintenance amplification

All fixtures were generated under `.tmp/fixtures` and removed by `TempDir`; no canonical source/index was changed. Candidate-H17 SDK was selected explicitly. Each condition ran once; timings are observations, not p50s.

| Layout / update | Changed entities | `index_optimize` | fragment optimize | update wall | Native GC observation |
|---|---:|---:|---:|---:|---|
| one file, 33 total | 33 | 291.8 ms | 195.8 ms | 520.5 ms | old seg 33/33 dead; drop |
| one file, 513 total | 513 | 306.7 ms | 205.8 ms | 591.3 ms | old seg 513/513 dead; drop |
| 16 files added in separate passes, 513 total | 33 | 251.6 ms | 187.7 ms | 457.2 ms | old seg 33/33 dead; drop |
| 16 files bulk-added together, 513 total | 33 | 57.8 ms | none | 316.0 ms | no eligible fragment compaction at low garbage |
| 4 files bulk-added together, 512 total; one 401-entity file modified | 401 | 498.8 ms | 409.0 ms | 767.1 ms | old mixed seg 512 physical / 111 live (`g=0.783`); compact one segment to 111 live docs |

`index_optimize` includes fragment/scalar flush plus any selected maintenance action. The first two conditions show the native action floor (~0.2 s here) does not grow much from 33 to 513 rows when an old segment can be dropped. The mixed-segment threshold condition is different: native GC rewrites a segment to preserve 111 live rows, and the fragment optimize stage grows to 409 ms. Bulk 16-file one-pass with only 33/513 old rows invalidated paid only 57.8 ms and did not compact; maintenance already avoids work below its current GC policy.

This makes **bulk segment locality vs incremental maintenance amplification** a concrete candidate. The full bulk path intentionally coalesces rows across files into 1,024-row/32 MiB native write windows (`storage/store/write.rs`, `BULK_INGEST_NATIVE_ROW_LIMIT`/`BYTE_LIMIT`), reducing native calls, but a large file can dominate a mixed segment and later force compaction of its other live rows. A file-local write could let the old segment be dropped, but risks more native calls, more segments, higher build cost and slower Flat queries. Do not just raise the GC threshold or defer maintenance.

## Next experiment

Run one opt-in candidate on the same 4-file/512-entity fixture: flush bulk entity/fragment windows at file boundaries only when an experiment environment flag is set. Compare initial+update latency and maintenance operation counts against `round9-gc-threshold`; verify content/search correctness. This is a temporary experiment only, not a production default. If update savings merely move a larger cost into initial build or query cost, NO-GO. If signal is positive, continue to a larger/more representative scale and query-side segment count before accepting.

## File-boundary flush candidate — NO-GO

A temporary, opt-in `ZG_EXPERIMENT_BULK_FILE_SEGMENTS=1` path flushed the Rust entity and fragment write windows after each `BulkIngestFile`, without changing the normal path. On the same 4-file fixture it passed FTS correctness (`newmarker`: 1 result; `oldmarker`: 0). However, native GC still reported `seg=0 phys=512 live=111` and compacted the same mixed segment, so Rust window flushes do not establish a native segment boundary. The one-run candidate spent 468.3 ms in fragment optimization / 553.8 ms in `index_optimize`, vs 409.0 / 498.8 ms in the bulk baseline; update wall was 817.6 vs 767.1 ms. Initial+update was 1,669 vs 1,690 ms, a ~20 ms single-run difference that is not evidence of a win. The candidate patch and raw receipt are in `receipts/round9-file-locality-candidate/`; the temporary production-path branch and test source have been removed.

Conclusion: per-file Rust flushes add calls but do not change segment topology. A native explicit seal would be required to isolate files; the existing single final fragment seal cost was ~196–259 ms in these small fixtures, before accounting for multiple seals or query overhead. Do not pursue per-file sealing without first bounding its total build and query costs. No production implementation change is accepted from this experiment.


## Evidence interpretation correction

The shorthand in the rolling state that the “threshold condition was unmatched” refers to the absence of a matched default 401-entity baseline for isolating the threshold effect; it does **not** mean the high-garbage candidate failed eligibility. The 4-file/512-entity run reported one mixed native segment with 512 physical / 111 live entities (`g=0.783`) and compacted it. The exact benefit of threshold policy versus the matched default remains unmeasured.
