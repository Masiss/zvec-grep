# Refactor checkpoint — night of 2026-12-09

Branch: `main` (no experiment worktree created; one writer, one worktree).
HEAD: `2e0b4da1`. Working tree clean.
Everything below is committed and was verified with focused tests only, per the
owner's instruction; the full suite and performance assessment remain deferred
to the end of the refactor.

## 1. Native artifact (unblocks every Rust-side gate)

Build path: `ubuntu:20.04` container, host UID/GID, no sudo, no root-owned files.

- Image `zvec-grep-sdk:20.04` (905 MB) materialises the toolchain that
  `native/ci-sdk.sh` installs, plus `libssl-dev` and `pkg-config` — `src/core`
  does `find_package(OpenSSL REQUIRED COMPONENTS Crypto)`, which a clean
  container does not have. Dockerfile lives at
  `~/.cache/zvec-grep/4b-sdk-image/Dockerfile` (outside the repo; the build
  system was not modified).
- Container networking: `--network host`. The default bridge cannot reach
  `archive.apache.org` over IPv4, which broke Arrow's bundled thrift download.
- Crypto: `-DOPENSSL_USE_STATIC_LIBS=ON` plus explicit
  `-DOPENSSL_CRYPTO_LIBRARY=…/libcrypto.a` and `-DOPENSSL_SSL_LIBRARY=…/libssl.a`.
  The flag alone is ignored because `FindOpenSSL` caches the `.so` path. Only
  `SHA256@OPENSSL_1_1_0` is used (`src/core/interface/index.cc`), so static
  linking removes a whole runtime dependency instead of embedding it.
  **A release pipeline that builds without these flags will produce an artifact
  that requires `libcrypto.so.1.1` and will not load on Ubuntu 22.04+.**
- Artifact: `dist/native/linux-x86_64/libzvec_c_api.so`,
  sha256 `e3240ae4c671c0badbe455b068caffc919ccce80312ed92e6f38bea614035cd2`,
  38,443,296 bytes. GLIBC max requirement **2.30** (target 2.31), no
  `libcrypto`/`libssl` NEEDED entries, all five required symbols present,
  `native/verify.sh` passes, zero root-owned files.
- Prebuild precondition that cost three failed runs: `native/build.sh` applies
  the patch series on top of `git checkout -f <pin>` but never cleans untracked
  files, so a rerun over a tree that already had `integrity_verify.cc` fails.
  Reset with `git clean -fdx -e build-native` inside the disposable clone.

## 2. Commits

| Commit | Scope |
|---|---|
| `20de9603` | 4B baseline: canonical row fingerprints, fresh-build WAL, index resource profile, regenerated patch 0008 (30 files), path-patched `zvec-rust` for `set_enable_wal` |
| `6f167366` | Test fixtures follow `INDEX_FORMAT_VERSION` instead of pinning 3; stale sidecar test rewritten |
| `958dfa4d` | Phase 1 — RAG candidate harness moved to `extraction::tests::rag_candidate` (test-only) |
| `16c5270e` | Phase 2 (F12) — `Metrics` with `timings` + `counters`; 14 gauge sites moved off `Duration::ZERO` |
| `e3205289` | Phase 2 (F13) — one extraction entry point with `&mut ExtractionProfile`; nine `_profiled` twins removed |
| `2e6e7983` | Phase 2 (F28) — `IndexProgress` builder |
| `2e0b4da1` | Phase 3 (F16) — `budget::Budget` owns all five resident terms; queue gains a byte bound |
| `482fdc8b` | Phase 3 (F7/F19) — `CommitSink` decides the write path once; two duplicated loops collapse |
| `f3d56641` | Phase 4 (F21/F24) — native contention classified at the boundary; allocation-only writes keep the trust record |
| `595f4d32` | Phase 4 — `StoreMode` + one constructor per mode |
| `072b9624` | Phase 3 (F6) — one `flush_current_batch` for five decision points |
| `1d035477` | Phase 5 (F2, part) — `CleanScanPlan` replaces the anonymous tuple |
| `47d2f22e` | Phase 3 done (F6/F7/F19 + RunState) — one owner for the pass; `apply_embedding_outcome` and `flush_current_batch` deleted |
| `25fa8762` | Phase 7a — one `ServerShape` for six agents; selection UI split out of the installer |
| `622bf2b5` | Phase 7b — `zg/src/main.rs` 2,085 → 597 lines over `exec::{report,context,server,index,install,files,config}` |
| `06d56837` | Phase 5 — `Freshness` + pure `next_action` replace the inline freshness conjunction |
| `0b149543` | Profiling S1 — `mallinfo2` through `zg-zvec-fp16`, recorded in every profile event |
| `ffe3483b` | Profiling S1 fix — glibc 2.44 added `hblks`, so fields are read positionally and mapped by version |
| `669229b0` | `malloc_trim(0)` at pass end returns 2.6 GiB; `flush` records why each batch flushed |
| `5c1e7794` | Ricons post-refactor measurement (`ricons-measurement-20261210.md`) |
| `9a625a24` | Profiling S3 — resident bytes per mapping category (native store / model / anon / code) |
| `2374219b` | Phase 6a — daemon job state: transition table, then `JobView` publishing state+result together |
| `ea367c32` | Phase 6b — store maintenance: transition table, then `maintenance::settle` |
| `a6959337` | Phase 8 — execution model measured and decided (`execution-model-20261210.md`) |

## 3. What F16 changed, precisely

Before: `bulk_commits` was bounded by 32 files and 1,024 native rows, never by
bytes, while each queued commit could hold up to 256 MiB. Worst case ≈ 8 GiB
resident, outside every declared limit.

Now: `QUEUED_COMMIT_BYTES = 256 MiB`, flushed before a commit that would cross
it, so the stated invariant is
`accounted_resident ≤ 512 MiB + 256 MiB + 256 MiB = 1 GiB`,
independent of individual file sizes. `PendingFileCommit` is measured once when
queued. Two counters (`index_budget_resident_bytes`,
`index_budget_ceiling_bytes`) report the budget a run actually used.

## 4. Remaining

Phase 6 and Phase 8 are done as far as measurement can carry them. What is left
is one experiment each, stated precisely:

1. **Phase 8 / F17 — the daemon starvation test** (`execution-model-20261210.md`).
   Two index jobs on two workspaces while MCP queries hit a third; p99 latency
   with and without the jobs running. Flat p99 closes F17; a jump means
   `spawn_blocking` around the seal and finalize calls first, `prepare_candidate`
   second. Not run: it needs a daemon lifecycle and three indexed workspaces.
2. **Phase 6 row 6** — a failed maintenance run (marker kept, debt unchanged) is
   covered only by the store's corruption tests, not by the new table. Adding it
   means injecting a native failure inside `run_maintenance`.
3. **F16's stated invariant** — `resident ≤ WINDOW + one_file + queued_cap +
   embed_transients` is now expressible: every term is a named constant in
   `budget.rs`. It still lacks the single test that asserts the arithmetic, which
   is the one concrete item left from the audit's own target list.

## 5. Measurement notes for the next session

- Wall clock on this host is not comparable across days: the same pre-refactor
  binary measured 522.4 s on 2026-12-09 and 622.6 s on 2026-12-10. Any timing
  claim needs both binaries run back to back on one host.
- `ZG_INDEX_RESOURCE_PROFILE=<path>` writes the JSONL; every record carries
  `process.status`, `process.io`, `process.smaps_rollup` (stages only) and
  `process.allocator` (`mallinfo2`: in_use, free_retained, mmap, keep_cost,
  arena). `process.allocator` is the only field that separates live from
  retained; `RssAnon` alone cannot.
- `bulk_commit_end` records now carry `reason` (`queue_bound`, `queue_full`,
  `window_drain`, `pass_end`).
3. **Phase 6** — daemon job state transitions (table first, representation
   second, as the plan requires).
4. **Phase 7** — `zg/src/main.rs` split (2,085 lines) and the `cli/install.rs`
   agent matrix (10 agents × 5 near-identical functions). Both are large,
   mechanical and security-sensitive (they rewrite user config files).
5. **Phase 8** — execution model; needs the deferred performance measurement
   first, so it stays after the owner re-authorises benchmarking.
3. Deferred by owner instruction: full test suite, performance assessment,
   parallel-locking investigation, Ricons.

## 5. Environment notes for the next session

- `cargo test` needs no manual env: `.cargo/config.toml` (local, git-ignored)
  pins `ZVEC_LIB_DIR`, `LD_LIBRARY_PATH` and the rpath to
  `dist/native/linux-x86_64`. The previous failure mode was a stale
  `libzvec_c_api.so` inside the cargo target dir shadowing that rpath; all such
  copies were deleted.
- Run `zg` integration tests with the observability variables unset
  (`ZVEC_PI_OBSERVABILITY`, `ZVEC_GREP_OBSERVABILITY_*`), otherwise the spawned
  `zg` child exits with `ZG.OBSERVABILITY.CONFIG`.
- Serial (`--test-threads=1`) is the green contract; parallel runs are 814/1 with
  a different test each time (native `Can't lock read-write collection`).
  Documented as P-2; not investigated, by owner instruction.


## 6. Native bulk lane (2026-12-10)

Owner approved the full design in `native-bulk-lane-redesign-20261210.md`
(all stages, not only stage A; rebuild SDK once at the end, benchmark
once). Landed as patches 0009-0011 with separate commits:
`1f40691d` forward streaming + no-merge, `df6d51b9` IDMap batching,
`2127ae13` FTS final-layout builder. Vector lifecycle verified complete
per segment at dump (no patch). Patch chain 0001-0011 verified to apply
cleanly on a fresh clone at the pin and reproduce the profile `src/`
tree identically.

Decisions carried from the owner: no 64 MiB -> 256 MiB buffer raise, no
arena experiments (problem is native-side), formats/reader/incremental
path/GC/WAL-free semantics preserved. Embedding algorithmic optimization
is approved to follow after native (standalone microbenchmark, split
tokenize/pool costs, bit-preserving AVX2 dispatch candidate, f32 only
after proof) — see `native-fresh-build-allocations-20261210.md` context.


### Closing benchmark (HIS_EMR solo, same harness as baseline)

Single run per configuration (`real_workspaces_co_resident`,
`ZG_MEASURE_SKIP_QUERY=1`, 20 workers, files=13,912, entities=384,433 in
both runs; receipts in `~/.cache/zvec-grep/co-resident-20261210/bulk-lane-{stdout.log,profile.jsonl}`):

| Stage | Before | After bulk lane |
|---|---|---|
| pass | 345.2 s | 248.7 s |
| index_commit | 252.5 s | 146.0 s (−42%) |
| index_embedding | 230.5 s | 159.7 s (−31%, knock-on: commit no longer saturates the shared pipeline) |
| index_prepare | 51.3 s | 53.2 s |
| index_optimize | 28.4 s | 35.0 s (still runs one maintenance action; not eliminated) |

The benchmark caught two bulk-mode defects the small suites missed
(FTS field sealed at open; bulk flush pending-window check), and a
follow-up query check caught a third: a trailing unsealed bulk segment
(created by optimize rotation after seal-all) could not reopen because
bulk DBs have no side CFs to signal "unsealed" and no stats were ever
written. Fixed in patch 0011 with a bulk-layout marker key plus
empty-postings detection for pre-marker segments; unsealed bulk
segments reopen in bulk mode and adopt their spill runs. FTS and
hybrid queries succeed on the bulk-built HIS_EMR index.
(`engine_storage` 17, `fts_query` 1, `noop_fast_path` 11,
`freshness_probe` 2). SDK sha256 `ce2b4006306799bf…`, GLIBC max 2.30,
static OpenSSL, `verify.sh` passes.


## 7. Embedding optimization (2026-12-10, after native)

Approved proposal executed via a standalone microbenchmark (ignored test
`embed_microbench_separates_tokenize_and_pool`, 12k real HIS_EMR fragments,
tokens/text mean 315). Findings: tokenization was ~87% of fused embed cost;
pooling variants (enumerate/zip/unrolled) are equal within noise and pool
saturates memory bandwidth ~12 threads, so AVX2 dispatch (blocked by the
workspace `unsafe_code = "forbid"` lint) and f32 accumulation (breaks the
bit-parity contract) were both rejected on measured ceilings, not taste.
The existing ASCII fast path declined 28% of fragments (any non-ASCII byte);
it now mirrors BertNormalizer/BertPreTokenizer/WordPiece exactly for
mixed-Unicode texts (strip-accents then per-char lowercase, Unicode
punctuation isolation, HF-exact CJK/control exclusions) with parity tests
pinning fast == stock. Default compute pool capacity 8 -> 12 per the
measured scaling curve.

Measured (microbench, pool=8): fused embed 29.7 -> 12.1 us/text.
Closing HIS_EMR solo (same harness, one run, host under background load):
pass 248.7 -> 223.8 s, index_embedding 159.7 -> 116.1 s, index_commit
146.0 -> 137.0 s. Receipts:
`~/.cache/zvec-grep/co-resident-20261210/embedopt-{stdout.log,profile.jsonl}`.

## 8. Ricons end-to-end after native + embedding work (2026-12-10)

Same harness, solo (`ZG_MEASURE_SKIP_QUERY=1`, 20 workers), one run:
pass 483.0 s (26,170 files, 1,140,020 entities, 1,265,889 fragments).
Stage aggregates (stages overlap in the pipeline, so these sum to more
than the wall time): index_embedding 385.1 s, index_commit 254.8 s,
index_prepare 149.8 s (extract 122.2 = code_parse 54.3 + code_ast_walk
58.8 + read_source 14.4), index_optimize 60.6 s (forced seal fragments
59.9 s). Wake lateness during the pass: p50 1.16 ms, p99 1.73 ms,
max 16.6 ms (153k samples) — no starvation signature.

Against the pre-bulk-lane baseline in `ricons-measurement-20261210.md`
(~600 s pass, aggregate commit 379-489 s, ceiling = embedding):
pass -20%, aggregate commit -33..48%. Embedding is still the largest
aggregate stage; extract (parse + AST walk, near-equal halves) is now
the clear second front, and the single forced-seal/optimize step
(60 s) is visible now that the other stages shrank. FTS and hybrid
queries verified against the freshly built Ricons index.
Receipts: `~/.cache/zvec-grep/co-resident-20261210/ricons-bulk-{stdout.log,profile.jsonl}`.

## 9. Handoff 2026-12-10 (session switch) — read this first

State: **paused by owner decision. Nothing in flight.** Items 1-4 of the
post-investigation plan are implemented and committed; the structural
items are diagnosed but NOT implemented. Next action requires owner
choice (see "Open decisions").

### HEAD and commits (local only, NOT pushed)

`main` @ `bf980de9`, ahead of origin by 14 commits (8 from before this
round + 6 new). Tree clean. New commits this round:

- `03119b81` fix(indexing): drain commit budget after flush (+ count flushes/texts, `documents`->`native_rows`)
- `7300d003` perf(indexing): dedup without whole-batch clone/serde key; O(F+R) vector reuse
- `1563d492` fix(extraction): walk entity bodies for nested functions (restricted descent)
- `704c15f5` fix(extraction): fall back on ERROR-node trees (+ `code_parse_error_fallbacks` counter)
- `3e3aad86` feat(native): scalar bulk batching level 1 (patch 0012)
- `6d038218` + `598c3d11` docs: investigation updates (measurements, WAL correction, recall correction)
- `93f52d0a` docs(native): scalar level-2 cumulative rotation builder DESIGN (not implemented)
- `bf980de9` docs(perf): Ricons e2e after fixes

Investigation record: `rust/docs/investigation-20261210-embedding-parser-fts-scalar-commit.md` (§1-11).
Scalar L2 design: `rust/docs/scalar-bulk-builder-design-20261210.md`.

### Verification state (all with dist SDK sha ff1ed13628977c04)

- extraction tests: 75 passed. pipelines::indexing: 112 passed (serial).
- engine_storage: 17 passed. noop_fast_path: 11 passed.
- Subset (Esign_NET8, 117k docs): insert_scalar 1.33s -> 1.02s (patch 0012);
  fresh index 14s wall; FTS/hybrid/status queries verified.
- Ricons e2e (fresh build, index-only, 20 workers, single run):
  pass 482.1s (was 483.0s — within noise); commit 221.2s/2129 flushes
  (was 254.8s); embedding 360.6s aggregate; prepare 175.3s (ast_walk
  82.1s, up because parser now walks entity bodies; entities +2.3%);
  seal 68.4s; wake p50/p99 1.16ms/1.96ms. Numbers in investigation §11.
  **Caveat: single run, host had browser load — deltas <10% are noise.**
  Owner's assessment stands: no measured change so far has clear impact
  on total wall; the drain fix is a real logic bug but its time effect
  is within noise at total level.

### Why wall is high — attribution (subset thread-CPU sampling)

`/usr/bin/time`: 45.8s user + 0.7s sys over 16.3s wall (~2.85 cores on a
20-core box). Per-thread sampler (`/tmp/thread_sampler.py`, ephemeral):
- One unnamed thread (driver) = 11.85s CPU = 36% of all CPU. All native
  commit work runs synchronously on it (flush on driver under write lock).
- 20 prepare workers ~0.9s each (~18s total, ~40% utilized — admission
  trickles through the driver loop).
- Embedding compute pool (`zg-model-comput`, 12 threads): **1.34s total**.
  `index_embedding` aggregate is wait accounting (scheduler concurrency
  gate = 2, batch trickle, driver-side split/apply), not compute.
- rocksdb:high 1.47s.
gdb stack sampling FAILED (attach produced 138-byte logs — ptrace
restricted); thread-CPU evidence is sufficient for the conclusion:
**wall is bounded by serialization through the single RunState driver
loop + synchronous commit flush on the driver**, not by any single
algorithm. Remaining perf items (AST walk allocations, FTS finish
flush volume, scalar background merge materialization) are off the
critical path until decoupling lands.

### Key decisions/corrections on record

- Parser descent restricted to Function-classified nested entities
  (JS local-var non-expansion preserved by design test).
- ERROR-tree fallback triggers on ERROR-kind node, not `has_error()`
  (MISSING-only trees extract normally).
- Scalar level 2 = cumulative rotation builder (Get-OR-Put supersets at
  rotation, window-bounded RAM, reader/format unchanged). Per-block
  direct Put would overwrite earlier blocks (one scalar DB per segment).
- Tokenizers: jieba search/mix/standard within noise on insert; recall
  spot-checks identical. Keep jieba/search. No schema change.
- RocksdbContext already sets `disableWAL=true` everywhere — no WAL
  amplification exists; earlier doc claims corrected inline.

### Artifacts and environment

- Dist SDK: `dist/native/linux-x86_64/libzvec_c_api.so` sha `ff1ed136...`,
  stamp `bd905e91...` (build.sh --check OK). Stale .so copy in shared
  target dir was deleted — keep exactly one SDK copy (dist).
- Native profile tree: `.local/native/zvec-native-profile` @ stage E
  `a0c2d0e` (scalar patch committed there; temp spans reverted).
- Build clone `.cache/zvec-8f6d600...` is DIRTY with patches 0001-0012
  applied. Before any rebuild: `git checkout -f <pin>` +
  `git clean -fdx -e build-native`, then docker recipe (must include
  `ccache` in apt list; static OpenSSL flags; see daily memory).
- Ricons index at `/home/masis/itc/Ricons/.zvec-grep/index` was freshly
  rebuilt this round and verified queryable. Pre-0012 backup deleted.
- Ephemeral analysis scripts in /tmp: `agg.py`, `thread_sampler.py`,
  `attr_driver.py` (may not survive; recreate from git history if needed).
- Worktrees: main + `zvec-grep-batched-readback-20261206` (DIRTY,
  someone else's WIP — do not touch/remove).
- Disk 95% full (~26G free) — watch before large builds/indexes.

### Test invocation that works

```
env -u ZVEC_PI_OBSERVABILITY -u ZVEC_GREP_OBSERVABILITY_HOME \
  -u ZVEC_GREP_OBSERVABILITY_MODE -u ZVEC_GREP_OBSERVABILITY_CAPTURE \
  ZVEC_JIEBA_DICT_DIR=$PWD/native/prebuilt/jieba-dict \
  ZVEC_LIB_DIR=$PWD/dist/native/linux-x86_64 \
  CARGO_TARGET_DIR=/home/masis/.cache/zvec-grep/rust-target-recovered-20261105 \
  cargo test -p zg-engine --lib <filter> -- --test-threads=1
```
(native-touching suites serial; shared target dir may serialize with
other lanes' cargo builds.)

### Open decisions (owner)

1. Push the 14 local commits? (not pushed yet)
2. Start driver decoupling (item 6: commit flush off the driver thread
   behind the Budget-bounded queue; feed embedding futures continuously)?
   Paul's proposed order: (1) decouple driver [Rust], (2) lift embedding
   concurrency-2 gate for local model, (3) native parallel commit
   (redesign — only if 1-2 leave commit thread as the ceiling).
3. Scalar level-2: implement cumulative rotation builder, or first
   measure background compaction CPU at Ricons scale to justify it?
4. Ricons e2e rerun to confirm deltas (current numbers are single-run)?

### Exact next authorized action

None until owner picks from Open decisions. When picked: implement in
logical commits, focused tests only during work, rebuild+benchmark
after native changes, per standing instructions.
