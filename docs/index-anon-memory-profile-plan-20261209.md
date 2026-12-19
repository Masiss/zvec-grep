# Indexing anonymous memory: what the profile misses, and the plan

Status: **ANALYSIS + PLAN**, no new run performed. Owner asked for the check and
the proposal after the existing profile showed "a large part of anonymous RAM not
handled".
Date: 2026-12-09.
Data: existing receipts only
(`~/.cache/zvec-grep/ricons-resource-profile-v1-20261209/resource-profile.jsonl`,
3,047 records). **No index run was performed** — Ricons is off-limits per owner
instruction, and nothing here needs a re-run to be concluded.

---

## 1. What the existing data actually says

One fresh build, 2,432,059 native rows written over 462 s of ingest.

| Point | RssAnon | RssFile | VmRSS |
|---|---|---|---|
| `index_pipeline_start` | 232 MB | 31 MB | 263 MB |
| `candidate_ingest_start` | 258 MB | 31 MB | 289 MB |
| `model_prepare_end` | 335 MB | 37 MB | 372 MB |
| `candidate_ingest_end` (462 s) | **2,948 MB** | 624 MB | 3,643 MB |
| `fragment_seal_end` (+58 s) | 3,041 MB | 1,204 MB | 4,247 MB |
| `finalize_end` | 3,041 MB | 1,204 MB | 4,247 MB |
| `storage_close_end` | **2,953 MB** | 44 MB | 3,008 MB |

Three facts, each measured:

1. **Anonymous RSS is ~3.0 GB at the end of ingest and is not released by
   `close()`.** 3,041 MB before close, 2,953 MB after — 2.9% released. The
   1.2 GB of `RssFile` (mmap'd native data pages) *is* released, which is why
   `VmRSS` drops from 4.2 GB to 3.0 GB and makes the release look larger than it
   is.
2. **The declared budgets are ~1 GB at most** (512 MiB prepared window + 256 MiB
   single-file cap + ≤32 queued commits), so roughly **2 GB is outside every
   accounted term**. This is finding F16 in the refactor audit, seen from the
   measurement side.
3. **The marginal growth rate falls off.** Bytes of anonymous RSS per row, per
   decile of the run:

   | rows in window | MB added | KB/row |
   |---|---|---|
   | 793 – 292,236 | 922 | 3.24 |
   | 292k – 450k | 392 | 2.55 |
   | 450k – 620k | 133 | 0.80 |
   | 620k – 837k | 243 | 1.15 |
   | 837k – 1.15M | 391 | 1.29 |
   | 1.15M – 1.45M | 26 | 0.09 |
   | 1.45M – 1.64M | 63 | 0.33 |
   | 1.64M – 1.84M | 244 | 1.23 |
   | 1.84M – 2.13M | 101 | 0.36 |
   | 2.13M – 2.43M | 165 | 0.56 |

   The average is 1.16 KB/row, but the *marginal* rate decays by more than 5×.
   A genuine per-row leak would hold the marginal rate roughly constant; a pool
   or arena that grows to a high-water mark produces exactly this shape. Note the
   episodic bumps (1.23–1.29 KB/row) which line up with segment sealing and index
   construction, not with steady ingestion.

**Conclusion from the data alone: anonymous RSS is dominated by retained memory
that is not live Rust data — but the profile cannot prove it, because it records
totals and nothing about allocation lifetime.**

---

## 2. Why the profiler cannot answer the question

`pipelines/indexing/resource_profile.rs` records, per event:

- `/proc/self/status`: `VmRSS`, `VmHWM`, `VmSwap`, `RssAnon`, `RssFile`,
  `RssShmem`, `Threads`
- `/proc/self/smaps_rollup` (full snapshots only): `Rss`, `Pss`, `Pss_Anon`,
  `Pss_File`, `Pss_Shmem`, `Shared_*`, `Private_*`, `Anonymous`, `AnonHugePages`,
  `Swap`, `SwapPss`
- `/proc/self/io`: `rchar`, `wchar`, `syscr`, `syscw`, `read_bytes`,
  `write_bytes`, `cancelled_write_bytes`

That is a good **process** view and a poor **attribution** view. Four concrete
gaps:

**G1 — No allocator state, so "live" and "freed but retained" are
indistinguishable.** `RssAnon` counts pages the process has, not bytes it needs.
glibc keeps freed arenas (`keepcost`), Arrow's memory pool keeps freed buffers,
and neither shows up as difference between "in use" and "resident". Adding
`mallinfo2()` (`uordblks` = in use, `fordblks` + `keepcost` = retained free,
`hblkhd` = mmap'd) would separate them in one field.

**G2 — No native-side accounting.** Nothing reports how many rows/bytes the
native collections hold (`forward store`, memtables, block cache, index build
arenas). The largest known native change set (`memory_forward_store.cc`,
`segment_helper.cc`) is exactly where this memory lives.

**G3 — The pipeline's own budget counters are not in the profile stream.** The
profile can be compared to the *declared* budgets only by reading constants out of
`pipeline.rs`. It cannot be compared to the *actual* window / queued-commit
occupancy at the same timestamp, so "accounted vs total" is a manual,
after-the-fact subtraction — which is why the gap went unnoticed.

**G4 — Sampling density is inverted.** There are ~24 full snapshots for a 520 s
run, and only two of them bracket the 462 s ingest phase. The 1,511
`bulk_commit_*` records are `io_checkpoint` (status + io, no smaps) — good for
throughput, blind to PSS/anon composition. The phase that allocates 2.7 GB is
sampled twice.

---

## 3. Candidate causes, ranked with the evidence for each

| # | Hypothesis | Supports | Argues against |
|---|---|---|---|
| H1 | **Allocator/pool retention** (glibc arenas, Arrow memory pool): high-water memory kept after free | no release at close (2.9%); decaying marginal rate; episodic bumps at seal/index build | none observed |
| H2 | **Native write buffers** (RocksDB memtables, WAL buffers, block cache) sized by ingestion volume and not shrunk on close | grows during ingest, survives close | block cache is usually bounded and would plateau harder |
| H3 | **Native per-row metadata not freed after commit** | linear-looking average | marginal rate decays; close releases almost nothing even though all handles drop |
| H4 | **Rust-side per-row retention** | — | no such structure exists: `PendingFileCommit`/`BulkIngestFile` are borrowed and dropped per batch; the only row-scaled Rust map is `FileIds` keyed by *file*, not row |

H4 is effectively excluded by code inspection (that is why the budget counters
matter — they are the Rust-side truth). H1 and H2 are the leading candidates and
they are *indistinguishable with the current instrumentation*.

---

## 4. Instrumentation plan

Ordered by information gained per line of code. All of it is additive and stays
inside the existing opt-in `ZG_INDEX_RESOURCE_PROFILE` mechanism — no change to
indexing behaviour, no new dependency.

**S1 — Add an allocator block to every record (highest value).**

Placement is constrained by the lint baseline: `rust/Cargo.toml` sets
`unsafe_code = "forbid"` workspace-wide, and only `zg-llama-native` and
`zg-zvec-fp16` opt out. `zg-engine` therefore **cannot** declare the FFI itself.
`zg-zvec-fp16` is already a dependency of `zg-engine` and already allows unsafe,
so the call belongs there, exposed as a safe function:

```
zg_zvec_fp16::allocator_stats() -> Option<AllocatorStats>
    // uordblks (live), fordblks + keepcost (retained free), hblkhd (mmap'd)
```

Resolve `mallinfo2` with a runtime `dlsym`, not a link-time symbol: `mallinfo2`
is glibc ≥ 2.33 while the release target is 2.31, and `mallinfo` cannot substitute
(its fields are 32-bit and overflow past 2 GiB, which is exactly the range being
measured). When the symbol is absent the function returns `None` and the profile
records nothing extra — the diagnostic degrades, the product does not.

Cost: one libc call per record, only when `ZG_INDEX_RESOURCE_PROFILE` is set.
This alone answers "live vs retained" for every existing event.

**S2 — Emit the budget counters into the same stream.**
At each `bulk_commit_end`, record the pipeline's `window_prepared_bytes`,
`bulk_documents`, `bulk_commits.len()`, and the prepared-file count. Then
`accounted` and `resident` are on the same timeline and the gap is a subtraction
the reader does not have to do by hand. This is also the data the F16 `Budget`
type will assert against later.

**S3 — Native residency counter.**
One new C API call (e.g. `zvec_collection_stats_resident(...)`) returning rows
and bytes held by the forward store + indexes for a collection, called at
`bulk_commit_end` (or sampled every N commits). This is the only way to separate
H1 from H2/H3. It is a read-only accessor; it does not change the write path.

**S4 — Densify anon sampling during ingest.**
`io_checkpoint` currently skips `smaps_rollup`. Add an anon-only variant sampled
every N commits (e.g. every 32) that reads `status` only — negligible cost — so
the ingest curve is visible at ~50 points instead of 2.

**S5 — Record the shape of the run.**
`files`, `rows`, and cumulative documents per checkpoint already exist in
`details`; add `candidates_total` and the file-size distribution summary
(max/p50 bytes). Bytes-per-row only means something once divided by an input mix.

---

## 5. The discriminating experiment (small corpus, not Ricons)

Design, to be run only when Phase 3 needs the number:

1. **Corpus**: a small synthetic tree (~200 files, ~20–50 MB, deterministic
   generator already used by `zg-engine/tests`), so it runs in minutes and is not
   Ricons.
2. **Sweep sizes**: 5k / 25k / 100k rows, same file shape.
3. **Per run, record**: the S1–S5 stream above, plus one post-close probe with
   `malloc_trim(0)` and a second `mallinfo2()`.
4. **Decision rules**:
   - `uordblks` flat while `RssAnon` grows and `fordblks`/`keepcost` grow →
     **H1 (retention)**. Then the fix is allocator configuration / explicit
     trim at phase boundaries, and the refactor's `Budget` stays as-is but gains
     a documented "retained ≠ live" term.
   - `uordblks` grows with rows → **live growth**: split by S3 into native
     forward store (H2) vs Rust (H4, would contradict code inspection) and fix
     the owner.
   - `malloc_trim(0)` after close returns > 500 MB → retention confirmed
     independently of `mallinfo2`.
   - Growth scales with corpus but the *curve* stays concave across sizes →
     high-water pool, memory ceiling is a function of the largest single
     segment/index build, not of corpus size.

---

## 6. What plugs into the refactor

- **F16's `Budget` type** owns the accounted terms (window, queued commits,
  in-flight vectors, embedding transients). S2 makes the profile compare itself
  to that type instead of to constants, so a regression is visible in one field.
- **Phase 2** splits timings from counters; anonymous/allocator numbers are
  counters, so they belong to the same channel and should be introduced there
  rather than as a separate mechanism.
- **Phase 3** is where the queued-commit term (the largest *unaccounted* budget
  term) becomes a real bound; S2's data is what proves it holds.
- **Phase 8** is where any execution-model change is measured; the S1 stream is
  what turns "RSS went up" into "retained, not live".

## 7. Non-goals

- No index run on Ricons.
- No change to indexing behaviour from the profiler (opt-in, best-effort, and it
  must stay unable to fail an index).
- No quantization, GC redesign, or metric change.
- No speculation presented as measurement: H1/H2 stay hypotheses until the
  experiment in §5 runs.
