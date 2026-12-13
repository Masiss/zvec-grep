# Refactor checkpoint — night of 2026-12-09

> **Closed 2026-12-13:** this checkpoint is historical. The refactor it tracks
> completed the same day (all phases + structural rounds); final status and
> measurements are in [`refactor-audit-plan-20261209.md`](refactor-audit-plan-20261209.md) §9
> and the closure note in the root `PLAN.md`. HEAD/branch lines below are the
> snapshot at writing time and are not updated.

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

---

## 10. Session 2026-12-10 evening (after section 9): FTS patch 0013, AST allocation/traversal campaign, parallel-extraction design

Supersedes section 9 where they conflict. Section 9's state (bulk lane,
scalar L1, parser fixes, Ricons harness numbers) stands; this section adds
the evening's work and — critically — a measurement-validity audit.

### 10.1 State at handoff

- `main @ 18494e14`, **24 commits ahead** of `origin/main` (`9a071282`),
  working tree clean. Evening commits (10):
  `e62f34ec` walk without per-node Vec/breadcrumb clones ·
  `753f19f3` ERROR scan via tree cursor ·
  `43a166d2` native patch 0013 (FTS) ·
  `e872af10` Archify pipeline diagram (docs) ·
  `8193f3d8` cursor-iterate adapter child scans ·
  `5ee1967f` ChildScan single-scan entity metadata ·
  `0bf6d4ce` ast_walk split into classify/extractors timers ·
  `8cf75a91` split into scan/kind/resolve sub-buckets ·
  `082dff08` JS facts computed once (dedupe) ·
  `18494e14` finer sub-timers (js_facts, name/suffix/signature/doc).
- Dist SDK: sha256 `0d49326785a636994f5783d501442ef884ad5dedf2f2e38aa5a068b0c1f77115`,
  stamp `linux-x86_64-24bb56b7...`, static OpenSSL, `verify.sh` OK,
  GLIBC <= 2.31. Patches `native/patches/0001..0013` present.
  Native profile tree `.local/native/zvec-native-profile` @ stage F
  `e75781d` (FTS sort-accumulate + 128MiB spill budget), clean.
- Build clone `.cache/zvec-8f6d600db769dcabf92f7af11a8242453b7ae5bf`:
  dirty with patches 0001-0013 applied (normal post-build state);
  `build-native/` incremental objects preserved. Before any rebuild:
  `git checkout -f <pin>` + `git clean -fdx -e build-native`, then the
  Docker recipe (ccache required, static OpenSSL flags, `--network host`,
  uid 1000 via inner `su builder` script — see section 9 + daily memory).
- Disk: 42G free (91%). Cleanup done this session: 228 old experiment
  dirs under `~/.cache/zvec-grep/` deleted (~21G; kept the cargo target,
  `co-resident-20261210` receipts, top-level logs/plans), repo `.tmp/`
  cleared, stale SDK copies in the shared target dir deleted
  (`debug/libzvec_c_api.so` e324-era + `zvec-prebuilt` f9d83-era).
  One leftover needs owner sudo: `~/.cache/zvec-grep/rc4-native-sdk-20261207`
  (924M, root-owned from a Docker build):
  `sudo rm -rf ~/.cache/zvec-grep/rc4-native-sdk-20261207`.
- Worktrees: main + `zvec-grep-batched-readback-20261206` (30 dirty lines,
  someone else's WIP — do not touch, unchanged this session).
- Bench artifacts (kept, overwrite-only paths): subset workspace copy at
  `/tmp/ricons-sample` (Esign_NET8, 677 files — note: the original lived in
  the deleted cache; this copy is at /tmp and may not survive reboot) and
  `~/.cache/zvec-grep/fts-bench/ws` (copy of `Ricons/Ricons`, 765 .cs files,
  index deleted; logs + baseline query captures in the same dir).
  Measurement helper: `/tmp/measure_run.py` (thread-CPU sampler + spawn zg).

### 10.2 Measurement validity audit — read this before quoting any number

**Trap found:** `cargo build -p zg-cli` does **not** relink the `zg`
binary (`zg-cli` is library-only; the binary crate is `zg` in
`rust/crates/zg/`). Several of this session's early builds used `-p zg-cli`,
so `debug/zg`/`release/zg` silently stayed at Dec-10 morning builds
(09:20 / 10:36). Correct commands: `cargo build --bin zg [--release] --jobs 8`.

Consequences, by measurement:

- **INVALID (same stale binary, deltas were load noise):** this session's
  debug A/B series attributing ast_walk changes to AST commits
  (10.45s -> 8.75s after cursor fixes; flat-array 10.40s; ChildScan 8.72s).
  The flat-array experiment in particular was **never actually measured**;
  its revert was based on invalid data (decision stands on "no evidence of
  benefit", not "evidence of loss"). All such percentages in commit
  messages of `8193f3d8`/`5ee1967f` should be read as unmeasured.
- **INVALID for release conclusions:** debug-build thread sampler
  (embedding pool 37s CPU is a debug-build artifact).
- **VALID:** FTS A/B old-vs-new SDK this session (binary constant, native
  lib swapped via `LD_LIBRARY_PATH`; wall inconclusive, query results
  identical). All cargo-test-based results (extraction 75, indexing 112,
  csharp_symbols 4 — cargo test builds current code).
- **VALID (previous session):** Ricons harness e2e numbers (§9/§11 of the
  investigation doc: 482-483s wall, ast_walk 58.8->82.1s, commit -13%) —
  produced by the `real_workspaces_co_resident` cargo-test harness built
  from then-current sources. Tokenizer A/B and scalar-L1 subset insert
  timings (harness timeline, native-dominated) likewise.
- **STALE-BINARY (previous session):** CLI subset runs using
  `release/zg` built 10:36 (thread attribution ~36% driver, subset entity
  counts 55,920 pre-dating the parser-descent fix). The driver conclusion
  was re-measured this session with a correct binary and **stands**
  (below); the specific stale numbers should not be quoted.

### 10.3 Fresh release measurements (correct binary, subset 677 files)

Release subset (`/tmp/ricons-sample`, --debug timings, entities 57,921):

| Stage/metric | Run-to-run |
|---|---|
| parse | 1.85-2.23s |
| ast_walk | 3.50-5.14s |
| - walk_classify (call only) | 0.004s |
| - walk_kind (is_scope/is_entity + should_*) | 1.37-2.00s, of which **js_facts 1.20-1.21s** |
| - walk_resolve | 1.20-1.80s **before dedupe -> 0.04-0.06s after** |
| - walk_scan (needs_scan + ChildScan) | 0.16-0.25s |
| - walk_extractors | 1.35-2.02s = suffix 0.79s + doc 0.32s + signature 0.24s + name 0.004s |
| prepare / commit / optimize | 8.8s / 6.7s / 8.1s (aggregates overlap) |
| wall | 17-24s (host-load dependent) |

Thread sampler (release, /proc utime+stime deltas): one driver thread
**16.7s CPU in 20.9s wall (busy 80%)**, embedding pool **1.37s CPU total**
(potion fast path is genuinely cheap; the 17.3s aggregate is wait
accounting), total CPU 61s ≈ 2.9 cores on a 20-core host. The driver
thread (inline prepare + sync commit + seal) is the critical path; see
the investigation doc §12. Note the subset is JS-bundle-heavy
(227 JS files incl. pdf.worker.js 1.4MB, amcharts 950KB) — do not
extrapolate its JS-fact costs directly to Ricons (C#-dominant), where the
harness ast_walk of 82.1s/482s wall remains the reference.

### 10.4 What was implemented and verified this session

- **FTS (patch 0013, `43a166d2`):** `insert_bulk` groups token positions by
  sorting token indices by (term, position) instead of a per-doc
  `unordered_map` + per-term vectors; spill budget 64MiB -> 128MiB.
  Tokenizer deliberately unchanged (A/B was within noise; the cost is the
  HMM mechanism, not the tokenizer choice). Verified: SDK stamp/symbols/
  GLIBC OK, FTS CLI queries identical old-vs-new on a 765-file slice,
  `fts_query` 1 passed. Wall A/B inconclusive (host load).
- **AST allocations:** cursor iteration in walk (`e62f34ec`), ERROR scan
  via TreeCursor (`753f19f3`), cursor iteration in adapter helpers
  (`8193f3d8`), ChildScan single-pass entity metadata (`5ee1967f`),
  JS-facts dedupe (`082dff08`: resolve bucket 1.20-1.80s -> 0.05s).
  Semantics gated by extraction 75 + indexing 112 + csharp_symbols 4.
  NOTE: the *performance* claims in `8193f3d8`/`5ee1967f` commit messages
  rest on the invalid A/B series (§10.2) — code correct, deltas unmeasured
  until the release re-measurements in §10.3 (which show ast_walk now
  3.5s on the subset with all fixes in).
- **Traversal experiments (both reverted, not in tree):**
  flat-array preorder + frame processing measured properly this time:
  ast_walk 4.73/4.82s vs recursive 5.14/4.60s — neutral, reverted for
  complexity. Iterative DFS with per-frame TreeCursor: 6.49/5.42s —
  slower, reverted. Draft code may survive in `/tmp/flat_walk2.rs` and
  `/tmp/iter_walk.rs` (not committed; treat as scratch).
- **Archify diagram:** `rust/docs/pipeline-20261210.html` (+ `.dataflow.json`
  source), commit `e872af10`, regenerated this session for the new bucket
  numbers (see its cards). All finalize gates pass.

### 10.5 Open issue found: engine_storage 4 failures (pre-existing)

4 tests fail (`case_distinct_stored_paths...`, `missing_ignore_files...`,
`initial_build_publishes...`, `rebuild_publishes...`) — all FTS-search-
returns-empty on small/tempdir workspaces. Reproduced identically with
old SDK (ff1ed136) and new (0d493267), all invocation modes, code at
`c160f381` too — **not** caused by this session's changes. May be a
stage-D-era small-index/append-path regression or environment drift since
Dec-10 morning (when 17 passed was recorded, possibly on the pre-stage-D
SDK). Needs its own investigation: start from a minimal in-process
repro (index one temp .txt, close, reopen, FTS query) against
patch-0011-era vs current SDK. Do not quote "engine_storage green" until
resolved. (`fts_query` 1 passed; the other 13 engine_storage tests pass.)

### 10.6 Designs ready, NOT implemented

**(a) Parallel extraction (Axis A).** Split `prepare_candidate` into
head (driver: read/decode/hash) -> `spawn_blocking` task (extract + bind +
fragment materialization + fingerprint hashing; pure CPU on owned data,
model hints precomputed on driver) -> tail on driver (reconcile storage
reads, payload calc, metrics merge, existing batch/embed/commit).
Admission stays driver-side via `Budget`; in-flight extraction futures
capped and collected with the same pattern as embedding futures
(`FuturesUnordered` + drain-one-if-full; window drain collects all first).
Semantics preserved except completion-order commit/doc-id assignment
(already nondeterministic via embedding futures today); per-file failures
keep today's path; `JoinError` stays fatal.
**Cap decision (owner direction):** conservative default
`clamp(available_parallelism()/4, 1, 8)` (8 cores -> 2, 20 cores -> 5),
plus env override `ZVEC_PREPARE_CONCURRENCY` for the sweep
(1/2/4/8/16 on release subset: wall + sampler + ctx switches) before
finalizing the formula. Rationale: reserve cores for embedding pool,
RocksDB threads, driver, and co-resident query latency (F17).

**(b) CSR arena + reverse DP predicates (Axis B).** Convert the parsed
tree once into a flat arena (`kind_id`, `field_id`, byte range,
first_child/next_sibling/parent indices), then: (1) stackless preorder
processing over index hops (no recursion, no per-node cursor);
(2) one reverse pass computing subtree predicates bottom-up
(`contains_function_declarator`, `contains_class_body`,
`contains_function_value` with the exact call/arguments-only semantics)
in O(1) amortized per node — this deletes the per-candidate subtree
searches behind the js_facts bucket from the *actual* traversal instead
of from the decision point; (3) JS suffix/exported-object answers from
frame context instead of ancestor climbs. Expected (subset release,
extrapolated from buckets, **unmeasured**): js_facts 1.21s and most of
suffix 0.80s largely disappear; signature/doc string-building remains.
Risks: exact predicate semantics, C# file-scoped swap in frame logic,
Python decorated descent targets, remapped-entity handling. Gates:
extraction 75 + indexing 112 + csharp_symbols 4 + subset entities
57,921 + metadata snapshot equivalence.

**(c) Scalar level-2 (from §9, unchanged):** cumulative rotation builder
in C++ (stage G, patch 0014), no new public cAPI needed (internal
bulk_mode mirror of FTS; Rust-side is impossible without replicating
`InvertedIndexCodec`). Still gated on measuring background compaction
CPU at Ricons scale to justify it.

### 10.7 Test invocation that works (corrected)

```
# ALWAYS build the real binary with --bin zg; -p zg-cli does NOT relink it.
cd rust
cargo build --release --bin zg --jobs 8        # or debug: cargo build --bin zg
env -u ZVEC_PI_OBSERVABILITY -u ZVEC_GREP_OBSERVABILITY_HOME \
    -u ZVEC_GREP_OBSERVABILITY_MODE -u ZVEC_GREP_OBSERVABILITY_CAPTURE \
    ZVEC_JIEBA_DICT_DIR=/home/masis/src/zvec-grep/native/prebuilt/jieba-dict \
    ZVEC_LIB_DIR=/home/masis/src/zvec-grep/dist/native/linux-x86_64 \
    cargo test -p zg-engine --lib <filter> -- --test-threads=1
# Integration binaries (engine_storage, csharp_symbols): run directly with
# LD_LIBRARY_PATH=$PWD/dist/native/linux-x86_64 from rust/crates/zg-engine,
# because .cargo/config forces the Oct-31 rollback lib for cargo children.
# Subset timings: zg --index <root> --rebuild --mode direct \
#   --embedding local/potion-code-16m-v2 --device cpu \
#   --embedding-concurrency 2 --debug   (stage timings JSON on stderr)
```

### 10.8 Open decisions for the owner

1. Push the 24 local commits?
2. Implement parallel extraction (design §10.6a) and sweep the cap, or
   first do the arena+DP experiment (§10.6b), or both in that order?
3. Investigate the engine_storage 4 failures (§10.5) — suspected
   stage-D small-index/append regression; fix before further FTS work?
4. Scalar level-2: measure compaction CPU first, or build stage G?
5. Driver decoupling (the 80%-busy thread) — still the wall-clock prize
   at Ricons scale; parallel extraction is the cheaper partial step.
6. Rerun full Ricons e2e (harness) on current code + SDK 0013 to replace
   §9 numbers (single-run, pre-dates this session's fixes)?

### Exact next authorized action

None until the owner picks from §10.8. When picked: implement in logical
commits, focused tests during work, **build binaries with `--bin zg`**,
rebuild+benchmark after native changes, per standing instructions.

---

## 11. Addendum (later same night): tokenizer decision executed, arena rejected

Supersedes section 10.8 decisions 2 (partially) and the "exact next
action" line. State: `main` 30 commits ahead of `origin/main` including
this docs commit; tree clean except profile/build-clone internals.
SDK: `490520c8...` (stamp `e3f56fe5`), patches 0001-0015, profile
stage H (`948` lineage: stage G `949f0d5` CodeTokenizer + stage H
Hebrew fall-through fix). Commits since section 10: `27606413` (this
handoff) -> `01eb986e` (e2e rerun docs) -> `dd718a42` (parser pooling)
-> `4f13d581` (patches 0014+0015) -> `3487c908` (FTS_CONFIG = "code").

Resolved by measurement + owner direction ("algorithm before hardware"):
FTS tokenizer is now `code` (not jieba, not standard) — see
investigation §14 for the full comparison. CSR-arena walk was built by
a subagent, benchmarked interleaved, found neutral, and reverted;
recursive walk + ChildScan + JS-facts dedupe stands. Parser pooling
landed (+~6% parse). Suite SIGBUS episode documented in §14.5 —
believed load-related mmap race, monitor.

Still open (owner picks): push 30 commits? parallel extraction
(design §10.6a) vs driver decoupling; scalar L2 measure-or-build;
engine_storage 4 failures (§10.5, unchanged); sudo cleanup of
`rc4-native-sdk-20261207`. E2E methodology note: always
`cargo test --release` for harness numbers comparable to §11/§13/§14
(debug harness read 1,235s on identical code).

### Exact next authorized action

None until the owner picks from the open list above.

---

## 12. Addendum: walk-context threading landed (ast_walk halved, e2e 360s)

Supersedes section 11's open list where noted. Commits since §11:
`b38ac4c9` (walk context) + this docs commit. `main` is 32 commits
ahead of `origin/main`, tree clean. SDK unchanged since §11
(`490520c8...`, stamp `e3f56fe5`, patches 0001-0015, profile stage H).

What landed: `WalkContext` threading in the recursive extractor walk
(exported-object name/flag + wrapper-doc cache per frame) eliminates
per-entity ancestor climbs in scope suffix, JS facts gating, pair
exported checks and wrapper documentation. Measured (interleaved
subset A/B, parse-normalized): ast_walk -54%; Ricons e2e pass
**360.4s** (was 483.6s code-tokenizer-only, 482.1s jieba baseline),
ast_walk 38.0s, entities identical 1,166,508. Details in
investigation §15. The arena experiment remains reverted; context
threading captured most of its theoretical gain at a fraction of the
risk. Remaining walk floor is signature/doc string building.

Still open (owner picks): push 32 commits? parallel extraction
(design §10.6a) now attacks a prepare stage that is 135s of 360s wall
(commit 148s and seal 62s are the larger driver segments — driver
decoupling may now outrank parallel extraction); scalar L2;
engine_storage 4 failures (§10.5); sudo cleanup of
`rc4-native-sdk-20261207`.

### Exact next authorized action

None until the owner picks from the open list above.

---

## 13. Addendum: driver decoupling + FTS spill v2 (stage K)

Commits since §12: `f16f742c` (stage J contracts + disjoint timers),
`eb13f810` (spawned embedding tasks), `2f00edd7` (phased bulk ingest),
`38c233af` (stage K spill v2 + ci-sdk fix). SDK stage K (patch 0018),
built in ubuntu:20.04 as uid-1000 builder with explicit static OpenSSL.

What landed:

- **Embedding batches are spawned `JoinSet` tasks** owning `Arc<dyn
  IndexEmbeddingRuntime>` leases (`IndexingContext.embedding_models` is
  now `Arc<[Arc<dyn …>]>`); driver no longer polls futures to make
  progress. Drain semantics (in-flight bound, window drain,
  settle-on-exit, draining-failure tests) unchanged.
- **`bulk_ingest_files` is phased**: validate + directory resolution
  under a short write lock; encode + native entity/fragment writes with
  NO state lock (Arc-cloned collection handles; `Fragments.indexes`
  became `Arc<Collection>`); graph + file rows + counters under a short
  write lock. File rows still publish last.
- **FTS spill format v2**: term written once per group with entry
  count; positions delta-varint in the run file (was: term repeated per
  entry + raw u32 positions). Internal to one seal; RunReader keeps the
  stage-I EOF-vs-truncate hard failure.
- Walk sub-timers are now disjoint (no double-counting into parents);
  single-writer contracts on bulk accumulators are debug tripwires.

Measured (Ricons e2e, release harness, index-only): pass **364.3s**
vs 360.4s walk-context baseline — unchanged within noise; entities
identical 1,166,508. index_embedding aggregate 9.1s. The decoupling
wins are structural (driver never blocks to poll embedding; store lock
no longer held across native ingest, so co-resident queries are not
stalled behind a bulk write) — co-resident query latency was not
measured in this pass (queries skipped). Do not read the wall delta as
a decoupling regression or a spill-v2 regression; both are sub-noise
at this profile.

Gates: `pipelines::indexing` 112 passed on stage K; full lib suite
846 passed / 2 failed — the 2 failures
(`fresh_build_bulk_ingestion_*` in tables_tests, file rows invisible
after finalize) reproduce identically on the stage-J SDK and on
pre-1b code: **pre-existing**, same family as the earlier
engine_storage failures, not caused by 1b or stage K. Owner follow-up
recommended.

Still open: scalar cumulative builder (needs a memory-bounded design
and a compaction-cost measurement before touching the Merge path);
co-resident query-latency measurement of the phased lock; the 2
pre-existing tables_tests failures; pushing this batch.

---

## 14. Addendum: scalar seal measured — cumulative builder NOT worth it

Stage M measurement (timers in native scalar seal path, Ricons e2e
release, pass 432.8s under load; patch since removed, profile commit
kept in the native profile tree). Totals across all segments/columns
(9.71M postings, 18-20 segments capped at 65,536 docs):

- bulk flush (all WriteBatch writes during ingestion): **12.36s**
- generate_statistical_indexes (all columns): **3.58s**
- indexer flush at seal: 0.55s; explicit compaction at seal: **0.45s**

Scalar-attributable total ≈ 16.9s of 432.8s wall (~4%), and most of
that is the unavoidable memtable writes themselves. The Merge-operand
compaction work the cumulative builder targeted measures 0.45s at
seal (small segments + single-operand fast path). Best-case saving
from an in-RAM accumulator is well under 1% of wall — **do not build
it**. The 64.4s forced_seal_fragments is overwhelmingly FTS seal +
vector/segment work, not scalar. Caveat: explicit seal compaction
only; background compaction during ingestion was not separately
timed, but at 65k-doc segments it has little operand backlog to
merge. If segment caps grow large, re-measure before revisiting.

Largest scalar consumer was fragments.file_name bulk flush (3.47s,
2.59M entries, range-opt off so no stats) — even eliminating it
entirely would be <1% wall.

---

## 15. Addendum: native-side profile coverage (stage N measurement)

Stage N timers (native: FTS insert_bulk + bulk_finish, vector
insert/flush; Rust: phase-2 encode vs write inside bulk_ingest_files)
were added because the Rust observability timers stop at the FFI
boundary: index_commit and index_forced_seal_fragments are single
opaque native calls. Measured on Ricons e2e release (two runs, pass
513-520s under desktop load ~22; clean-machine reference 364.3s —
proportions are the signal, absolutes inflated ~1.4x). Entities
identical 1,166,508 both runs. Measurement patches removed after
use; dist SDK rebuilt clean (stage K, patches 0001-0018).

Findings:

- **FTS is the largest attributed native segment**: insert_bulk
  (tokenize + accumulate + spill) 34.4s; bulk_finish (final spill +
  k-way merge + bitpack + positions) 57.7s — 62% of
  forced_seal_fragments (93.1s). FTS total ≈ 92s across phases.
- **Vector is negligible**: inserts buffer into the segment memory
  store (VectorColumnIndexer::insert never called during ingestion);
  flush total 1.51s across 44 indexers.
- **Embedding negligible**: 11.6s aggregate.
- **Commit split** (index_commit 232.1s): encode_entities 7.5s,
  write_entities 21.6s, encode_fragments 13.4s, write_fragments
  **177.7s**. Inside write_fragments, attributed native work is FTS
  insert 34.4s + scalar flush ~13s; **~130s remains unattributed**
  inside native insert_docs (Doc conversion + memory-store doc
  insert incl. text/vector payloads). Next measurement target if
  commit is pursued: split cAPI convert vs memory-store insert vs
  segment doc-row write.
- Seal remainder after FTS finish + scalar (~5.6s) + vector flush:
  ~28s unattributed (doc-store SST flush + optimize_segments merge).
- Scalar numbers reproduce stage M (bulk_flush 14.1s, stats 4.1s).

Updated bottleneck ranking: (1) driver-serial prepare 173.5s
(parse 80.1 + walk 45.9 — parallel extraction attacks this);
(2) write_fragments native insert 177.7s, mostly unattributed
convert/memory-store; (3) FTS seal finish 57.7s. Embedding and
vector are closed questions. Caveat: one timer bug found and fixed
mid-measurement (encode_fragments first run inflated; discarded).

---

## 16. Handoff: full measurement record (scalar §14 + native coverage §15 + resources)

Written because the owner closed the session after this investigation
and explicitly does not want to re-run measurements. Everything below
is measured evidence from 2026-12-11/12 runs on this host (20 cores).
Raw logs kept outside the repo:
`~/.cache/zvec-grep/fts-bench/e2e-stageM2.log` (scalar),
`e2e-stageN.log` / `e2e-stageN2.log` (native coverage; N1 has the
discarded timer bug, use N2), `/tmp/res-full-stdout.log` (resource
sampler rg stdout). Profile-tree commits for re-adding timers:
`e5d16c5` (stage M scalar) and `03255bb` (stage N FTS/vector) in
`.local/native/zvec-native-profile`; export with
`git diff HEAD~2 HEAD~1` / `git diff HEAD~1 HEAD` if ever needed.
Measurement patches 0019/0020 were removed from `native/patches/`;
dist SDK is clean stage K (patches 0001-0018).

### Reproduction commands

Harness e2e (index-only, rebuilds the Ricons index in place):

    cd rust && env -u ZVEC_PI_OBSERVABILITY -u ZVEC_GREP_OBSERVABILITY_HOME \
      -u ZVEC_GREP_OBSERVABILITY_MODE -u ZVEC_GREP_OBSERVABILITY_CAPTURE \
      LD_LIBRARY_PATH=$PWD/../dist/native/linux-x86_64 \
      ZVEC_JIEBA_DICT_DIR=$PWD/../native/prebuilt/jieba-dict \
      ZVEC_LIB_DIR=$PWD/../dist/native/linux-x86_64 \
      ZG_MEASURE_INDEX_ROOT=/home/masis/itc/Ricons \
      ZG_MEASURE_QUERY_ROOT=/home/masis/itc/Ricons \
      ZG_MEASURE_QUERY='pdf export controller' ZG_MEASURE_SKIP_QUERY=1 \
      ZG_MEASURE_OUT=~/.cache/zvec-grep/fts-bench/e2e-out.jsonl \
      CARGO_TARGET_DIR=$HOME/.cache/zvec-grep/rust-target-recovered-20261105 \
      cargo test --release -p zg-engine --test runtime_starvation \
      real_workspaces_co_resident -- --ignored --nocapture --test-threads=1

Resource sampler (direct binary mode; script was /tmp/resource_sampler.py,
0.5s polling of /proc/<pid>/task/*/stat utime+stime grouped by comm,
VmRSS/VmHWM maxima): `zg --index /home/masis/itc/Ricons --rebuild
--mode direct --embedding local/potion-code-16m-v2 --device cpu
--embedding-concurrency 2` with the same env minus observability vars.

**CRITICAL GOTCHA (bit the scalar measurement once):** stale copies of
`libzvec_c_api.so` under the cargo target dir (`release/` and `debug/`)
shadow `LD_LIBRARY_PATH` because cargo prepends the binary's directory.
Symptom: timings print but no `[scalar-profile]`/`[fts-profile]` lines
(old stage-I lib hash 74ef3975 loaded). Before any native-timer run:
`find $CARGO_TARGET_DIR -name libzvec_c_api.so -delete` and verify no
copies remain; keep exactly one SDK copy at `dist/native/linux-x86_64`.

### Measured numbers (Ricons: 26,170 files, 1,166,508 entities)

Stage M — scalar seal breakdown (9.71M postings, segments capped at
65,536 docs, 40 indexers):

- bulk_flush (WriteBatch writes during ingestion): **12.36s**
- generate_statistical_indexes: **3.58s**
- indexer flush at seal: 0.55s; explicit compaction at seal: **0.45s**
- Scalar total ≈ 16.9s of 432.8s pass (~4%), mostly unavoidable
  memtable writes. Decision: **scalar cumulative builder rejected**
  (best case <1% wall). Largest single scalar consumer:
  fragments.file_name bulk flush 3.47s / 2,589,086 entries (range-opt
  off, stats_ms=0). Per-column table in the stage-M2 log.

Stage N — native coverage inside the two opaque FFI calls (two runs,
pass 513-520s under desktop load ~22 from zen-browser/spotify;
clean-machine reference pass 364.3s, so absolutes inflated ~1.4x,
proportions reliable):

- FTS insert_bulk (tokenize + accumulate + spill): **34.4s**,
  1,294,543 calls, 671.7MB text (~26us/doc).
- FTS bulk_finish (final spill + k-way merge + bitpack + positions +
  stats + durable marker): **57.7s** = 62% of
  index_forced_seal_fragments (93.1s). Largest attributed native segment.
- Vector: **negligible**. VectorColumnIndexer::insert is never called
  during ingestion (vectors buffer in the segment memory store);
  flush total **1.51s across 44 indexers**.
- Embedding: **11.6s** aggregate. Closed.
- Commit split (index_commit 232.1s aggregate): encode_entities
  7.50s, write_entities 21.59s, encode_fragments 13.35s,
  write_fragments **177.73s** (phase 2 ≈ 95% of commit; phase1+3 ≈ 12s).
  Inside write_fragments only ~47s is attributed (FTS insert 34.4s +
  scalar flush ~13s); **~130s unattributed** inside native
  insert_docs — cAPI Doc conversion + memory-store doc insert (text
  and fp16 vector payloads) + segment doc-row writes. Next split
  point if pursued: c_api.cc convert loop vs memory_store_->insert
  (segment.cc:1084) vs segment doc-row write.
- Seal remainder: 93.1 − 57.7 (FTS) − ~5.6 (scalar) − 1.5 (vector
  flush) ≈ **28s unattributed** (doc-store SST flush +
  optimize_segments merge pass).
- index_prepare 173.5s driver-serial: code_parse 80.1s, ast_walk 45.9s,
  read_source 11.4s, fingerprint 7.8s, bind_entities 3.4s.
- Timer bug caught mid-measurement: first encode_fragments timer was
  anchored outside the chunk loop (quadratic overcount, read 149.3s);
  fixed by anchoring per chunk. Run-1 enc_frag number discarded.

Resources (direct binary sampler run, exit 0):

- Wall 352.6s (direct mode; desktop load may inflate wall slightly —
  CPU/RSS are process-local and unaffected).
- **Peak RSS 4,513MB, VmHWM 4,566MB** (whole process; not split by
  component — contributors inferred: RocksDB memtables across open
  collections/segments, FTS accumulators per live segment, memory-
  store doc/vector buffers pending segment flush, in-flight embedding
  batches, model).
- Total CPU **1,285.4s** = 3.65 cores average. By thread comm:
  `zg` (driver + rayon pools share the comm name — not separable by
  sampler) 1,192.6s; `zg-model-comput` (embedding) 54.8s (4.3%);
  `rocksdb:high` 24.1s + `rocksdb:low` 4.5s (background compaction
  28.6s total — corroborates the scalar-compaction finding);
  `tokio-rt-worker` 9.4s.
- Index size on disk: **4.3GB** (`.zvec-grep/index`).

### Updated bottleneck ranking and next targets (ranked)

1. Driver-serial prepare (173.5s) → parallel extraction (offload
   parse+walk per file to a bounded pool; design exists from earlier
   session work, not implemented). Note stage-J single-writer
   contracts: extract is pure-CPU on owned data, safe to parallelize
   across files, never within one tree-sitter tree.
2. write_fragments unattributed ~130s inside native insert_docs →
   split convert vs memory-store vs doc-row before optimizing.
3. FTS bulk_finish 57.7s → split merge vs bitpack-encode vs
   positions-CF writes vs marker flush (fsync?) if pursued.
4. Seal remainder ~28s → split doc-store SST flush vs
   optimize_segments.

Closed questions (do not re-investigate without new evidence):
scalar cumulative builder (rejected, §14), vector insert/flush cost,
embedding cost, scalar stats generation cost, explicit seal
compaction cost. Co-resident query latency under the phased store
lock (§13) remains unmeasured — run the harness with
ZG_MEASURE_SKIP_QUERY unset/0 if needed; that is a measurement of
latency, not a re-run of the above.

### Exact next authorized action

None until the owner picks from the ranking above. Tree state at
handoff: main pushed through §16; untracked files `PLAN.md` (repo
root) and `rust/rust-architecture.html` are not ours — left untouched.
