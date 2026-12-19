# Code-outline fix and clean E2E baseline — 2026-12-20

Source revision: `7fc3b8ce55f8053d1d01eab4cdc1c72df99b8c6d` on `main`.
Supersedes the measured baseline in [`post-reset-e2e-baseline-20261219.md`](post-reset-e2e-baseline-20261219.md),
which exposed the pre-existing JS/TS duplicate-entity failure and is retained as historical evidence.

## Correctness fix and cardinality

`code-outline` assigned one declaration range to each binding in JS/TS destructuring and
multi-declarator declarations. The extraction adapter narrowed duplicate ranges for C/C#/Go/Java
but not JS/TS, so `EntityId = f(content, source_range)` collided at the validator.
Commit `7fc3b8ce` extends the existing duplicate-range narrowing to JS/TS (only when ranges
actually collide after trimming `export`); it does not disable validation or deduplicate IDs.
Regression coverage and the 10 previously failing files passed; full repository checks passed.

Clean full indexing now reports **13,911 scanned, 13,911 added, 0 failed, 0 pending, 287,823
entities**. The earlier 398,412-entity cardinality belongs to the prior extraction implementation;
code-outline deliberately emits structural declaration/symbol entities rather than the old
parser's wider set. No file coverage was lost: all 13,911 eligible files indexed successfully.
The exact per-category difference was not reconstructed against the retired parser, so the lower
count is characterized as intended extraction granularity, not an unverified promise to reproduce
the old count.

## Measurement identity and conditions

- Workspace: full clean HIS_EMR clone at `ceadcafd`, 45,854 regular files, clean Git state;
  copied without the production `.zvec-grep`; path `.../code-outline-duplicate-fix-20261220/dataset-hisemr-clean-full`.
- Binaries: `zg` SHA-256 `564bc062…c629`, harness SHA-256 `21b1cb15…7513`, built in release from `7fc3b8ce`.
- Qualified SDK: SHA-256 `1e80a44b…a6e3`, pin `8f6d600d…`, 86-file patch bundle `d5791466…`.
  HNSW T0-only measurement copy: SHA-256 `4d8de1af…e5d8`, same patch stack with five
  `zvec_core` HNSW TUs rebuilt with `-DZVEC_HNSW_T0=1`; production SDK unchanged.
- Toolchain/host: rustc 1.98.0, Linux 7.3.7, 20 logical CPUs `0-19`, model
  `local/potion-code-16m-v2` (256d), CPU device, default HNSW, no Flat experiment.
- Host was shared/noisy: index load average 3.17 before, 16.45 after; query phases 2.55–3.09.
  Disk 93% used (35 GiB free at start). Thread sampler 200 ms, process/host sampler 1 s,
  `iostat` start/3 s/end. `index-resource` phase2 counters and `M4_NATIVE_WRITE_PROFILE` enabled.

## Indexing result

Process: **61.45 s wall**, **670.64 s user + 11.13 s system = 681.77 s CPU**, max RSS
**1,830,880 kB**. Minor/major faults 1,120,307 / 313. `rusage` I/O: 2,320,568 read blocks
(512 B), 5,000,280 output blocks; `/proc` read_bytes **1,188,130,816**, write_bytes
**2,560,143,360**. Index footprint **1,861,553,997 B**; `TMPDIR` scratch empty. PSS was not
captured for this process; swap traffic was zero in `rusage`.

Engine additive timings (wall sums over invocations; not exclusive or additive across parent/child):
`index_prepare` 14.161 s, `index_embedding` 13.121 s (310,327 requests; 341,034 rows including
24,658 cross-file duplicate references), `index_streaming` 36.110 s, `index_commit` 64.660 s
across 838 concurrent bulk commits, `index_optimize` 22.517 s (`index_forced_seal_fragments`
21.531 s, scalar seal 0.473 s). Pipeline wall critical path: scan/diff ~1.36 s, streaming
ingest 1.36→37.48 s (36.11 s), finalize 37.53→60.10 s (~22.6 s), publish/close remainder.

### CPU attribution (no double-counting)

| Work bucket | CPU-s | Share | Scope/basis |
|---|---:|---:|---|
| HNSW bulk-builder T0 stages | 554.93 | 81.4% | exclusive per-thread stage scope; nested stages suppressed |
| Model compute pool | ~41.2–41.8 | 6.0–6.1% | 12 `zg-model-compute-*` threads in 200 ms samples; remainder of process CPU after thread trace |
| Native ingest FFI (`ffi_staging_upsert`) | 32.643 | 4.79% | parent timer; contains staging children |
| Native FTS finish (`fts_finish`) | 10.163 | 1.49% | separate seal timer; not nested in ingest FFI |
| Trace-attributed RocksDB threads | 17.605 | 2.58% | thread interruptions; background work concurrent with ingest |
| Remaining process CPU | 25.22 | 3.70% | Rust extraction/encode/prepare, unscoped runtime work, syscall/short-thread remainder |

The HNSW T0 total covers builder work only; builder OS-thread traced CPU is ~567.3 s
(12.4 s outside T0 scopes). `Zg` thread trace captured 640.0 s CPU across exited threads;
process-minus-trace gap ~41.8 s agrees with the persistent model compute pool. RocksDB and
remaining rows must not be added on top of the T0/FFI rows as if nested, and remaining includes
cross-cutting sys/kernel time.

Native ingest parent `ffi_staging_upsert` includes 5,063 calls. Its largest inclusive children:
`staging_prepare` 17.041 s (FTS prepare 13.905 s = tokenize 5.986 + group 7.202; scalar 1.038;
vector 2.083), `collection_lock_held` 13.753 s (staging dispatch 13.167 s), validate 0.912 s.
Dispatch includes forward batch 4.166 s (build 2.181 + write 0.462), FTS batch 3.785 s
(accumulate 3.557), scalar 2.113 s, vector 0.693 s, rollover/flush ~1.25 s. These are
overlapping parent/child inclusive timers; do not sum with each other or with the parent.
`fts_finish` 10.163 s includes merge 8.396 s, finish batch write 4.866 s (nested overlap),
sort 0.106 s; three spills took 2.223 s and wrote 243.5 MiB.

Rust phase2 `bulk_store_encode_write` accounts for 36.403 s CPU over 838 events:
`fragment_write` 28.546, `entity_write` 3.627, `fragment_prepare` 2.364, `entity_encode` 1.597,
owners 0.269. `entity_write` + `fragment_write` (32.173 s) correspond to the native FFI
32.643 s parent; do not add Rust and native totals.

### HNSW T0 exclusive stage CPU

| Stage | CPU-s | Workload counters |
|---|---:|---|
| `bulk_l0_prune` | 402.801 | 2,777,029,533 neighbor pairs |
| `bulk_l0_candidates` | 86.143 | 341,034 entries |
| `bulk_l0_distance` | 44.717 | — |
| `bulk_medoid_assign` | 19.150 | 7,051 entries |
| `bulk_upper_candidates` | 0.925 | 7,051 entries |
| `bulk_upper_prune` | 0.754 | 13,235,882 pairs |
| `bulk_upper_distance` | 0.237 | — |
| `bulk_l0_repair` / `bulk_upper_repair` | 0.201 / 0.004 | — |
| **Total** | **554.933** | 3,482,183,179 pairs; 523,435,216 fetches; 721,195 batch calls |

## Query and context checks

Both query phases used the same qualified binaries and returned 10 non-empty ranked snippets.
Context output for `bệnh nhân` was source-backed and included file/line and symbol scopes.
Query thread trace revealed ~3.0–3.1k short-lived threads per context query (252,315 over
81 no-refresh queries; 68,591 over 22 default-refresh queries), mostly children of two
`tokio-rt-worker` threads. Their exact subsystem origin was not identified; trace overhead
is therefore an unresolved measurement/performance item, not attributed work.

| Phase | Queries | Wall | CPU user+sys | max RSS | Steady p50 / p99 | Read bytes |
|---|---:|---:|---:|---:|---:|---:|
| `refresh=Off` steady | 81 | 30.20 s | 21.76 + 16.49 = 38.26 s | 1,669,228 kB | 302.2 / 416.8 ms | 987,291,648 |
| default refresh | 22 | 31.45 s | 27.83 + 5.98 = 33.82 s | 1,665,696 kB | 1,363.2 / 1,532.5 ms | 509,480,960 |

`refresh=Off` first query was 839 ms; default first query 1.524 s. Default refresh's extra
~1.06 s/query is the refresh/freshness path over the same workspace, not a change in ranking.
These are single-run, shared-host latency observations, not a latency guarantee.

## Incremental and deletion verification

- Add: one unique probe document indexed incrementally (`1 added, 0 failed`, 1 entity,
  engine duration 1.812 s; process wall 3.28 s, CPU 3.18 s, max RSS 728,176 kB). Coverage
  reached 13,912/13,912; `--status --check-ready` passed; lexical probe returned the file #1.
- Delete: probe removed and reconciled (`1 deleted, 0 failed`, engine duration 1.522 s;
  process wall 4.02 s, CPU 3.99 s, max RSS 654,464 kB). Coverage restored to 13,911/13,911;
  `--status --check-ready` passed; lexical probe returned `No matches.`; workspace Git clean.
- Incremental runs were verification only and were not mixed into the fresh-index performance
  numbers above.

## Evidence and limits

Raw evidence: `/home/masis/.cache/zvec-grep/code-outline-duplicate-fix-20261220/` (`run/index`,
`run/query_no_refresh`, `run/query_default_refresh`, `run/incremental_add`,
`run/incremental_delete`, `receipts/`, `tools/`, `t0-sdk/`). Earlier failed attempts
(stale-source guard, wrapped workspace, wrong CLI syntax) remain in receipts; the final
E2E runs above are the clean full clone after correctness verification.

Limits: single run; noisy shared host; no PSS capture for index; hardware perf counters,
off-CPU lock wait stacks and syscall-level attribution not captured; query short-thread origin
unresolved; no production install/restart or index mutation of the live service.
