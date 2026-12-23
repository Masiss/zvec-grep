# B1 — canonical read-only query diagnostic (2026-12-23)

**Disposition:** useful single-run attribution, not a performance baseline. The query and integrity gates passed. Do not repeat the canonical query in the current host condition.

## Scope and integrity

- Existing query workspace only: `/home/masis/itc/Ricons/.zvec-grep`; manifest SHA-256 `ff4b572cd5e1af1469ce07810642cf4e2f6f66c5a5c2ff3f3ac07ef171ef2387`.
- One `pdf export controller` query window, refresh OFF, indexing skipped, read-session cache off. The 4-second harness produced one query (4.875 s); this is a single first-call observation, not a sample distribution.
- Runtime test binary SHA-256 `96bc046120afd2a930d4f86c63d3edd1f0f7b98cbb7e14dfe8b2e80023dd152e`; `ldd` resolved `libzvec_c_api.so` to the exact Round21 SDK SHA-256 `ca6bbb043a9212400369e782344895772c3beb19641da517af42ed3c50ff0463`. Round21 dirty-close patch SHA-256 `7ff2eb46cfbe6ab27bf9eb445fb4794cd720dbce94b7be612ecad65b4b87048f`.
- `ZG_NATIVE_HNSW_NO_DIRTY_CLOSE` is not an implemented runtime setting. The effective protection is the candidate's static `if (dirty_) flush(0UL)` guard in `ChunkBroker::close`; do not claim the environment variable was honored.
- Full read-only checksum/metadata inventories read 4,621,687,217 bytes across 1,151 files before and after (9.018 s / 7.848 s). These receipts contain hashes and metadata only, not copied index content. Comparison: same file set, zero content changes, zero stable-metadata changes, zero atime-only changes; both captures stable during hashing. Model-file hashes also match. No open lock handles were seen.
- First-result SHA-256 `dbf4e6d1574a0d7e2208c71c658245af48de3d259d59a9632b2daa40685706b2`, matching both Round4 baseline/candidate and Round15. The raw result payload was created only under `.tmp/`, hashed, then removed. `stage-trace.jsonl` is 259,809 bytes / 1,044 lines and contains IDs, paths, ranges, scores and route data, not source text.
- Test passed; no HNSW dirty-close write error was logged.

## Observed query profile

| Stage | Time | Share of `search_total` |
|---|---:|---:|
| Recall | 2,695 ms | 56.9% |
| Load results | 1,782 ms | 37.6% |
| Query embedding | 185 ms | 3.9% |
| Fusion | 25 ms | 0.5% |
| Ranking | 4 ms | 0.1% |
| Search total | 4,735 ms | 100% |
| End-to-end context call | 4,874.679 ms | — |

Stage counts from this one query:

| Stage | Rows | Notes |
|---|---:|---|
| Raw route evidence | 400 | FTS 200, vector 200; 182 and 185 distinct IDs per route |
| Fused | 307 | 307 unique IDs; 93 raw evidence rows removed by within-route/cross-route deduplication |
| Loaded | 307 | Every fused candidate was materialized before final ranking |
| Ranked / grouped / selected | 10 / 10 / 10 | 297 loaded candidates (96.7%) were not returned; 30.7 loaded entities per selected item |

The result-loading stage and recall together account for 94.5% of `search_total`. Ranking itself was small. The `loaded` trace schema (no fragment ID/range fields) and pipeline branch identify this as entity-flow `rank()`, not `rank_fragments()`. Entity-flow ranking reads ID, file path, metadata and source range; fragment text is only used by the separate fragment-flow ranker. The 307 loaded candidates covered 162 paths (largest path: 15 candidates); the 10 ranked outputs covered 10 distinct paths. Source anchors: `crates/zg-engine/src/pipelines/indexed_search/pipeline/fusion.rs:248-264`; `ranking/mod.rs:66-76`; `ranking/support.rs:1-55`.

## Measurement limitations

This was a first call with trace enabled, after (not before) a full index checksum pass. The pass could warm some pages, but the index is larger than available memory. Immediately before the query, the host had 2.7 GiB MemAvailable and 4.8 GiB swap in use; memory PSI avg10 was 1.79% some / 1.64% full and I/O PSI avg10 1.83% some / 1.22% full. `qmd embed` was using about 26% CPU on a 20-CPU host. The test process recorded 4.42 GB `read_bytes`, sampled PSS up to 1,604,875 KiB and VmSwap up to 50,552 KiB; `/usr/bin/time` reported 5.02 s wall, 0.90 s user, 23.56 s system, 486% CPU, and 1,619,276 KiB maximum RSS. These counters are useful scale evidence but are not an isolated attribution of index bytes.

Thus candidate counts, query result and integrity evidence are strong; stage timings are one host-contended, trace-on first-call observation. They must not be presented as clean baseline latency or compared directly to warm-query measurements. Historical Round4 warm-query p50s (cache off 399.4 ms; cache on 34.9 ms) are a separate condition. Round4's projected-doc-ID plus lazy-full-table candidate was NO-GO (cache-off slower by about 5%, sampled PSS about 96% higher); it must not be repeated.

## Competing mechanisms and selected implementation experiment

1. **Bounded rank-view streaming with top-K hydration (selected, experimental).** The current entity-flow loads 307 complete `Entity` values before ranking only 10. Process full, validated entities in small batches (predeclared max 32), retain only exact rank inputs (ID, file/path, metadata, source range) plus evidence-owner validation state, then run the existing ranking semantics and hydrate complete `SearchHit`s only for the selected 10. This does not reduce bytes read or skip payload validation; it targets simultaneous content/fragment retention and may add a small top-K refetch. No public contract, persisted format, ranking formula, or native SDK change. Fragment-flow stays on the existing path. Acceptance: exact IDs/order/scores/ranking+context trace and final result hash; same malformed/missing/ownership failure behavior; no regression in existing fragment-flow; full entity residency is bounded to at most 32 during rank loading and 10 for final hydration. Keep only if a matched synthetic 307-candidate fixture shows at least 20% lower process max RSS and no more than 10% end-to-end latency regression. No speed claim without matched evidence.
2. **True native row/field-selective IPC access.** Current pinned source `mmap_forward_store.cc:96-104` calls `RecordBatchFileReader::ToTable()` at `open_ipc`, then `fetch_ipc` reads selected rows/columns from the full `table_`. A materially different candidate would retain the IPC reader/mmap and materialize only requested record batches/rows/fields (using existing document IDs), avoiding eager full-table access. This changes no persisted format, but requires native patch/build and has locator-memory, random-page-fault, Arrow-buffer-lifetime and end-to-end recall/load risks. It must not retain a doc-ID projection alongside later full `ToTable()`; that was the rejected Round4 design.
3. **Read-session cache reuse.** Retaining existing native readers/index handles amortizes repeated open/recall work rather than eliminating first-call work. Historical Round4 warm-query p50 was 399.4 ms cache-off vs 34.9 ms cache-on (about 11.4x), a distinct mechanism and strong motivation for investigation. It does not address a first call, and full-index retained-memory impact is unqualified. Do not change the product default or cache policy from this evidence alone.

The selected rank-view candidate still full-decodes every entity in bounded batches, preserving current `Entity::new` validation and all fragment/ownership checks; it must not rely on metadata-only payload parsing because source range is inside the `payload` JSON with canonical content (`storage/entities/mod.rs:358-364`). The internal rank candidate needs only ID, file ID/path, metadata and source range; `rank_fragments()` remains unchanged because it has exact-text dependencies. This trades a few bounded fetch batches and a top-K reload for lower retained content memory. It is an implementation experiment, not an accepted optimization yet.
**Next:** implement one bounded rank-view experiment on entity-flow only, with exact failure-path parity and the predeclared synthetic RSS/latency gate above. Recheck resources before compiling; keep canonical index read-only. If the candidate fails, revert it and mark B1 unresolved/constrained; then use the reserved B2 synthetic maintenance probe rather than beginning another query hypothesis.
