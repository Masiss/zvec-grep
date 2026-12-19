# Indexing root-cause analysis — canonical main / Potion CPU

**Status: DONE for the authorized v6 campaign.** Both scratch arms completed;
arm A captured the full 16-minute idle window and arm B recorded native call,
Doc-lifetime, and allocator counters. No engine source, installed runtime,
model, or production index was changed. V5's CPU guard failure and all receipts
remain preserved.

The strongest measured latency target is serial finalization: `index_optimize`
ran for 17.52 s of 41.36 s engine time in unpreloaded v6 arm A, and the fragment
collection's native optimize call alone took 18.95 s in diagnostic arm B. That
collection combines FTS text and HNSW vectors, so its internal FTS/HNSW split
is not measured. The source audit also confirms a container-detection defect:
zvec's default soft budget and worker counts follow host RAM/CPU because its
cgroup detector misses this nested systemd scope. Native Doc estimates peak at
4.2 MB while the probe records roughly 894 MB of free glibc arena at direct-arm
exit, making allocator retention a concrete memory-lifecycle finding. Full
extraction/embedding/queue interval attribution and allocation stacks remain
unavailable; stage sums must not be treated as disjoint wall shares.

## Scope and frozen provenance

- Source: canonical `main` commit `7a2d1baf04f7cd39c7a49b1638272651e63dcd6d`,
  tree `6f167ec0295384efb339e26a5d81102fafd4fabc`. Its frozen `git archive`
  hash is `7f4f06711bb19717dc68243b54b2d6d7c742bfa85b7b5dc3dfdd1dab053543ba`;
  each extracted arm has 5,202 regular files / 279,269,652 bytes. That is the
  frozen archive's regular-file total, not the scanner-eligible or successfully
  indexed source-byte count; exclusions and per-file caps reduce that set.
- Binary: release `zg` built offline/locked with rustc 1.98.0, Cargo 1.98.0,
  zvec 0.8.0 / index format 3. SHA-256
  `3f0cabec31197fd70edc08a1cf39ba1e317cb59efeb64fbfc7d537887b6a8c09`.
  Build-info reports the exact main commit and `dirty=true` because four
  untracked report/plan files were present at build time; `git diff` is clean,
  so tracked code matches that commit. The build identity is recorded in
  `raw/runtime-provenance-v1.json` and its target-size correction in
  `raw/runtime-provenance-v1-errata.json` under the task cache.
- Native pair matches the running RC3 identity: zvec SHA-256
  `5093c7d722304b0efaa7425f206456ca902dc377d5a0ae8056f1c5c010fe763e` and
  ONNX Runtime 1.21.0 SHA-256
  `3c8181b339025dd18899916357e74290029722e1d5a5778b4071a733f813420d`.
- Potion: `local/potion-code-16m-v2`, CPU, revision
  `e9d2a44ca6a05ac6685f3b23709ea57eb7352d5b`; model SHA
  `75cf7a6c2171b230ad19b1e7d8e0b1aee86da5a02af8e7cacedd9921d227623c`,
  tokenizer SHA `107bbdcbad4bff1d299b7a4c3a2fb17c52890688b7dd0e4c9deab79d3c4f3d45`.
  Index concurrency remained 2, model batch size 256, max input tokens 1024,
  and file-size cap 2 MiB. The model cache was local; the successful build
  retry used `ORT_DYLIB_PATH` to the matching local library, with network
  disabled.
- Both source roots were independent extractions. The task-specific run
  manifest is `raw/run-manifest-v3.json` (SHA-256
  `6cd4230a35fae566cb1d9ae8c738adb73f0e6837c496567c1a2314c6cbaf0104`). The
  runner is `run_index_arm.py` (SHA-256
  `62d66f38ba0854c3e2e3fe5a11d43abea8dd9c89c6231483f47683e69b1e92cb`).
  V3/v4/v5/v6 used separate pre-registrations, manifests, runner hashes, and
  fresh workspaces; no previous scratch index was reused.

## Attempt receipts

Primary receipt SHA-256s (files remain in the task cache): arm A admission
summary `7494861aad40d8576027eb9de27520c243c164ededb2fa48521e325a4aba4bef`
and timeline `8178ed7b27568269798fe4b2bd86d2e4a99f4a7161842a5a52ba013862cfde6f`;
arm B outcome `b0231dbd5e7a0078a13b9eb39790fb8282992a890d915ba4a39a7bb050aa61ad`,
timeline `88fff8f87b2019544d912e9bd85b777bc9de06cc182834167e65584930867294`,
samples `b04aaef79ea20b7a84755ea1f8022b270c3d038bfd468332b688eb93e79ad9fa`,
native boundaries `ca8ad0636c1a1a061556cfee32bc2147a537f154b71404a29e0f77ff153536fb`,
and native partial summary
`65bc6f08e483fa79417b1dfea4c6acf7fb10a54ae091b1888e9b6b1db85fd384`.
V4 plan SHA-256 is
`2489f4e85ff4e4b254167d24427d7671ae90a8626a808e4ede95a0e59c2928ff`,
pre-registration `c1c4dd1ae502e665f69554ea7b1dab6e9fea7e21a578481c8354c87e20db710e`,
manifest `77a64ce571b1a397082e6c857b070e526de9750d8d69bfb4c545c26098a38749`,
and runner `3b1a5df6f9133f941aa046f9fd6f7d4f109a72609e62c00bdf2c10350433ac94`.
V4 arm A outcome `3fbb099ca88d1fcc046f67a23b449d47cfc27d3f95d1b88ccf924326abb5bf3d`,
timeline `1607d7f773ec9687c93ee0d5b00a8ff850734622d281732a4f78911927028d40`,
samples `f8d702a382f4a4e11bfa6b7487a3f509ce22882d4632dd717a950268d4e944c6`,
commands `b4f61ad4ac31a9be0c6c900b3e2633aa11f470f8b909d941e6c447242f12628c`,
and server-readiness log
`cc3cb18f780cce0d7edfe54d7f8ca78a5d82661560f5e5dbfb622d8b083adef2`.
V5 plan SHA-256 is `de3db94a14f3e5e8a99cb61b949bb3521d785ff157d041ed804159969a64e799`,
pre-registration `9aaf199cbd629df19a87296b5e51193cede3b88a2edd95ecaf11afab0cdc97c7`,
frozen manifest `e32c4681e12a4a2d69fde3bb6d88d089ba149eb507cf5cd62479d1bf703753ac`,
and runner `31645f38eb1603b0be468ee4d27e3678d3b5ed252fcad887f4f09509dc3b483e`.
V5 arm A outcome SHA-256 is `8a2f4f9f9462fca820a569b43c10a0d21459fdbb2c564965c35c7499c19b9f8c`,
timeline `b12f676fce6db713a43c8804e9dc9a522114f0ab2cae1fa4718d0a990810a015`,
samples `4410de49246640c30d985f8d6da7f0eddfcf51f117dcaff05297f5a09d6a9009`,
index log `0f92965e52eb0fe932a2173adb45452284eaaa3219dcf9934739b378b5532785`,
and commands `7dc1350df959af7a7ce4f36e7fbbce85d0ad8b514ad9670c59e74008e1758579`.
V6 plan SHA-256 is `e0b49235554eb24c389e8152b25164ee9fff048f5689329e9006c54e232341a0`,
pre-registration `ceae981131b8e6dbc42729e6ab65f673797f6b62275e2f237c6d826c98bcfe42`,
manifest `781d752fc713bb540c026d662dc08e7eb6f709b8af5a1e17bb24452bbf37f9ea`,
and runner `35c25d49fb41d17dcf748b0d2200c07613d17c289ddb6fc6c7432061ad955695`.
V6 A outcome `235ec336c9e3d2d9b419e03983a9966ce24bee01fc6f29d61a40085342fe9659`,
timeline `2560d84e19352f103b42558a638f2c3c6911922a34a69f0e94eeee04830513a5`,
samples `3312b167ba0f8db0b02fe1e10c19701afb1b3490a124f0df87ed4dfabf31e322`,
index log `99db53c1db8226e44b5cb17a00aa59f049fc0a740d73842a50080e4b7d45dc03`,
status log `faae76363e38fbc4ea6fe06cf5ef05a9bb9ff69b098cffad653dfeaf8938f239`,
and commands `ffeddb80f0300fdc3a4592746e37b788781b1fe0849cc37eed3003cba3153f`.
V6 B outcome `e757239b7a5a1d3180cf04c8ca34fb93821344472220c50da42686ee026ed3db`,
timeline `0cd84629cca65e5adfad98f152ce13ea3661eb32bb4b45a755172ecf8564a6d4`,
samples `1dcad0153687797fa909cae5ad9b5bf2d3fbf19ef841992fc27857e36d03055f`,
index log `76781fb3d78d6ad79fd38bb327c2f03ceb479d513e0445bbc9f2890e778790da`,
native boundaries `dfd76dc97379e957dc4e4a52527a06f2a56516f833c924f5758c01fc7c8dd2ff`,
and commands `811cbff9f8bcd400e64e50fab3f2c2b1be85ec1d75138eff9d07944739145a5b`.

### Arm A — clean server lifecycle

The runner rejected arm A before starting the server or touching its scratch
index. Its receipt at `run-a/measure/timeline.jsonl` records
`MemAvailable=4,702,478,336` bytes, below the frozen 4.5 GiB floor
(`4,831,838,208` bytes); disk space was still 17,823,293,440 bytes. Therefore
there are no A timing or memory samples, and no `.zvec-grep` was created in
`run-a/workspace`.

### Arm B — native boundary profile

Arm B launched the exact-main direct CLI with the pre-qualified probe, but the
runner detected a different external process after two samples and sent TERM
only to its own scratch CLI. PID 923112 was the RAG worktree test executable
`/home/masis/.cache/zvec-grep/rag-engine-port-20261127/target/debug/deps/zg_engine-8db87d45f6f0fc5c`
with `--test-threads=1`, outside the benchmark cgroup, at about 0.96 core and
3.7 GiB RSS. I did not signal it. The previously
approved hybrid-query PID 3992842 had already exited; this was a new process,
so the runner correctly treated it as unapproved contention.

The arms were designed for separate questions: A was the server lifecycle and
idle-retention arm; B was the direct CLI with `LD_PRELOAD` native-boundary
instrumentation. A was rejected before launch and B is instrumented, so neither
provides production-serving latency and their wall times must not be compared
as if they were the same runtime path.

The scratch CLI ran 2.075 seconds and exited `-15`; cgroup `oom_kill=0`, so
this was an external-workload guard, not an engine error or memory-cap event.
There is no complete `IndexResult`. The outcome receipt records
`indexed_source_bytes=null` and `storage_bytes_du_sb=10,673,531`: the latter is
only the partial scratch store at `run-b/workspace/.zvec-grep` (temporary build
state and reconciliation files), not a comparable completed-index footprint.
It is preserved and must not be reopened or treated as a ready index. The
partial CLI sample captured HWM/RSS 388,988 KiB, PSS
384,818 KiB (PSS anonymous 339,688 KiB), user/system CPU 1.75/0.32 s; cgroup
CPU delta was about 2.17 s, memory peak 502,415,360 bytes, and swap stayed 0.

The partial native receipt (`run-b/measure/native-boundaries.jsonl`) spans
1.958 seconds and contains 512 paired upsert calls / 2,663 documents. Their
summed call duration is 0.427 seconds (max 17.3 ms); all 512 returned success.
The qualified probe recorded at most 147 native `Doc` handles whose lifetime
was controlled by Rust wrappers, and 268,877 estimated bytes at the same time.
The probe updates that estimate by
calling zvec's `zvec_doc_memory_usage()` after Doc create/field changes and
tracks lifetime through create/destroy wrappers; it is not exact malloc
accounting or Rust-heap usage. `mallinfo2` reached 199,303,136 allocated-arena
bytes and 130,334,720 mmap bytes. The cgroup peaked at
502,415,360 bytes; the CLI process sampled at RSS 388,988 KiB, PSS 384,818 KiB,
PSS anonymous 339,688 KiB, 71 threads and zero swap. The result is censored
before model/index completion and the probe adds instrumentation overhead.
It suggests that early native/libc allocations exceed the live Rust `Doc`
estimate, but it does not attribute those allocations to a specific native
owner or predict the full-index peak. The probe is not a malloc stack profiler.

The progress log had scanned 1,495 pending files and reached model preparation
and reading, but it emitted no completed result. The 512 upserts are only the
early prefix; do not turn them into full-tree throughput or phase percentages.

### V4 arm A — startup aborted before indexing

The owner authorized a new operation after v3; v4 used unique `run-c` paths,
the frozen archive, same main/Potion binary/model/workload, and unchanged
resource limits. Both source extractions matched the frozen archive (5,202
regular files / 279,269,652 bytes each) and contained no `.zvec-grep` before
the run.

At startup, the v4 runner observed an external process PID 3690195 with
`comm=zg`, RSS between 381,676 and 418,404 KiB, and CPU between 1.02 and 1.19
cores across samples. It was outside the benchmark cgroup. The guard triggered
after two samples; the runner terminated only its own scratch server PID
3691719. The external process was not signalled or inspected for arguments or
environment. The existing daemon PID 3159531 was also left untouched.

Independently, the server readiness command in `run_index_arm_v4.py:471–472`
was `zg --server status --check-ready --color never`. The actual CLI rejected
`--color` and printed `Usage: zg --server status --check-ready`. This matches
the current parser: `ServerStatusArgs` defines `home` and `check_ready`, but no
color option (`rust/crates/zg-cli/src/lib.rs:686–692`). Thus the v4 server arm
would fail identity validation even with no external CPU load. The runner
stopped before issuing the index command.

The v4 outcome records `server_ready=false`, `server_status_exit_code=2`,
`index_result_available=null`, `indexed_source_bytes=null`, and a failed `du`
because no scratch index existed. Cgroup memory peak was 24,801,280 bytes,
`oom_kill=0`, and swap remained zero; host MemAvailable stayed around 8.40 GB
and free disk around 16.49 GB. These are startup/guard measurements only, not
indexing RSS or throughput. Per the v4 plan, arm B was not launched and no v4
retry was made.

### V5 arm A — index completed; idle capture stopped by external CPU guard

V5 used a fresh arm-A extraction with all 5,202 files / 279,269,652 regular
bytes verified against the frozen archive. The fixed cgroup was verified as
3,758,096,384 B memory max, zero swap, 200% CPU, 256 tasks. The corrected
`zg --server status --check-ready` contract passed; the scratch index command
then completed successfully.

- **Index result:** 1,495 files scanned/added, zero failed, 23,587 entities
  created; `IndexResult.duration_micros=39,233,806`. Client wall was 40.335 s,
  or 37.1 scanned files/s using the user-visible request wall. The cgroup used
  61.87 CPU seconds over that interval (59.38 user / 2.49 system), about 1.53
  cores. Its 409 CPU periods included 189 throttled periods;
  `throttled_usec=268,458,034` is aggregate thread-throttle time, not wall delay.
- **Stage counters:** scan 0.0498 s; prepare 2.349 s; embedding 15.011 s;
  commit 13.575 s; optimize 20.552 s (including nested fragment optimize
  20.192 s); manifest publish 2.817 s. These are `IndexResult` accumulated
  durations. The six top-level scan/prepare/embed/commit/optimize counters sum
  to 51.54 s, already above the 39.234 s engine duration; they are not disjoint
  intervals. No extraction-vs-tokenization, queue-wait-vs-compute, native
  upsert, or finalize wall intervals were emitted. These counters nominate
  embedding, commit/upsert, and optimize for follow-up attribution, but cannot
  rank their critical-path contribution.
- **Bytes:** `.zvec-grep` occupied 168,898,862 B by `du -sb` after the guard
  stopped the server. `indexed_source_bytes` is null because `status-after-idle`
  was correctly skipped after the abort. The 279,269,652 B archive total is
  not a substitute; source and storage bytes remain separate.
- **Memory:** cgroup peak was 1,489,293,312 B; cgroup OOM and swap stayed zero.
  The main server PID's HWM peaked at 1,191,308 KiB; sampled process maxima
  were RSS 1,177,184 KiB, PSS 1,163,109 KiB, PSS anonymous 1,075,992 KiB,
  and PSS file 90,721 KiB. At the 1m idle checkpoint it
  had RSS 1,137,056 KiB, PSS 1,132,725 KiB, PSS anonymous 1,075,968 KiB, and
  72 threads. At 5m it remained at RSS 1,137,000 KiB, PSS 1,132,622 KiB,
  PSS anonymous 1,075,912 KiB, 72 threads; cgroup current had declined to
  1,239,252,992 B. The process kept about 1.05 GiB anonymous PSS after the
  engine's write-store close. The clean arm had no allocator stack/`mallinfo2`
  probe to distinguish owners. The 900 s model idle TTL was not reached, so
  this does not measure post-model eviction or a 15m/16m residual.
- **Guard / censoring:** after 376 s of idle, external PID 3159531
  (`comm=zg-2c93560`) reached 1.68 CPU cores for two samples and 903,612 KiB
  RSS. At the final sample host MemAvailable was 1,781,383,168 B; it had been
  about 7.27 GB after indexing. The guard stopped only scratch PID 2152814;
  the external process was not signalled. Cgroup OOM remained zero. Because
  v5 pre-registered no retry and sequential arms, arm B was not launched.

The server-side index operation closes its write storage before
publication (`pipelines/indexing/service.rs:409–421`), so the v5 idle samples
were after collection close but before model TTL eviction. V6 below completes
the lifecycle window and native-boundary arm.

### V6 — completed after owner removed host RAM and external CPU stop gates

V6 used new `run-e` workspaces and a new frozen manifest. By explicit owner
request, host `MemAvailable` and external `zg*` CPU remained telemetry but no
longer stopped the run. Hard scope stayed `MemoryMax=3584M`, `MemorySwapMax=0`,
`CPUQuota=200%`, `TasksMax=256`; the 10 GiB disk floor and timeouts remained.
Both arms completed with no cgroup OOM or swap. The runner did not signal any
external process. Arm A host `MemAvailable` reached a low of 2,036,039,680 B
(1.90 GiB) while short-lived external `zg` processes reached about 1.03 core;
the hard cgroup peak was 1.348 GB and disk stayed above 14.51 GB. These values
show the removed host gates were crossed without exceeding the retained hard
scope in this run; they are not a guarantee for a larger corpus.

**Arm A — unpreloaded server path and 16-minute idle:**

- 1,495 files added, 23,587 entities, zero failed. `IndexResult` was
  41.356 s; client wall was 42.801 s (about 34.9 scanned files/s by client
  wall). Indexed source bytes were **19,367,901 B** and `.zvec-grep` storage
  was **168,899,612 B**.
- Cgroup peak was **1,347,842,048 B**. Sampled process maxima were RSS
  1,165,944 KiB, PSS 1,151,668 KiB, PSS anonymous 1,062,136 KiB, and PSS file
  89,532 KiB; sampled HWM was 1,164,964 KiB. The ~1 MiB RSS/HWM mismatch is
  consistent with sequential `/proc/status` and `smaps_rollup` reads; cgroup
  peak is the reliable whole-scope maximum. Swap/OOM were zero.
- After storage close, at 5m the server had RSS 1,043,604 KiB, PSS 1,039,226
  KiB, PSS anonymous 988,260 KiB. At 15m/16m it had RSS 947,912 KiB, PSS
  943,521 KiB, PSS anonymous 924,744 KiB. From 5m to 15m PSS fell 95,705 KiB
  and anonymous PSS fell 63,516 KiB; cgroup current fell from 1,080,823,808 B
  to 989,577,216 B. The timing and size are consistent with the 900 s model
  cache expiry, though no direct model-cache state counter exists. About
  0.9 GiB PSS remained at 16m.
- Host `MemAvailable` varied during the run and was not a gate. The frozen
  preflight recorded a `rustc` process at 149% CPU and a long-lived `zg` daemon;
  one-second telemetry also observed short-lived external `zg` processes near
  one core. Thus v6 latency is workload-contaminated and is not used to replace
  the v5 lower-load speed estimate.

**Arm B — direct CLI plus native-boundary probe:**

- Same 1,495 files / 23,587 entities and 19,367,901 B indexed source; storage
  was 168,898,098 B. Wall was 43.282 s and `IndexResult` 42.468 s. This arm
  used `LD_PRELOAD`; do not compare it to arm A for clean speed.
- The probe recorded **6,369 native upserts**: fragments 1,495 calls / 8.440 s
  summed, entities 1,495 / 0.490 s, files 2,990 / 0.189 s, directories 389 /
  0.013 s. These are native call intervals; surrounding Rust projection and
  reconciliation time is outside those sums.
- It recorded four native optimize calls: fragment collection **18.952 s**,
  files 0.415 s, entities 0.296 s, directories 0.185 s. The fragment collection
  schema contains both an FTS text field and an HNSW vector field
  (`storage/fragments/mod.rs:474–505`); the probe cannot split their internal
  optimize work. The native call aligns with the `index_optimize_fragments`
  stage and explains most of the serial finalization time.
- Across 85,636 created native Doc handles, 85,636 were destroyed and there
  were no untracked handle events. Peak was 1,561 live Docs / 4,200,648 B
  estimated Doc contents; live count and estimate were zero at the final probe
  event. The largest single upsert batch was 780 Docs / 2,205,222 B estimated.
- The probe maps glibc `mallinfo2` `uordblks`/`fordblks`/`hblkhd` to allocated
  arena/free arena/mmapped bytes. Peak allocated arena was 730,822,720 B and
  peak mmapped bytes 130,334,720 B. At the final probe event, after all Docs
  were destroyed, allocated arena was 3,171,248 B, free arena **893,897,808 B**,
  and mmapped bytes 10,530,816 B. This is direct evidence of substantial free
  glibc arena memory retained inside the direct process; it is not an allocation
  stack attribution, and process exit would release the address space.
- Cgroup peak was 1,354,665,984 B, swap/OOM zero. It used 62.97 CPU seconds
  (60.13 user / 2.84 system) over 43.282 s wall. The 433 cgroup CPU periods
  included 175 throttled periods; `throttled_usec` was 232.216 aggregate
  thread-seconds, not wall delay.

The measured critical-path evidence is stronger than the overlapping task
counters: pipeline finalization begins only after all indexing passes finish
(`pipelines/indexing/pipeline.rs:189–217`), and arm A's `index_optimize` was
17.519 s of 41.356 s engine time; fragment optimization was 17.093 s (97.6% of
that finalization interval). Arm B directly measured the fragment collection's
native optimize at 18.952 s. This makes fragment/HNSW+FTS optimization the
largest confirmed serial latency target. Embedding (19.390 s accumulated) and
commit (17.631 s accumulated) remain important, but they overlap and are not
disjoint wall shares. The native `IndexParams::hnsw(metric, 50, 500)` setting
was not changed or benchmarked at alternatives.

### Requested measurement coverage

| Metric | Exact-main evidence | Status / interpretation |
|---|---|---|
| Whole-run wall and CPU | V6 A: 42.801 s client wall, 41.356 s `IndexResult`; cgroup CPU 60.326 s, about 1.41 cores. V6 B: 43.282 s instrumented wall | Both complete; arm B is preload-instrumented and external host load contaminated V6 speed |
| Peak and idle RSS/PSS/anonymous/swap | V6 A cgroup peak 1,347,842,048 B; process HWM about 1.11 GiB; at 5m RSS 1,043,604 KiB/PSS 1,039,226 KiB; at 15m RSS 947,912 KiB/PSS 943,521 KiB/PSSAnon 924,744 KiB; swap 0 | Complete through 16m after close and model TTL; direct arm B cgroup peak 1,354,665,984 B |
| Phase timeline | V6 A `index_optimize` 17.519 s serial finalization; V6 B fragment optimize call 18.952 s. V6 embedding/commit counters 19.390/17.631 s | Native optimize interval is measured; embedding, commit and prepare counters accumulate across overlapping work |
| Index throughput | V6 A: 1,495 files / 42.801 s = 34.9 files/s; V5 A lower-load 37.1 files/s | Use V5 as lower-load reference; do not compare as controlled speedup because V6 recorded external `zg` CPU activity |
| Indexed source bytes | V6 A/B status: **19,367,901 B** | Measured eligible/indexed source bytes; archive total 279,269,652 B remains separate |
| Storage bytes | V6 A: `du -sb` **168,899,612 B**; V6 B: 168,898,098 B | Completed scratch index sizes, separate from source bytes |
| Finalize and idle lifecycle | V6 A close before publication; samples at 1m/5m/15m/16m; V6 B native probe counted upserts/optimize/allocator | Completed lifecycle; glibc counters show substantial free arena retained before direct process exit |

## Findings

### F1 — Timing counters mix task sums and phase wall intervals

**Type:** benchmark/measurement contract defect. **Confidence:** direct.

- `pipeline.rs::index_workspace` starts the engine timer at line 151, records
  `IndexResult.duration_micros` at line 217, and returns after optimize at
  lines 202–244. `service.rs::run_index` then retires the writer and closes
  storage at lines 406–421; the active workspace manifest is published later
  at lines 593–619. The CLI also reads workspace info after the result. Thus
  `IndexResult.duration_micros` omits close/publication and is shorter than the
  user-visible CLI wall time.
- `index_prepare` is recorded per file at `pipeline.rs:852–858`; it includes
  read, decode, extraction, fragment construction and reconciliation, not
  extraction alone. Model preparation is triggered separately at
  `pipeline.rs:954–980` and is not given its own timing. The first Potion load
  (safetensors plus tokenizer) can therefore sit in the engine elapsed gap.
- `index_embedding` is the sum of async outcome durations; batches are
  scheduled concurrently. `index_prepare` and `index_commit` run while other
  embedding futures may still be active. `TimingCollector::record` adds
  durations by name at `pipeline.rs:3017–3035`; it does not compute disjoint
  wall intervals. Optimize substage timings are nested in `index_optimize`
  (`pipeline.rs:202–215`). Adding these numbers is invalid.
- V6 identifies one important exception: finalization is a separate serial
  interval after all indexing passes complete. `pipeline.rs:189–217` starts
  `finalize_writes_detailed()` after the pass loop and builds the result after
  it returns. Arm A measured `index_optimize=17.519 s` out of 41.356 s engine
  time; arm B measured the fragment collection's native optimize call at
  18.952 s. The remaining prepare/embed/commit subcounters still cannot be
  divided into wall shares.

**Impact:** high risk of choosing the wrong optimization from accumulated
embedding/commit counters, but the serial finalize cost is now measurable.
**Direction / priority P1:** keep outer wall, engine duration, phase counters,
and native call intervals separate. Add boundaries for model preparation,
scan/diff, extraction, embedding queue wait vs compute, and commit projection;
retain the existing native upsert/optimize intervals. Keep overlapping sums
explicitly labeled.

### F2 — Per-file replacement materializes all projections before batched writes

**Type:** engine implementation lifetime / memory-amplification mechanism;
the pre-delete encoding order is also a correctness invariant. **Confidence:**
direct for source, unmeasured for whole-run contribution.

- `prepare_candidate` reads and decodes the complete file, extracts entities,
  then `prepare_fragments` creates both FTS text and embedding content for all
  fragments (`pipeline.rs:1285–1373`, `1545–1587`). A ranged fragment can own a
  sliced copy. Fingerprint and embedding inputs add further representations.
- The scheduler groups by fragment count (`max_batch_size=256`) and permits two
  in-flight tasks (`pipeline.rs:812–950`, `2312–2314`); there is no aggregate
  byte budget for a batch. The 2 MiB per-file cap and task-count cap bound the
  queue, but payload size still varies by file and fragment shape.
- `commit_file` builds the complete `IndexedFragment` vector for the file
  (`pipeline.rs:1133–1174`). `store::replace_file` then constructs all entity
  and fragment native Docs before deleting the old rows
  (`storage/store/mod.rs:876–915`). This ordering prevents an encode failure
  from deleting prior file data.
- `Fragments::prepare` builds one `Doc` per entry with searchable text and
  embedding fields (`storage/fragments/mod.rs:162–211`). `write_docs` chunks
  calls into batches of 1,024 only after those `Vec<Doc>` values already exist
  (`storage/zvec.rs:308–334`). Therefore the write batch bounds call size, not
  per-file Rust projection memory. The store serializes replacement under its
  writer lock.
- In the pinned `zvec-rust 0.8.0` wrapper, `Doc` stores a native handle and its
  `Drop` calls `zvec_doc_destroy` (`src/doc.rs:11–14, 571–575`); string setters
  pass bytes to the C API (`src/doc.rs:135–152`). `Collection::upsert` builds a
  temporary pointer vector and calls the native upsert API while borrowing the
  docs (`src/collection.rs:265–280`). This establishes the Rust wrapper/native
  handle lifetime boundary, but the wrapper source does not reveal the native
  index's internal allocation, copy, or retention behavior.
- V6's native probe measured at most 780 Docs in one upsert batch and a peak
  1,561 live wrapper Docs / 4.20 MB estimated payload; all 85,636 observed
  handles were destroyed with no untracked events. This rules out an
  unbalanced wrapper-Doc lifetime in this run, but not large Rust projections,
  Proxima/RocksDB workspaces, or allocator retention.

**Impact:** transient peak can grow with fragments/entities in the active file;
copying/projection costs can add commit latency. The scan queue is not shown to
retain every file's source bytes: preparation is per candidate and scheduled
embedding task count is bounded, though grouping is by fragment count rather
than total bytes (`pipeline.rs:812–950`). **Direction / priority P1:** if a
complete profile confirms commit/native memory is dominant, investigate
bounded projection staging or a shadow-write design that preserves
validate-before-delete and publication semantics. Merely lowering
`WRITE_BATCH=1024` will not release the already-materialized Docs.

### F3 — Potion CPU work is serial within each embed call

**Type:** algorithmic throughput limit, not an implementation correctness bug.
**Confidence:** direct for algorithm; timing counter measured, CPU hot-stack
attribution unavailable.

- Potion defaults to concurrency 2 (`models/catalog/entries.rs:422–450`). The
  scheduler limits in-flight model operations accordingly
  (`pipeline.rs:2312–2314`). `ModelComputeRuntime` uses a process-shared Rayon
  pool, defaulting to `min(available_parallelism, 8)` when no override is set
  (`models/runtime/compute.rs:23–29`, `79–95`), but the model closure itself
  loops through texts sequentially. Each text is tokenized and each token's
  256-dimension row is accumulated in f64 (`model.rs:415–480`). Parallelism is
  across concurrent batches, not across inputs within a batch.
- The model file is 32,490,072 bytes, F16 tensor shape 63,457×256. The loader
  reads tensor bytes, then converts to an f32 table
  (`models/backends/model2vec/safetensors.rs:91–114`): the retained table is
  64,979,968 bytes and the conversion peak floor is about 97,469,952 bytes,
  plus a 1,024,340-byte tokenizer. This model alone cannot account for a
  multi-gigabyte process footprint.
- V6 arm A recorded `index_embedding=19.390 s` for 1,495 files, but this is the
  sum of asynchronous task durations and overlaps commit/preparation. No
  tokenizer/table CPU stack profile or queue-wait interval was captured.

**Impact:** Potion is a material accumulated work counter but not the largest
confirmed serial wall phase. **Direction / priority P2:** attribute tokenizer,
table accumulation and queue wait before considering SIMD/intra-batch parallel
work. Preserve exact output parity and current concurrency/chunking; none changed
in this investigation.

### F4 — `initialize(None)` derives an oversized soft budget on this nested-cgroup host

**Type:** native resource-detection defect / resource-boundary mismatch.
**Confidence:** direct for the exact-tag upstream source and host cgroup layout;
the prebuilt library's source-to-binary identity is not independently proven.

- Engine `storage/zvec.rs:18–25` calls `zvec_rust::initialize(None)`. The Rust
  wrapper passes a null config to `zvec_initialize`; native zvec 0.8.0 then
  constructs `memory_limit_bytes = CgroupUtil::get_memory_limit() * 0.8`, with
  both query and optimize thread counts set from `CgroupUtil::get_cpu_limit()`.
  The 0.8 ratio is a **process-wide soft cache/accounting budget**, not a total
  RSS or hard allocation cap.
- `Cargo.lock` pins `zvec-rust` 0.8.0; its cached wrapper source
  (`zvec-rust-0.8.0/src/config.rs:172–198`) exposes
  `ConfigBuilder::memory_limit`
  and `ConfigBuilder::num_threads`; passing it would let the engine avoid the
  bad default, but `num_threads` sets query and optimize pools to the same
  count. The engine currently passes no builder. The wrapper documents
  `shutdown()` as releasing all resources, while the native v0.8.0 C API's
  `zvec_shutdown` is a no-op for process-global resources. This is a
  native lifecycle-contract mismatch; the engine not calling shutdown is not
  the cause of the retained global pool.
- The tagged `CgroupUtil` probes fixed `/sys/fs/cgroup/{memory.max,cpu.max}`
  and fixed v1 paths; it does not resolve the current process's path from
  `/proc/self/cgroup`. If those fixed paths are absent/unusable on Linux, it
  falls back to physical RAM and online CPUs. At benchmark admission the
  process cgroup was nested under `.../user@1000.service/session.slice/...`,
  the fixed-root `memory.max` and `cpu.max` were absent, physical RAM was
  16,435,683,328 bytes, and 20 CPUs were online. Therefore source-derived
  defaults are about 13,148,546,662 bytes (12.25 GiB) and 20 query plus 20
  optimize workers, while the scratch scope was hard-capped at 3.5 GiB and 2
  CPU cores. The kernel scope cap remained effective independently.
- Runtime process thread counts were 75 (v5), 73 during v6 A indexing / 71 at
  idle, and 70 in v6 B. The native source-derived pools request 20 query plus
  20 optimize workers; the probe cannot map each observed thread to a pool.
  V6 cgroup CPU stats recorded 143/424 throttled periods in A and 175/433 in
  B, with 185.7/232.2 aggregate thread-seconds throttled. This supports a
  host-sized-worker versus 2-core-quota mismatch; it does not quantify the
  speedup from correcting pool size.
- `MemoryLimitPool` covers BufferPool pages and allocations explicitly charged
  as external/metadata buffers. It does not intercept every native/Rust
  allocation, thread stack, arbitrary Proxima workspace, RocksDB allocation,
  mmap residency, or file cache. New collections default to `enable_mmap=true`
  and vector storage maps to `kMMAP`; the engine only changes read-only mode,
  so the shared BufferPool is not the default vector-storage path. Setting
  `enable_mmap=false` selects the process-shared BufferPool page path, including
  vector storage used by HNSW; this is opt-in and persisted per collection.
  It is not a separate HNSW pool and does not account for all Proxima build
  workspace. The v0.8.0 release notes describe shared page-cache integration
  for HNSW/IVF/DiskANN, not a total-build-memory bound.
- FTS opens a RocksDB context with its own options; the zvec integration does
  not attach a `WriteBufferManager` to `MemoryLimitPool` (the option is null).
  The source therefore does not establish a unified FTS/RocksDB budget.
  RocksDB may still use its internal caches/buffers; they are not shown sharing
  zvec's budget here. Likewise, zvec selects Proxima storage mode but exposes
  no general Proxima workspace allocator cap through this path. This does not
  claim to describe RocksDB or Proxima internals beyond the integration.
- Collection close releases collection/segment/indexer handles. In BufferPool
  mode, local pages can return to the process-wide pool's free list and remain
  reusable; mmap close does not force kernel page-cache reclaim. `zvec_shutdown`
  is a no-op for global resources in v0.8.0; static/call-once resources and the
  heap singleton are process-lived, with no global runtime teardown/eviction
  path found (page-cache eviction within the pool still exists). Thus close is
  not equivalent to returning all native RSS to the OS, but this is native
  lifetime policy rather than proof of an engine leak.
- No write-index lifecycle mismatch was found in main: `IndexStore::close`
  closes native collection handles, and indexing calls it after retiring the
  writer but before publishing the active manifest
  (`storage/store/mod.rs:729–769`, `pipelines/indexing/service.rs:409–421`). The engine
  initializes zvec once per process and does not call `zvec_shutdown`; given
  the native API's process-global singleton/no-op shutdown, that omission is
  not evidence of a collection leak. Read-only sessions and the embedding
  model cache have separate service-owned lifetimes.
- Optimize retains input segment references while building/opening output
  segments, so input/output resources can overlap. Source does **not** show
  whole-collection heap materialization. Peak depends on merge group,
  index-family workspace, and concurrency; the v6 measurements below do not
  attribute its memory contribution.
- A secondary untested source concern exists when v2 `memory.max` contains the
  literal `max`: failed integer extraction appears to leave a local limit
  value uninitialized before it is inspected. The benchmark host has no
  fixed-root `memory.max`, so this path was not exercised; treat it as a
  native source bug candidate, not a reproduced runtime failure.

Native review references are pinned to upstream tag v0.8.0: [default config and
ratio](https://github.com/alibaba/zvec/blob/v0.8.0/src/db/common/config.cc#L525),
[cgroup detection](https://github.com/alibaba/zvec/blob/v0.8.0/src/db/common/cgroup_util.cc#L91),
[global pools](https://github.com/alibaba/zvec/blob/v0.8.0/src/db/common/global_resource.cc#L21),
[thread creation](https://github.com/alibaba/zvec/blob/v0.8.0/src/db/common/thread_pool.cc#L85),
[MemoryLimitPool scope](https://github.com/alibaba/zvec/blob/v0.8.0/src/include/zvec/ailego/buffer/block_eviction_queue.h#L176),
[mmap default](https://github.com/alibaba/zvec/blob/v0.8.0/src/include/zvec/db/options.h#L23),
[vector storage selection](https://github.com/alibaba/zvec/blob/v0.8.0/src/db/index/column/vector_column/vector_column_indexer.cc#L32),
[FTS and RocksDB setup](https://github.com/alibaba/zvec/blob/v0.8.0/src/db/common/rocksdb_context.cc#L241),
[collection close](https://github.com/alibaba/zvec/blob/v0.8.0/src/db/collection.cc#L485),
[shutdown](https://github.com/alibaba/zvec/blob/v0.8.0/src/binding/c/c_api.cc#L714),
and [optimize](https://github.com/alibaba/zvec/blob/v0.8.0/src/db/collection.cc#L952).
The open [issue #704](https://github.com/alibaba/zvec/issues/704) is treated as
design context only: it explicitly says the pool size is not an RSS/build-peak
bound. HNSW/IVF/DiskANN integration is taken from the
[v0.8.0 release notes](https://github.com/alibaba/zvec/releases/tag/v0.8.0)
and the tagged storage-selection code, not from the issue's proposal text.
The cached Rust SDK wrapper is v0.8.0 and the loaded library hash is recorded
in provenance, but no native commit/build ID ties those exact bytes to the tag;
the source conclusions are version-matched, not claimed bit-identical.

**Impact:** the configured accounting budget can exceed the actual container
limit by several times and the native pool count can reflect host CPUs rather
than the two-core scope. In v6 the hard cgroup peak stayed at 1.35 GB, with no
swap/OOM even when host `MemAvailable` fell to 2.04 GB; this mismatch did not
cause OOM for this corpus. The throttling counters make the worker mismatch a
plausible speed optimization, but no corrected-thread run quantified its effect.
**Direction / priority P1:** fix cgroup discovery or pass an explicit
container-derived native config before relying on the budget for admission.
Size worker pools from the effective quota. Separately decide whether opt-in
BufferPool storage is appropriate only after a bounded mode comparison; do not
describe `memory_limit_bytes` as a total-process cap.

### F5 — Server model retention and allocator retention are distinct

**Type:** lifecycle behavior. **Confidence:** direct source plus exact-main
post-close samples through 16m and direct-arm glibc allocator counters; allocation
stacks remain unavailable.

- The model cache defaults to one runtime retained for 900 seconds after the
  final lease; maintenance retires it at the deadline
  (`models/runtime/manager.rs:62–86`, `356–412`, `538–561`). In a resident
  server, storage close does not close the process-wide model manager. The
  process-shared compute pool is a separate `OnceLock` and survives model
  eviction until process exit (`models/runtime/compute.rs:23–29`).
- In v6 arm A, `IndexStore::close` completed before publication. At 5m after
  the index response, process PSS/anonymous PSS were 1,039,226/988,260 KiB.
  At 15m/16m they were 943,521/924,744 KiB; cgroup current fell from
  1,080,823,808 B to 989,577,216 B. The ~63.5 MiB anonymous-PSS decrease
  around the 900 s model TTL is consistent with model-runtime eviction; there
  is no direct cache-state counter.
- V6 arm B's direct probe saw all native Docs destroyed, only 3,171,248 B
  allocated glibc arena in-use, and 893,897,808 B free in glibc arenas at its
  final event. This directly proves large allocator-retained free arena in the
  instrumented direct process, but does not attribute its allocation stacks or
  prove the exact same arena composition in arm A. It makes allocator retention
  a strong explanation for part of the remaining ~0.9 GiB server PSS.
- The owner daemon PID 3159531 is a different binary commit
  `2c93560ffdcdaa2f41dd1d399a42f2073cbdc9fd`; its CLI/index/storage/model
  source paths compared byte-identical to the canonical main paths listed in
  the check. It is contextual evidence only, not the exact-main benchmark.
  Across two read-only `/proc` snapshots its HWM stayed 3,349,952 KiB while
  RSS fell from 1,875,208 KiB to 289,816 KiB and `VmSwap` rose from
  2,215,944 KiB to 3,687,564 KiB. The later sample at 2026-11-27 14:09:28
  showed PSS 285,265 KiB, PSS anonymous 265,608 KiB, 99 threads, and
  3,687,564 KiB swapped. This is page-out, not proof that memory was freed.
- A separate read-only maps/open-path check showed no mapped Potion/model
  files or `.zvec-grep` collection files; the daemon's FDs were logs and a
  `memfd`. That does not rule out live heap objects or allocator-retained
  pages. The RAG daemon being paged under host pressure makes this a
  host-lifecycle observation, not a current-main idle result.

**Impact:** collection handles close correctly, but native process-global
resources and allocator arenas survive within the resident process; RSS is not
equivalent to live payload. **Direction / priority P1:** use allocation-stack
attribution before considering allocator tuning or `malloc_trim`; the current
probe identifies free arena size, not owners. No model-cache change, cleanup,
or allocator tuning was performed.

### F6 — Work-bearing incremental passes can scan and diff twice

**Type:** conditional engine latency inefficiency. **Confidence:** direct
control-flow evidence; elapsed cost is unmeasured.

- `WorkspaceIndexService::index` enters the read-only no-op preflight only
  when `!rebuilding && !clean_scan_eligible && !options.rebuild`
  (`service.rs:153–177`). The preflight calls `plan_pass`
  (`service.rs:217–255`).
- `plan_pass` lists stored files, calls `scanner.discover`, classifies and
  filters scan results, then computes the diff (`pipeline.rs:446–509`).
- If that preflight finds work, or the published state is stale, it returns
  `None` (`service.rs:256–259`). The service then falls through to
  `run_index` (`service.rs:186–194`), whose `run_index_pass` invokes
  `plan_pass` again (`pipeline.rs:537–549`). The second pass performs another
  discover/classify/diff for the work-bearing scope. A no-op preflight returns
  early, so it does not incur the duplicate. Fresh rebuild arm B also bypasses
  this branch.

**Reproduction condition:** index an existing workspace whose manifest/config
matches, with no pending optimize debt or recovery, `clean_scan_eligible=false`,
`options.rebuild=false`, and at least one new/changed/deleted/unfinished item
or stale published state. The preflight cannot prove no-op and the real pass
plans again. This is a control-flow reproduction, not a timed one; scanner
scope may be narrowed by `options.changes`.

**Impact:** for qualifying refreshes, scanning/classification and diff work is
duplicated and can add latency roughly proportional to the scanned scope. The
impact on full rebuild indexing and the attempted fresh scratch run is zero;
no measured indexing speed claim follows from the source alone. **Direction /
priority P1:** quantify the preflight and real-plan intervals on an existing
incremental workspace. If material, consider carrying a validated plan into
the write path while preserving the read-only no-op guarantee and handling
workspace changes between preflight and commit.

### F7 — Resource contention invalidated the attempt, not engine correctness

**Type:** environment/measurement qualification. **Confidence:** direct.

- Arm A's pre-run sample had MemAvailable 4,702,478,336 bytes, below the
  frozen 4.5 GiB floor of 4,831,838,208; disk space passed. It rejected before
  starting a server or creating an index.
- Arm B detected external PID 923112, a RAG-worktree Rust test binary using
  roughly one CPU core and 3.7 GiB RSS. It was outside our cgroup. Arm B
  stopped its own CLI at 2.075 seconds and preserved the partial store and
  receipt. Cgroup OOM remained zero. The owner process was not signalled.
- At a later read-only status check (2026-11-27 07:28:41 UTC), PID 923112 was
  no longer present. Host `MemAvailable` was 7,646,502,912 bytes and cache
  filesystem free space was 17,175,187,456 bytes, above the frozen memory and
  disk floors; system swap was still 17,058,754,560 bytes in use. This single
  snapshot is not a full runner admission check and is not authorization to
  repeat either arm.
- In the separately authorized v4 operation, the host gates passed at
  startup, but a new external PID 3690195 (`comm=zg`) reached 1.02–1.19 cores
  and triggered the guard after two samples. It was outside the cgroup and was
  not signalled. The scratch server was stopped before the index command;
  cgroup OOM remained zero.
- In v5, the host/scope gates and corrected readiness command passed, and the
  scratch index completed. During idle, external PID 3159531 reached 1.68 cores
  for two samples; the guard stopped only the scratch server at 6m16s. Host
  MemAvailable had fallen to 1,781,383,168 B, but stayed above the 1.5 GiB
  runtime abort floor. The scratch cgroup had no OOM or swap event. The external
  workload was not signalled, and the v5 no-retry rule prevented arm B.
- In v6, per explicit owner request, the host RAM and external CPU stop gates
  were removed while the hard cgroup and disk/time limits remained. The full
  lifecycle and direct arm completed. Host MemAvailable reached 2,036,039,680 B;
  short-lived external `zg` processes reached about 1.03 core. The scratch
  cgroup peaked at 1.35 GB with no OOM/swap, disk stayed above 14.51 GB, and no
  external process was signalled. This confirms the requested run could finish
  under the retained hard scope; its wall time is still not a clean-host speed
  comparison.

**Impact:** earlier v1–v5 measurements are censored as documented; v6 supplies
complete throughput, source/storage bytes, peak/cgroup memory, 16m idle, and
native-boundary evidence. The v6 CPU-derived latency is workload-contaminated.
**Direction / priority:** preserve all runs; no retry or implementation change
is needed to complete this audit.

### F8 — V4 server readiness command contradicts the current CLI contract

**Type:** benchmark harness implementation defect, not engine defect.
**Confidence:** direct source and runtime error evidence.

- `run_index_arm_v4.py:471–472` invokes `zg --server status --check-ready
  --color never`. Its own receipt `server-status-before.log` reports
  `unexpected argument '--color'` and prints the valid usage.
- The canonical parser's `ServerStatusArgs` defines only `home` and
  `check_ready` (`rust/crates/zg-cli/src/lib.rs:686–692`); the valid command
  shape is also confirmed by the exact-main binary's `zg --server status
  --help`. `--color` belongs to workspace `--status` options, not the server
  status subcommand.
- The v4 candidate's identity check expects `PID: <pid>`. `run_logged` redirects
  stdout to a file, so the CLI takes the non-terminal output path
  (`rust/crates/zg-cli/src/terminal.rs:19–24`); `write_server_status` emits
  exactly `PID: {pid}` there (`rust/crates/zg/src/main.rs:1733–1735`). This
  statically verifies the output matcher; v5 then passed the same identity
  check at runtime before indexing.
- **Reproduction:** every v4 arm A startup reaches this identity check before
  issuing `--index`; the invalid flag returns exit code 2. The external-workload
  guard also fired in the observed attempt, so the arm had two independent
  blockers. Even in an otherwise quiet host, this command would prevent arm A
  from reaching indexing.

**Impact:** the v4 harness defect is confirmed and fixed in the v5 runner; both
v5 and v6 server arms passed readiness. No engine behavior is implicated and
this mismatch no longer limits the benchmark.

### F9 — Fragment collection optimization is the largest measured serial latency phase

**Type:** engine/native finalization cost. **Confidence:** direct main control
flow plus exact-main stage and native-boundary measurements.

- The engine starts `finalize_writes_detailed()` after all indexing passes
  complete (`pipelines/indexing/pipeline.rs:189–217`). It calls
  `Fragments::optimize()` inside `IndexStore::finalize_writes_detailed()`
  (`storage/store/mod.rs:646–684`). This is a serial finalization interval,
  separate from the overlapping embedding and per-file commit task sums.
- V6 arm A measured total `index_optimize` at 17.519 s and
  `index_optimize_fragments` at 17.093 s (97.6% of finalization), within
  41.356 s engine elapsed. Arm B's interposed native C API probe measured the
  fragment `Collection::optimize` call at 18.952 s. The fragment schema uses
  both FTS text and HNSW vectors (`storage/fragments/mod.rs:474–505`), so this
  call cannot be split between RocksDB/FTS and HNSW/Proxima from current
  telemetry.
- The same probe measured 6,369 native upserts totaling 9.132 s: 8.440 s on
  the fragment collection, 0.490 s entities, 0.189 s files, 0.013 s
  directories. These calls sit inside `index_commit` and are not an end-to-end
  wall share. A single upsert reached 780 Docs / 2.21 MB of Doc estimate.
- Doc handles were balanced (85,636 created/destroyed, no untracked events) and
  the peak estimate was only 4.20 MB. `mallinfo2` simultaneously showed up to
  730,822,720 B `uordblks`; at the final probe event, `uordblks` fell to
  3,171,248 B while `fordblks` was 893,897,808 B and `hblkhd` 10,530,816 B.
  This proves substantial glibc free-arena retention in the direct process,
  not which allocations created it or how much belongs to Proxima/RocksDB.
- **FTS-vs-HNSW split remains unknown.** The JSON receipt has one before/after
  pair for `Collection::optimize` on `fragments_bf8b`, not per-column timers.
  The loaded `.so` exports no matching FTS/vector-indexer optimization symbols
  in its dynamic symbol table; `perf`, `heaptrack`, and `ltrace` are absent in
  this environment. `strace` is present but would only classify syscalls, not
  attribute CPU inside the native call. A useful split needs an instrumented
  native build or a profiler with symbols/call stacks, on a new frozen scratch
  run.

**Impact:** optimize is the clearest serial speed target; changing Potion
math or per-file `WRITE_BATCH` first would miss the largest confirmed serial
stage. The profile does not establish whether HNSW or FTS owns the native
optimize time or its full-collection scaling. **Direction / priority P1:**
first correct native worker sizing for the two-core cgroup, then add separate
native elapsed/CPU timers for RocksDB/FTS compaction, HNSW/Proxima build, and
shared segment compaction before benchmarking those subpaths with recall and
index-quality checks. Do not change HNSW parameters or allocator policy from
this one corpus.

## What can and cannot be concluded

**Supported:** v6 indexed 1,495 files and measured 19,367,901 B source bytes,
168,899,612 B storage, 1.348 GB cgroup peak, and 16m post-close memory. The
largest confirmed serial phase is `index_optimize` (17.519 s of 41.356 s); the
fragment collection's native optimize call took 18.952 s. Native upserts total
9.132 s of call time. The native source confirms the default host-RAM/CPU
misdetection on this nested cgroup; v6 also records host-sized thread activity
and cgroup throttling. At 15m, about 63.5 MiB anonymous PSS had fallen around
the model TTL, and the direct probe found about 894 MB of free glibc arena.
Engine write storage closes before publication; no collection-lifecycle leak
was found. Per-file materialization is present, but the Doc estimate is only
4.2 MB peak in this measured run.

**Not supported:** a measured speedup from cgroup-aware thread sizing; the
split of fragment optimize time between FTS/RocksDB and HNSW/Proxima; exact
tokenizer/table/queue versus extraction intervals; allocation-stack owners of
the retained arena; memory scaling to larger corpora; a memory leak; or a
production latency estimate. V6 wall time is contaminated by external CPU
activity, while v5's lower-load server arm is a bounded reference, not a
controlled comparison. The older 2026-11-05/07 timing profiles were not used
as current-main evidence; only the ABI-qualified native probe was reused.

## Priority order

1. **P1 — make native resource sizing container-aware.** Resolve the effective
   nested cgroup or pass an explicit config before `initialize`. The source
   default here was about 12.25 GiB soft cache budget and two 20-worker pool
   requests against a 3.5 GiB / 2-core scope. Use the effective CPU quota for
   both query and optimize pools; the wrapper builder sets them to one shared
   count. Keep the hard cgroup as the total-process safety boundary.
2. **P1 — reduce the measured serial fragment finalization cost.** First
   correct native worker sizing, then benchmark HNSW/FTS build/optimize options
   on a frozen scratch corpus with recall/quality checks. V6 measured 17.52 s
   serial `index_optimize`, with 17.09 s in fragment collection optimization;
   the direct native call was 18.95 s. Do not change HNSW parameters or index
   family without quality evidence.
3. **P1 — attribute the retained arena before allocator policy changes.** The
   direct probe found 893.9 MB free glibc arena at its final event after all
   Docs were destroyed. Add allocation-stack profiling to locate owners, and
   compare cgroup/PID PSS anon/file through close and 15m idle. Do not apply
   `malloc_trim` or allocator tuning without measuring RSS returned, CPU cost,
   and subsequent indexing latency.
4. **P1 — add disjoint phase boundaries for unresolved engine work.** Separate
   model load, scan/diff, file read/decode/extraction, embedding queue wait,
   tokenizer/table compute, per-file projection, commit, close, and publication.
   Keep `IndexResult` accumulated task counters beside actual wall intervals;
   never add the overlapping counters into elapsed time.
5. **P2 — bound per-file projection only if allocation evidence points there.**
   Preserve validate-before-delete and publication semantics. Lowering the
   1,024-doc write batch alone cannot bound the `Vec<Doc>` prepared earlier.
6. **P2 — optimize Potion only if CPU attribution points there.** Compare
   tokenizer and f64 token×256-dimension accumulation before trying SIMD.
   Preserve exact vectors, current model, embedding concurrency 2, batch 256,
   and chunking during the first experiment.
7. **P2 — consider plan reuse only for work-bearing incremental refreshes.**
   The double scan/diff condition is source-confirmed but did not apply to this
   fresh full build; preserve no-op and concurrent-change behavior.

## Implementation options and validation

These are recommendations only. No engine, native library, allocator, model, or
production setting was changed in this investigation.

1. Fix `CgroupUtil` to resolve the current process's cgroup path, or pass a
   cgroup-derived `ConfigBuilder` before the first `zvec_rust::initialize`.
   Pick memory below the hard cgroup maximum because the native budget covers
   only selected cache allocations. Set native worker counts from effective
   quota; `ConfigBuilder::num_threads` changes query and optimize pools together.
2. Reprofile the fragment collection's optimize after that sizing fix. The
   current schema combines FTS text and HNSW vectors, so instrument those
   internals separately before changing `IndexParams::hnsw(metric, 50, 500)`.
   Require recall/index-quality parity and compare outer wall, finalization
   interval, cgroup CPU throttling, peak RSS/PSS, and index bytes.
3. Run a bounded allocation-stack profile on scratch to explain the free
   glibc arena and the ~0.9 GiB 16m server residual. The current probe reports
   `uordblks`, `fordblks`, and `hblkhd`, but no allocation stacks. Test any
   `malloc_trim`/allocator change only after locating the allocations and
   measuring re-index cost.
4. Add instrumentation for model preparation and separate extraction,
   scheduler wait, inference, projection, and publication intervals. Keep the
   current overlapped `index_embedding` and `index_commit` totals as supporting
   counters rather than wall-time components.
5. Investigate bounded projection staging only if a representative allocation
   profile shows it matters. The observed native Doc estimate was 4.2 MB peak;
   the much larger allocator arena is not attributed to those Docs.
6. Defer Potion SIMD or intra-batch parallelism until tokenizer/table profiles
   identify it as a critical path and exact output parity can be checked.

## Post-audit implementation follow-up — 2026-11-27

The first implementation item is now applied in the workspace: on Linux,
`storage/zvec_resources.rs` resolves this process's cgroup membership from
`/proc/self/cgroup` and `/proc/self/mountinfo`, walks the mounted hierarchy for
the tightest finite memory/CPU quota, and also respects cpuset and Rust's
available parallelism. If multiple cgroup mounts are listed, it tries mounts
until it finds one whose root maps the process membership. Before the one-time zvec initialization,
`storage/zvec.rs` passes a `ConfigBuilder` with the native 80% soft cache budget
and thread count when those limits are discoverable. The thread count configures
both native query and optimize pools; it is a per-pool worker count, not a total
process-thread ceiling. On non-Linux systems or when discovery returns no limits,
initialization retains the native defaults.

This is a cgroup sizing correction, not an RSS hard cap: the native memory
budget only accounts for the backend allocations described in F4. It does not
change the model, embedding concurrency, chunking, storage format, or native
library pin. The benchmark report's combined fragment optimize interval still
does not separate FTS/RocksDB from HNSW/Proxima; that phase decomposition is
deferred to the next measurement round after this implementation.

The current Rust seam cannot provide that split: `Fragments::optimize()` calls
`Collection::optimize()`, whose pinned 0.8.0 wrapper makes one opaque
`zvec_collection_optimize(collection)` call. No internal timing callback is
exposed. A hidden historical native source copy exists locally, but its commit
and modifications are not provenance-matched to the pinned SDK, so it was not
used as an implementation or measurement baseline. The next measurement must
use a provenance-verified diagnostic native build. Capture collection seal and
snapshot, task preparation/scheduling, compaction, FTS/RocksDB, HNSW/Proxima,
shared I/O, segment move/reopen, and exclusive commit/synchronization. Record
worker wall and CPU spans with segment/task identity; overlapping spans must be
reported separately rather than summed as elapsed time. Until then, the
evidence does not rank FTS against HNSW.

The v6 native library (`libzvec_c_api.so`, SHA-256
`5093c7d722304b0efaa7425f206456ca902dc377d5a0ae8056f1c5c010fe763e`) is a
stripped ELF and exports no `CollectionImpl::optimize`, `ExecuteCompactTask`,
or reducer symbols to `nm`. That rules out attaching ordinary symbol-based
uprobes to this binary for the needed internal split; it does not imply those
functions are absent from the library.

I also searched the preserved v6 arm logs/JSON receipts for the native
`Compacted vector index` and `Compacted fts index` markers. Neither appears;
the receipt retains only aggregate `index_optimize_fragments` timing, so v6
cannot be retrospectively split from log timestamps.

The upstream `v0.8.0` tag resolves to commit
`7b7532784a781e20541b4e315919e6abc6ff0ecb`, tree
`727dad7e2aaecc0678f164fe212421df9d286f64`. The local native checkout found
for this task is at `8f6d600db769dcabf92f7af11a8242453b7ae5bf` and has
uncommitted changes. Per-file HEAD blob checks show `collection.cc` and
`segment.cc` differ from v0.8.0, while `segment_helper.cc`,
`rocksdb_context.cc`, and `profiler.h` match; the worktree modifies the first
four files. This is enough to exclude the checkout as a provenance-matched
baseline; no whole-tree counts are claimed. Git transport cannot currently materialize the exact tree
(`github.com` DNS resolution failed). The connected GitHub reader verifies tag
metadata and selected source files, but does not provide a local build tree.

The pinned v0.8.0 source flow explicitly separates sealing/snapshot, compact
task execution, moving and opening output segments, and exclusive commit in
[`CollectionImpl::optimize`](https://github.com/alibaba/zvec/blob/v0.8.0/src/db/collection.cc#L952).
Within each compact task, [`ExecuteCompactTask`](https://github.com/alibaba/zvec/blob/v0.8.0/src/db/index/segment/segment_helper.cc#L98) calls `ReduceScalar`,
`ReduceVectorIndex`, then `ReduceFts`; each task must be traced separately
because tasks may overlap. FTS reduction's RocksDB calls should be timed as
their own nested storage work at [`RocksdbContext::compact`](https://github.com/alibaba/zvec/blob/v0.8.0/src/db/common/rocksdb_context.cc#L539). Seal/flush and segment dump also need spans at [`SegmentImpl::dump`](https://github.com/alibaba/zvec/blob/v0.8.0/src/db/index/segment/segment.cc#L2154) so
their WAL, scalar, FTS, vector, and forward-store writes are not folded into the
wrong phase. The source blob IDs read for this plan were `collection.cc`
`b0e49f84`, `segment_helper.cc` `c8fa1c39`, `rocksdb_context.cc` `24176e87`,
and `segment.cc` `ef6dfa65`, all fetched at ref `v0.8.0`.

Verification for this follow-up, including the mount-selection hardening:
`cargo fmt --all -- --check` and offline `cargo check -p zg-engine` passed. The check used the already-cached pinned
llama.cpp bundle in external mode and an external `/tmp` Cargo target; no tests,
indexing, benchmark, profile, or production runtime was run. The current shell's
cgroup is unlimited for memory/CPU quota, so this check verifies compilation,
not the capped-scope runtime behavior; validate that behavior in the planned
scratch measurement.

## Preserved artifacts and workspace state

- Operative plans v1–v6 are in `rust/docs/`; v6 is the latest authorization and
  resource policy. Frozen v1–v5 plans/manifests were not rewritten.
- External task root: `/home/masis/.cache/zvec-grep/index-engine-main-potion-20261127/`.
  Raw v6 preregistration SHA-256 is
  `ceae981131b8e6dbc42729e6ab65f673797f6b62275e2f237c6d826c98bcfe42`;
  frozen v6 manifest SHA-256 is
  `781d752fc713bb540c026d662dc08e7eb6f709b8af5a1e17bb24452bbf37f9ea`.
  Machine-readable completed summary `raw/v6-summary.json` SHA-256 is
  `f861f2fb44fb7a49f63eec8bec6cdea44c8718332a5dd18949454fa7120fb87e`.
- V6 arm A receipts: `run-e/arm-a/measure/{outcome.json,timeline.jsonl,
  samples.jsonl,index.log,status-after-idle.log,commands.json}`. V6 arm B
  receipts: `run-e/arm-b/measure/{outcome.json,timeline.jsonl,samples.jsonl,
  index.log,status-after-index.log,native-boundaries.jsonl,commands.json}`.
  SHA-256s are recorded under Attempt receipts above. Both completed indexes
  and both source extractions remain preserved under `run-e/`.
- V1–v5 manifests and receipts, the v5 partial-idle run, its scratch index,
  the incomplete v3 arm B index, frozen main archive, and staged runtime/model
  artifacts remain untouched. V6 used only new `run-e` paths. The external
  `zg`/`zg_engine` processes and production daemon were not signalled. The v6
  scratch server and direct CLI exited normally.
- At the benchmark freeze, no tracked code had changed. The post-audit source
  change is recorded above. The engine source, model, embedding concurrency,
  batch, chunking, and production runtime setting were otherwise untouched; no
  production index was written. Report/plan documents are untracked workspace
  artifacts. No tests were run.

## Native profile v2 addendum — 2026-11-28

The exact Zvec v0.8.0 diagnostic library is now built in `.tmp` after the v7
disk-guard stop and two compiler self-containment fixes (`<cstdint>` in the
RocksDB checkpoint and WAL headers). The v9 supervisor now verifies a separate
process group before starting, so the disk guard can stop only its build. The
library is 45,077,040 bytes, SHA-256
`8a23cd71c211a8d7f53abe0295e684a6ee933e18e62bd4ec3daebd33a90e4401`; `ldd -r`
passes and its 376 dynamic C API symbols exactly match the preserved main
library. The C++ build succeeded in 149.033 s, with the original cgroup and disk
limits unchanged. Build plans v7–v10 and receipts remain separate and frozen.

One instrumented direct-index run used the same frozen v6 source archive,
Potion CPU runtime, canonical-main `zg` binary, concurrency 2, batch 256,
1,024-token limit, 2 MiB file limit, and effective FTS write buffer 128 MiB.
It indexed 1,495 files / 23,587 entities / 19,367,901 source bytes; reported
storage was 168,899,639 bytes and allocated scratch index size was 170,405,888
bytes. The status was ready with no failed files. This is diagnostic evidence,
not a clean speed comparison.

The native phase trace resolves the main optimize question for this workload.
Fragment optimize took 18.605 s. Its serial `CreateVectorIndexTask` took
14.835 s (the Proxima/HNSW merge itself took 14.833 s). The fragment task was a
vector-index build; it did not run meaningful `ReduceFts`. FTS sealing and
postings conversion occur within the 3.755 s `seal_snapshot` parent interval,
which has no narrower timer, so the FTS seal portion remains unmeasured. This
workload’s finalization latency is therefore HNSW/Proxima dominated; do not
generalize that result to multi-segment compaction workloads.

The tracing also exposed a timing-contract detail: `optimize_dirty` runs
directories, entities, and files collections concurrently. Their measured
wall times were 0.467 s, 0.477 s, and 1.122 s; these overlap, so the critical
path is approximately the maximum, not their sum. C++ phase CPU uses
process-wide `std::clock()` and must not be summed across those concurrent
collections. Parent and nested timings remain separate.

FTS memory is now directly attributed in part. Runtime options were
`write_buffer_size=134,217,728`, `max_write_buffer_number=6`,
`db_write_buffer_size=0`, and no RocksDB `WriteBufferManager`. At one sampled
FTS upsert point, the seven column families held **473,152,733 bytes** of
memtables concurrently: postings 83,836,464 B, positions 153,062,046 B, term
frequency 143,945,519 B, max-TF 64,763,160 B, doc-length 11,541,432 B, plus
8,002,056 B each in stats and default CFs. Process-wide `mallinfo2` reached
692,384,016 B `uordblks`; after FTS close/flush it showed 68,216,848 B live and
789,596,144 B free arena retained (`arena=857,812,992 B`). This supports
RocksDB memtables plus allocator retention as major contributors to the prior
~0.83 GB FTS peak, but does not explain every byte or separate tokenizer and
WriteBatch churn. The profile’s cgroup peak was 1,274,011,648 B, with no swap
or OOM; sampled process PSS peaked at 1,071,791 KiB (PSS anonymous 969,876 KiB).

Still pending: repeated 8 MiB versus 128 MiB FTS-buffer measurements and
lexical parity; FTS seal subphase timing; runtime A/B for cgroup sizing;
end-to-end candidate measurement for owned projections; and a post-close
allocator-reclaim/query-latency experiment. No production defaults or native
library were changed.

## Continuation update — 2026-11-28

The balanced FTS buffer v1 and v2 experiments and lexical parity checks are now
complete; detailed receipts, hashes, and memory attribution are in
`rust/docs/index-engine-native-resource-followup-20261127.md` and
`.tmp/indexing-perf-20261127/fts-buffer-ab-v{1,2}/`. The 32 MiB diagnostic arm
reduced peak cgroup memory and anonymous PSS substantially versus 128 MiB, but
its paired timing is inconclusive. The 8 MiB arm is materially slower and uses
more CPU. No production native setting changed.

The cgroup host init probe confirms fallback/resource configuration only; it
does not qualify indexing impact. The owned-projection candidate still lacks an
end-to-end run. The candidate release build has not started because current disk
free space is below the hard floor. See
`rust/docs/index-engine-resource-efficiency-handoff-20261128.md` for the exact
resume gate, source state, and next authorized steps.
