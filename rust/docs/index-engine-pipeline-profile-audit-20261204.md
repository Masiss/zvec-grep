# Index engine pipeline profiling — audit record and measurement plan

Date: 2026-12-04
Scope: Rust engine (`rust/crates/zg-engine`) on `main`; Ricons corpus (`~/itc/Ricons/` copy).

> Erratum (2026-12-06): the `index_peak_rss` conversion in §6.1 is
> `2,819,702,784 B = 2.626 GiB`, not `2,626 GiB`. This report was recovered
> from the archived worktree bundle; its original SHA-256 was
> `5e7644deb1438959bcd4225bb5d2c6b0c1c363af9426b104ef407be839dc2d6d`.

This document first records the earlier audit evidence, then the source state used
for the new per-stage measurement. It is deliberately separate from `main` so the
profiling changes do not mix with production code.

## 1. `main` vs the audit worktree

| Item | Value |
|---|---|
| `main` | `e783d59425f6ee339cdaedd4f772f01c2241dfb0` |
| audit worktree HEAD | `481721d2fb76979b8009c144fdb12270c4651149` |
| audit worktree path | `/home/masis/src/zvec-grep-upstream-audit-20261201` |
| ancestry | audit HEAD is an ancestor of `main`; `main` is 17 commits ahead |
| tree diff (`audit HEAD..main`) | 21 files, +1,318 / -58 |
| uncommitted audit diff | 13 files, +961 / -64 |
| exported audit patch | `/home/masis/src/zvec-grep/.tmp/audit-instrumentation-20261204.patch` (`8bea8bd7…`) |
| checked-in copy | [`receipts/pipeline-profile-instrumentation-20261204.patch`](premerge-recovery-20261204/receipts/pipeline-profile-instrumentation-20261204.patch), same SHA-256. It applies to current `main`, but it does not include the unmerged `ascii_wordpiece` module, so it compiles only on top of `feat/ascii-wordpiece-20261205`. |

Conclusion: the audit worktree is not a separate upstream line. `main` contains
the audited engine work (including the zvec 0.8.1 WAL/state fix and the merge
commits), plus 17 later commits. The audit worktree's uncommitted instrumentation
is **not** on `main`; the tree diff is a mixture of newer `main` changes and that
instrumentation, not a clean subset.

Audit receipt provenance:
- `L-index-instrumentation-bottleneck-20261202.md`
- `FOUR-WAY-INDEXING-BOTTLENECK-TRIAL-20261203.md`
- `IE-indexing-efficiency-optimization-20261202.md`
- `K-status-latency-and-index-bottleneck-20261202.md`

All are under `/home/masis/src/zvec-grep-upstream-audit-20261201/.tmp/receipts/`.

## 2. Earlier audit results (recorded, not re-measured)

### 2.1 Instrumented cold runs (`L` receipt)

Two cold runs each, fresh corpus, default Potion configuration, isolated runtime.
Stage CPU is summed across concurrent work; stage wall can overlap.

| Corpus | Files / entities | Pipeline wall | Process CPU | Peak RSS | Embedding wall / CPU | Prepare wall / CPU | Commit wall / CPU | Optimize wall / fragment tail |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Rust | 496 / 6,560 | 30.81 s | 62.53 s | 588.8 MiB | 41.39 / 37.80 s | 5.56 / 3.73 s | 6.78 / 6.62 s | 3.02 / 2.76 s |
| C# | 822 / 15,045 | 71.93 s | 145.28 s | 758.6 MiB | 90.58 / 83.10 s | 12.40 / 7.90 s | 16.48 / 16.15 s | 6.19 / 5.82 s |

C# prepare was dominated by extraction (7.07 s measured CPU). C# commit was
dominated by native write (10.73 s CPU) and manifest readback (4.84 s); publish
was 0.76 s. RSS stayed below 759 MiB on these small corpora.

Measurement limit recorded by that audit: `thread_cpu_micros` covers the dedicated
model worker plus the indexing future, not every tokenizer/native helper thread.
Stage CPU therefore does not sum to process CPU. Use process CPU as the total and
stage CPU as partial attribution.

### 2.2 Four-way experiment (`FOUR-WAY` receipt)

The experiment varied (a) bounded/deferred vector-index merges and (b) skipping
manifest vector readback on the fresh commit path. Findings:
- Bounded/deferred merges reduce incremental CPU/wall, but grow disk quickly,
  create a large compaction memory spike, and can change query order/membership
  before compaction. No production policy was implemented.
- Skipping model-vector readback on the fresh path is measurable but experimental;
  it changes the durability/verification contract.
- The recommendation was to measure embedding concurrency first, then revisit
  commit batching and the fragment tail with a bounded policy.

### 2.3 Native fragment-optimize attribution

On the small corpora, native fragment optimize consumed 54–62% of process CPU and
93–97% of finalization CPU. Inside the HNSW merge, roughly 51% was FP16
`batch_dist`, 23% traversal, and 23% pruning. This is why a small changed-file set
can still pay an O(index-size) tail.

## 3. Ricons baseline already measured

Source/binary: `main e783d594` exported with `git archive`, debug binary
`d1c4db98…`, zvec 0.8.1, Potion code 16M v2 (256d),
`--embedding-concurrency 1`.

| Run | Files / entities / fragments | Wall | Peak RSS | `index_optimize` |
|---|---|---:|---:|---:|
| G0 cold | 16,848 / 641,709 / 732,907 | 33m 54.9s | 3,117,060 KB = 3,117 GB | 64.54 s (fragments 63.55 s) |
| cold repeat | same | 35m 49s | 2,503,748 KB = 2,504 GB | 68.85 s (fragments 67.96 s) |
| incremental, 1 file | 1 modified / 16,847 unchanged | — | 2,032,732 KB = 2,033 GB | 37.09 s |

Peak values in this table are quoted as the original receipts' raw
`/usr/bin/time` KB divided by 1e6; in GiB they are 2.972, 2.387, and 1.938 GiB
respectively.

Index composition (fragments collection): HNSW `685 MB`, FTS `571 MB`, scalar
`~558 MB`; entities collection `688 MB`. The cold run's peak stage was
`index_optimize_fragments`; RSS before optimize was 1,486,124 KB and the optimize
delta was +1,013,524 KB. The incremental run repeated the same O(index-size)
optimize tail for one changed file.

Code path:
- every file write marks `needs_optimize = true`, `dirty = DIRTY_ALL`
  (`storage/store/mod.rs:945-946`);
- `finalize_writes_detailed()` calls `fragments.optimize()`
  (`storage/store/mod.rs:691-699`, `storage/fragments/mod.rs:304-322`);
- native `Collection::optimize()` defaults to a full merge
  (`include/zvec/db/options.h:64`, `binding/c/c_api.cc:6835`);
- 732,907 fragments are below `MAX_DOC_COUNT_PER_SEGMENT = 10,000,000`
  (`include/zvec/db/schema.h:26`), so the collection is one merge group;
- HNSW is built with `M=50`, `efConstruction=500`
  (`storage/fragments/mod.rs:503`).

## 4. Instrumentation added on this branch

The earlier audit patch was applied to a clean worktree of `main e783d594`, then
extended with a pipeline profiler. The profiler is opt-in:
`ZG_PIPELINE_PROFILE=/path/to/profile.jsonl`. It writes one JSON object per line
and is best-effort; an unwritable path or missing `/proc` file disables events
without failing the index.

Events:
- `run_start`, `run_end`
- `pass_start`, `scan`, `diff`, `delete_stale`, `pass_end`
- `prepare` per file: source/text bytes, entities, fragments, FTS/embedding bytes,
  graph nodes/edges, read/decode/chunk/extract/bind/fragments/reconcile timings,
  reuse counters, RSS/HWM/PSS and process CPU snapshot.
- `batch` per embedding batch: files/fragments/pending, dedup requests/unique
  inputs, input bytes, dedup/model/split wall, model tokenization/vectorization
  wall and CPU, token count, process CPU delta, file list.
- `commit` per file: entry-build/native-write/readback/publish timings, sizes,
  manifest flags, RSS/HWM/PSS and process CPU snapshot.
- `stage_start`/`optimize`: wall/CPU, nested optimize stage durations, RSS/PSS
  and process CPU before/after.

This measures the process and calling thread, not every native helper. Native
zvec cost is visible through process CPU deltas and RSS snapshots around the
native call boundary. Per-file `smaps_rollup` is intentionally not read; PSS is
sampled only at stage boundaries.

## 5. Measurement plan

Cold run on a fresh Ricons copy (no `.zvec-grep`), then one-file incremental run on
the resulting index, same corpus/binary/model, `--embedding-concurrency 1`,
debug build, isolated `ZVEC_GREP_HOME`, model cache, native zvec library and ORT.
`/usr/bin/time -v` gives the process peak; a 1 s sampler records RSS/HWM/PSS and
the last progress line. The profile JSONL is the primary per-stage evidence.

Artifacts:
- `rust/target/debug/zg` (instrumented)
- `.tmp/pipeline-profile-20261204/run-cold/` and `run-incremental/`
- `profile.jsonl`, `time.txt`, `samples.tsv`, `stderr.raw.txt`

## 6. Results

Full per-event analysis: `.tmp/pipeline-profile-20261204/run-cold/analysis.md`
(and `run-incremental/analysis.md`); raw profile JSONL and `/usr/bin/time` output
are in the same directories.

### 6.1 Cold run

Source: `main e783d594` + audit instrumentation. Binary
`rust/target/debug/zg` SHA-256 `7a309fe0f6932635b950f1bb87c88838b23cb7f301230e3204a85d4127b873c9`.
Fresh Ricons copy, 16,848 indexed files (10 empty, 20 unsupported skipped),
641,709 entities, 732,907 fragments. Model `local/potion-code-16m-v2`, CPU,
`--embedding-concurrency 1`, debug build.

Corpus manifest: 29,405 files excluding `.zvec-grep`; SHA-256
`00940b105c90e7645fa3a4b70497b2e052ab6ec4eaddc75b42e53b652844c826`.

| Metric | Value |
|---|---|
| Pipeline wall (`run_end`) | 1,341.074 s (22m 21s) |
| Process wall (`/usr/bin/time`) | 1,342.88 s (22m 22.88s) |
| User / sys CPU | 2,143.70 s / 66.68 s |
| CPU average | 164% |
| Peak RSS (`/usr/bin/time`) | 2,753,616 KiB = **2.626 GiB** = 2.820 GB |
| Peak RSS (`index_peak_rss`) | 2,819,702,784 B = **2.626 GiB** |
| Major / minor faults | 28,088 / 1,132,711 |
| Swaps | 0 |
| Index on disk | 2.6 GB |
| Scan / diff / delete | 6.617 s / 0.018 s / 0.000 s |
| Prepare / commit | 379.551 s / 489.507 s |
| Embedding (`index_embedding`) | 723.455 s |
| Optimize | 77.568 s |
| Pass end | 1,263.479 s |

Stage CPU from `index_embedding`/`index_prepare`/`index_commit` is the measured
calling-thread CPU; `/usr/bin/time` process CPU is the total. Native helpers are
not enumerated.

### 6.2 Stage totals and CPU

| Stage | Wall | Measured CPU | Share of wall |
|---|---:|---:|---:|
| Scan | 6.617 s | 0.147 s | 0.5% |
| Diff | 0.018 s | 0.018 s | 0.0% |
| Prepare (all files) | 379.551 s | 359.409 s | 28.3% |
| Embedding (all batches) | 723.455 s | 379.673 s | 53.9% |
| Commit (all files) | 489.507 s | 369.482 s | 36.5% |
| Optimize | 77.568 s | 9.137 s (calling thread) | 5.8% |
| Optimize process CPU | — | 517.567 s | — |

The stage sums exceed wall time because embedding overlaps prepare/commit.
Profile events give the overlap: all measured work union is 1,329.723 s =
**99.2% of run wall**, max overlap 2. The sum of prepare+commit+embedding is
1,582.1 s; after accounting for the union, the model overlaps indexing by
roughly 337 s. The pipeline is busy almost all the time; it is not I/O-idle.

Process CPU attribution (sums overlap; do not add them):

| Component | Process CPU delta |
|---|---:|
| Prepare | 425.466 s |
| Commit | 460.525 s |
| Embedding batches | 1,236.555 s |
| Optimize | 517.567 s |
| `/usr/bin/time` total | 2,210.38 s |

### 6.3 Prepare

| Phase | Sum | Mean | p50 | p90 | p99 | Max |
|---|---:|---:|---:|---:|---:|---:|
| prepare total | 375.428 s | 0.022 s | 0.005 s | 0.025 s | 0.279 s | 5.461 s |
| read | 8.374 s | 0.000 s | 0.000 s | 0.001 s | 0.002 s | 0.065 s |
| decode | 0.122 s | 0.000 s | 0.000 s | 0.000 s | 0.000 s | 0.002 s |
| chunk | 28.836 s | 0.002 s | 0.000 s | 0.003 s | 0.025 s | 0.192 s |
| extract | **254.081 s** | 0.015 s | 0.003 s | 0.015 s | 0.195 s | 4.517 s |
| bind | 18.801 s | 0.001 s | 0.000 s | 0.001 s | 0.014 s | 0.209 s |
| fragments | 58.159 s | 0.003 s | 0.001 s | 0.005 s | 0.045 s | 0.581 s |
| reconcile | 0.053 s | 0.000 s | 0.000 s | 0.000 s | 0.000 s | 0.000 s |

Inputs: source 0.26 GB, decoded text 0.26 GB, FTS text 0.34 GB, embedding input
0.32 GB. Extraction is **67.7%** of prepare; it is the dominant prepare cost.
The top files are the repeated minified JS bundles (762–931 KiB, 4,100–4,600
entities each), each taking 2.3–5.5 s to prepare, mostly extraction:

| File | Source | Entities | Fragments | Prepare | Extract | Commit |
|---|---:|---:|---:|---:|---:|---:|
| `Esign/.../wap/wap.js` | 762 KiB | 4,326 | 4,475 | 5.461 s | 4.517 s | 2.510 s |
| `Esign/.../web-2.0/web-2.0.js` | 820 KiB | 4,660 | 4,808 | 3.816 s | 3.108 s | 2.318 s |
| `HRM2.0/.../web-2.0/web-2.0.js` | 820 KiB | 4,660 | 4,808 | 3.809 s | 3.015 s | — |
| `Esign/.../web-3.0/web-3.0.js` | 770 KiB | 4,123 | 4,324 | 3.084 s | 2.466 s | 1.936 s |
| `VanBan/.../web-2.0/web-2.0.js` | 820 KiB | 4,661 | 4,809 | 3.041 s | 2.501 s | 2.035 s |
| `Esign/.../amcharts/amcharts.js` | 931 KiB | 4,311 | 4,938 | 2.998 s | 2.251 s | 2.148 s |

### 6.4 Commit

| Phase | Sum | Mean | p50 | p90 | p99 | Max |
|---|---:|---:|---:|---:|---:|---:|
| commit total | 484.186 s | 0.029 s | 0.012 s | 0.036 s | 0.345 s | 5.824 s |
| entry build | 0.702 s | 0.000 s | 0.000 s | 0.000 s | 0.001 s | 0.006 s |
| native write | **283.615 s** | 0.017 s | 0.006 s | 0.021 s | 0.210 s | 5.099 s |
| readback | **97.383 s** | 0.006 s | 0.002 s | 0.007 s | 0.074 s | 0.980 s |
| publish | **100.604 s** | 0.006 s | 0.003 s | 0.009 s | 0.059 s | 1.598 s |

All 16,848 manifests were published. Native write is 58.6% of commit; readback
and publish add 40.9%. The native-write tail contains stalls that are not
proportional to fragment count: e.g. `FeatureGroupMany.cs` (14 fragments) took
5.099 s native write, and `spec.md` (114 fragments) 4.606 s. The bulk commit is
per-file native write plus manifest readback/publish.

### 6.5 Embedding batches

1,804 batches; 732,907 pending fragments; 547,508 unique inputs; 40,807 cross-file
duplicates (dedup saved 25.3% of requests).

| Metric | Value |
|---|---:|
| Batch wall sum | 722.483 s (53.7% of wall) |
| Model wall sum | 720.394 s |
| Model thread CPU | 372.408 s (0.52 cores of model wall) |
| Process CPU / model wall | 1.72 cores |
| Tokenize wall / CPU | 61.398 s / 55.898 s |
| Vectorize wall / CPU | 315.819 s / 313.437 s |
| Tokens | 88,415,901 |
| Token/s (model wall) | 122,733 |
| Pending per batch | mean 406, p50 245, p90 544, p99 4,475, max 4,938 |

| Shape | Batches | Pending | Model wall | Model CPU | Tokenize+vectorize | Residual | Token/s |
|---|---:|---:|---:|---:|---:|---:|---:|
| single-file | 332 | 422,835 | 488.160 s | 147.898 s | 148.470 s | **339.690 s** | 79,496 |
| multi-file | 1,472 | 310,072 | 232.234 s | 224.510 s | 228.746 s | 3.488 s | 213,617 |

This is the clearest batch-level defect. Single-file batches are 18.4% of
batches and 57.7% of pending fragments, but 67.8% of model wall. Their
tokenize+vectorize work is only 148.5 s; **339.7 s is queue wait**. Multi-file
batches are efficient: model CPU 224.5 s against 232.2 s model wall, residual
3.5 s. The cause is visible in the scheduler: a file with
`pending_embeddings > max_batch_size` is pushed as one `embed_single_prepared_file`
future after the current batch; `task_concurrency` is the requested
`embedding_concurrency` (1 here), so the single-file future waits behind the
current batch. Profile max overlap is 2: one running and one waiting.

### 6.6 Optimize tail

| Metric | Before | After | Delta |
|---|---:|---:|---:|
| RSS | 1,695.1 MiB | 2,365.4 MiB | +670.4 MiB |
| HWM | 1,815.2 MiB | 2,689.1 MiB | +873.9 MiB |
| PSS | 1,691.3 MiB | 2,361.7 MiB | +670.4 MiB |
| PSS anon | 1,590.1 MiB | 1,682.5 MiB | +92.4 MiB |
| PSS file | — | — | +578.0 MiB |

| Nested stage | Wall |
|---|---:|
| `index_optimize_fragments` | 73.833 s |
| `index_optimize_directories` | 1.731 s |
| `index_optimize_entities` | 2.740 s |
| `index_optimize_files` | 3.706 s |

Optimize is 77.568 s wall but **517.567 s process CPU** (6.67 cores average).
The peak is 2,689 MiB HWM (2.626 GiB); `/usr/bin/time` reports 2,753,616 KiB. Most of
the optimize RSS delta is file-backed index pages, not the Rust heap: PSS total
delta is +670.4 MiB, of which measured PSS anon is +92.4 MiB; the remaining
+578.0 MiB is file-backed (derived, not separately sampled). The stage is the
native full merge of the fragment collection, consistent with the earlier
G0/cold analysis.

### 6.7 By file size and type

| Size bucket | Files | Fragments | Prepare | Extract | Commit | Native write |
|---|---:|---:|---:|---:|---:|---:|
| <4 KiB | 8,979 | 99,555 | 29.749 s | 14.119 s | 100.364 s | 41.348 s |
| 4–64 KiB | 7,402 | 209,054 | 121.818 s | 76.118 s | 200.110 s | 124.750 s |
| 64–256 KiB | 319 | 96,835 | 57.359 s | 41.765 s | 50.636 s | 31.338 s |
| 256–1024 KiB | 148 | 327,463 | 166.502 s | 122.079 s | 133.076 s | 86.179 s |

The 148 files at 256–1024 KiB are 0.9% of files but 44.7% of fragments and 44.3%
of prepare time; 122.1 s is extraction. The 8,979 files below 4 KiB are 53.3% of
files but 100.4 s of commit (20.7% of commit) and 41.3 s native write: per-file
commit overhead is significant for small files.

By extension: JS 5,232 files / 458,227 fragments: prepare 263.0 s, commit 231.9 s,
native 141.2 s. C# 9,874 / 210,452: prepare 87.4 s, commit 190.9 s, native
101.1 s. CSS 956 / 54,912: prepare 21.2 s, commit 43.7 s, native 29.8 s. Markdown
257 / 4,525: prepare 1.5 s, commit 10.6 s, native 7.9 s.

### 6.8 Incremental run (one modified file)

`README.md` was appended once; 16,847 unchanged, 1 modified, 1 entity/fragment.

| Metric | Value |
|---|---:|
| Pipeline wall (`run_end`) | 53.612 s |
| Process wall (`/usr/bin/time`) | 61.28 s |
| Peak RSS | 1,964,328 KB = **1,918 MiB** (1.873 GiB; 2.011 GB) |
| Scan / diff | 5.955 s / 0.041 s |
| Prepare / commit | 0.001 s / 0.672 s (native write 0.670 s) |
| Embedding | 0.001 s (1 request) |
| Optimize | **45.788 s** |
| Optimize process CPU | 76.125 s |
| `index_optimize_fragments` | 41.178 s |
| `index_optimize_entities` | 4.582 s |
| `index_optimize_files` | 0.742 s |

The incremental run still pays 45.8 s optimize for one changed file, and its
peak is 1,918 MiB; the G0 incremental measured 2.033 GB. The native write for the
single new fragment took 0.670 s, another example of a native flush/compaction
stall. The cold and incremental peaks are both O(index), not O(changed files).

### 6.9 Caveats

- One cold and one incremental run; host load was about 4.3 (20 cores, 15 GB RAM)
  and the run had 206 MiB swap at the end. Absolute wall time is not a pristine
  main baseline.
- The profile binary includes the audit worktree's Model2Vec ASCII WordPiece
  fast path and `encode_batch` change, not only timing fields. That can change
  tokenization cost (and, if the fast path has a bug, token IDs); it does not
  change the measured file/entity/fragment counts (641,709 / 732,907 match G0).
  A pristine-main profile would need a separate build.
- `thread_cpu_micros` covers the model worker/calling thread, not every native
  helper. Process CPU and PSS snapshots are the total-attribution evidence.
- Per-file PSS is not sampled; per-file RSS/HWM comes from `/proc/self/status`.
  PSS is sampled only at stage boundaries.
- The sampler records 1 s RSS/HWM; `/usr/bin/time` is authoritative for the peak.

### 6.10 Findings for the next pipeline change

1. **Peak RSS is the native full optimize, not Rust/TS.** Cold optimize:
   77.6 s, 517.6 s process CPU, +874 MiB HWM, peak 2.626 GiB (2.820 GB; 2,753,616 KiB); PSS file +578 MiB,
   PSS anon +92 MiB. The incremental run still pays 45.8 s and 1,918 MiB. A
   bounded/deferred merge or memory limit is the memory lever; the four-way
   experiment already showed the disk/query trade-offs.
2. **Single-file batch queue wait is the largest removable wall delay.**
   332 batches, 340 s of wait, 47% of model wall; multi-file batches are
   efficient. Split large-file embeddings into normal max-size batches, or allow
   `task_concurrency >= 2`; measure the model/runtime concurrency limit.
3. **The indexing thread is the next bound.** Prepare 379.6 s + commit 489.5 s
   = 869 s, 65% of wall. Extract 254.1 s; native write 283.6 s; readback 97.4 s;
   publish 100.6 s. A perfect overlap with the 372 s model compute would leave
   roughly 950 s (indexing thread + scan + optimize), about 29% below 1,341 s.
4. **Small files and large assets need opposite treatment.** <4 KiB: 8,979
   files, 100.4 s commit, 41.3 s native write; batch small commits. 256–1024 KiB:
   148 files, 327k fragments, 166.5 s prepare (122.1 s extract); cap or
   parallelize extraction for large minified assets.
5. **Native write has a long tail.** A few small-fragment writes took 4–5 s
   (`FeatureGroupMany.cs`, `spec.md`, `AssignOwner.js`), likely a native
   segment flush/compaction. Investigate before changing commit batching.
6. **Concurrency and host resources.** Process CPU averaged 164% on 20 cores;
   model thread CPU was 0.52 cores of model wall. The pipeline is latency-bound,
   not CPU-saturated, but the optimize uses 6.7 cores. A concurrency A/B must
   watch memory (optimize peak) and native thread contention.
