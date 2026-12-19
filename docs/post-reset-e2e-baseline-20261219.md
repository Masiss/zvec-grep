> Superseded measurement: the clean baseline after the JS/TS duplicate-entity fix is recorded in [`code-outline-fix-e2e-baseline-20261220.md`](code-outline-fix-e2e-baseline-20261220.md). This earlier report is retained as historical evidence.

# Post-merge E2E baseline — HIS_EMR (2026-12-19/20)

Status: **baseline measured with a documented correctness limitation**, not a clean all-files-success baseline. This is a measurement/profiling record, not optimization work and not an Architecture Reset speedup claim.

Authority: [`PRODUCT.md`](../PRODUCT.md), [`ARCHITECTURE.md`](../ARCHITECTURE.md), [`ENGINEERING.md`](../ENGINEERING.md), [`docs/specifications/verification.md`](specifications/verification.md). Project knowledge is preserved here and in the raw task receipts; upstream docs do not define this run.

## 1. Source, build, SDK and workload identity

- Merge: `architecture-reset-20261219` fast-forwarded `main` from `05ca52797a905092e8f186b86e5477a66624ba94` to checkpoint `3e2fb92f9a287392cb84dda1b021c73bb315f05a`; all commit history was preserved. Working tree was clean when the release binaries were built.
- Build: `cargo build --release --locked --offline -p zg --bin zg` and `cargo test --release --locked --offline -p zg-engine --test runtime_starvation --no-run`; rustc/cargo 1.98.0. No native rebuild was performed in this task.
  - CLI `zg` sha256 `8df22f28bd1840c49db868dabcfbc94a936023aef61b3ac463fcb7a3ed001ca5`.
  - E2E harness `runtime_starvation` sha256 `964846114fc0f9d80bdd69840fc6ccc623352ea243c53185ff41d1209aeec666`.
- Qualified native SDK: copied from the reset qualification artifact; `libzvec_c_api.so` sha256 `1e80a44bff3476b4324de5c8f7dd68bf427c671236ef67d73d98fd6296aca6e3`; stamp `linux-x86_64-0b9f64227b70098fb83fb41cab119da190f772df0020ae786d1ed2fe7819cea5`; pin `8f6d600db769dcabf92f7af11a8242453b7ae5bf`; 86 patches `0001..0090`; ordered patch-content sha256 `c58ba95714ba1757ddc656c9ab73144f897692cd00e9241a9a6bda373b3fef90`.
- Dataset: fresh clone of `/home/masis/itc/HIS_EMR` at git HEAD `ceadcafdc4034d48d72087b52da3e979e4335afc`, git status clean; production `.zvec-grep` excluded and production left untouched. Clone inventory (45,858 entries, 13,955,770,363 regular-file bytes) sha256 `4a83513d3359fdf96738d2b2976e2802d9ed836951e6df0d70837ebe7f649fb2`.
  - Source contains one root-owned `0600` key file under `NhiDong/Source/NET8/deploy/data/split-local/keys/`; it could not be read/cloned and was the harness ignored path (same ignore rule as prior E2E). No production or runtime index was modified.
- Workload/configuration: `crates/zg-engine/tests/runtime_starvation.rs::real_workspaces_co_resident`; fresh `rebuild=true` index with `ZG_MEASURE_SKIP_QUERY=1`, `ZVEC_HNSW_BULK_BUILD=1`, production HNSW defaults (no Flat), `M4_NATIVE_WRITE_PROFILE=1`, `ZG_INDEX_RESOURCE_PROFILE`, `ZG_MEASURE_PROFILE_OUT`; model `local/potion-code-16m-v2` (256-d, cosine) with cache `/home/masis/casehome/models/model2vec`; Jieba dict from repository `native/prebuilt/jieba-dict` (the old external worktree path no longer exists; files are recorded in the manifest); 20 logical CPUs, no CPU affinity pinning; inherited `ZVEC_GREP_OBSERVABILITY*`/`ZVEC_PI_OBSERVABILITY` cleared for both Python monitor and child.
- Run manifest: `/home/masis/.cache/zvec-grep/architecture-reset-baseline-20261219/receipts/run-manifest.json`.

## 2. Measurement method and limits

- One full fresh index run only; no automatic rerun. Process sampling was a task-local Python launcher reading `/proc/<pid>` once per second (status, smaps_rollup, io, stat), reading `/proc/<pid>/io` at the zombie point before `wait4`, and collecting `wait4` rusage; raw samples are `run/index/samples.jsonl`. This is a new lightweight task tool, not product instrumentation; its observer overhead was not separately measured.
- Existing opt-in instrumentation supplied engine timings, resource-profile JSONL (`zg-index-resource-v1`), native write-profile stages/counters, and harness query/wake latencies. No deep instrumentation was enabled.
- Hardware counters are **unavailable**: `perf` is not installed and `/proc/sys/kernel/perf_event_paranoid=2`. CPU hot paths are therefore attributed by application/native stages and thread CPU, not hardware sampling. `iostat -dx 5` and host pressure/memory/load/disk samples were also recorded; the host is shared, so device metrics are not process-exclusive.
- A standalone runnable profiling-skill repository is not present on this machine (only a design specification at `/home/masis/src/profiling-skill.md`); no unverified skill capability was used and no skill lessons were written into a nonexistent repository. Transferable lessons are recorded in section 8 pending restoration/verification of that repository.

## 3. Index result (fresh rebuild)

Command outcome: harness exit 0, wall **62.3125 s**, engine `duration_micros` 61,677,908 us. This is a valid measurement of what the implementation did, but the index is **not complete/clean**:

| Field | New run | Pre-reset reference `final6` |
|---|---:|---:|
| files_scanned / added | 13,911 / 13,911 | 13,911 / 13,911 |
| files_modified / deleted | 0 / 0 | 0 / 0 |
| files_failed / files_pending | **10 / 10** | 0 / 0 (but different parser/SDK) |
| entities_created | **287,717** | 398,412 |
| process wall (s) | 62.3125 | 105.74 |
| user + system CPU (s) | 639.031 + 10.288 = 649.319 | 1149.16 + 10.49 = 1159.65 |
| average CPU vs wall | ~1042% (20 logical CPUs) | ~1097% |
| max RSS (kB, rusage) | 1,860,804 | 2,045,600 |

All 10 failures are JavaScript-family files and the reason is `validate: duplicate entity id` (the same 10 are retried once in the engine's two-pass behavior: `index_prepare` count 13,921 vs 13,911 files, `index_streaming` count 2; they fail again and remain pending):

- `NhiDong/Source/FlutterStaff/tools/dump_tab_text.mjs`
- `NhiDong/Source/FlutterStaff/tools/export_prototype_data.mjs`
- `NhiDong/Source/FlutterStaff/tools/export_tabs_a.mjs`
- `NhiDong/Source/FlutterStaff/tools/export_tabs_b.mjs`
- `NhiDong/Source/FlutterStaff/tools/export_tabs_c.mjs`
- `NhiDong/Source/FlutterStaff/tools/fidelity/compare.mjs`
- `NhiDong/Source/FlutterStaff/tools/fidelity/measure.mjs`
- `NhiDong/Source/NET8/Tests/PacsViewerPixelPaddingTests.js`
- `NhiDong/Source/NET8/Tests/PacsViewerWindowLevelTests.js`
- `NhiDong/UIUX/prototype/web/tests/viec-dd/run.js`

After the run, status reported **13,901 / 13,911 files (failed files)**; skipped counts were empty 15, unsupported 19, too_large 1, binary 0. Raw failed records are in `run/index/index-result.json`.

Root-cause boundary: this failure is **not introduced by the Architecture Reset alignment commits**. Between pre-reset `main` `05ca5279` and merged `HEAD`, extraction code/validation is a pure module relocation/import-path change, and the `code-outline` dependency revision is unchanged; the failure originates from the code-outline integration already on `05ca5279` (the replacement landed in `148305c2`, after the older `final6` baseline was built). Exact duplicate-source reasoning inside the external `code-outline` output was not modified or repaired here, and no pre-reset-baseline E2E with this same code-outline parser exists to quantify the regression. The 10 failures and the entity-count shift are therefore a **known correctness/qualification limitation** of the current baseline, not an optimization result.

## 4. Resource consumption, memory life cycle and I/O

- Sampled process memory peaks (1 s sampling; rusage is authoritative for peak RSS):
  - `ru_maxrss` **1,860,804 kB** at process end; sampled VmHWM same 1,860,804 kB at 48 s; sampled peak at 42 s: VmRSS 1,804,108 kB, PSS **1,800,651 kB**, RssAnon 1,418,656 kB, RssFile 385,452 kB, Anonymous 1,418,656 kB, Pss_File 381,995 kB, Private_Dirty 1,478,592 kB.
  - VmSwap and SwapPss were **0** throughout; max sampled threads 125. Process memory is gone on exit; host `MemAvailable` went 6,256,420 kB → minimum 4,986,952 kB at 53 s → 5,707,300 kB after exit. Host swap free 15,062,612 → 15,074,180 kB.
  - Allocator profile (`ZG_INDEX_RESOURCE_PROFILE`, 2,569 records): peak in-use **879,727,168 B** at `fragment_seal_start` (38.94 s, process PSS 1,557,299 kB); close-end in-use 23,687,184 B / keep-cost 3,342,064 B; after `heap_trim_end` (62.23 s) in-use 23,687,760 B / keep-cost 3,824 B, PSS 352,495 kB; publish-end PSS 352,887 kB. The process exits after publication, so no live retained RSS remains.
- Logical/physical I/O from `/proc/<pid>/io` at zombie before reap (rusage block counts agree exactly):
  - logical read `rchar` **668,186,857 B** (637.2 MiB), logical write `wchar` **1,827,224,775 B** (1,742.6 MiB); syscalls 54,505 read / 360,363 write.
  - physical read `read_bytes` **965,607,424 B** (0.899 GiB), physical write `write_bytes` **2,561,265,664 B** (2.385 GiB); cancelled writes 0. `ru_inblock`/`ru_oublock` matched these byte counts (×512).
- Index footprint: **1,861,448,786 B** apparent (`du -sb`), **1,846,509,568 B** on-disk blocks, 531 files; temporary directory was empty after completion. Physical write/index apparent ratio ≈ **1.376×** (write amplification includes staging/rollback/commit work; not normalized to retained pages).
- Harness pass wall 62.277 s; resource-profile span anchors: service start 0 s, storage opened 0.271 s, pipeline start 0.274 s, fragment seal 38.941–61.470 s, storage close end 62.191 s, heap trim 62.230 s, workspace publish end 62.267 s.
- Host condition: startup `load1=2.64` (sampled max 15.2), disk available 61.44 GB → 59.48 GB, memory PSI some avg10 max 0.0, CPU PSI some avg10 max 35.08 (worst after the parallel indexing burst), IO PSI some/full max 3.27/1.51. This is a shared-host single run; no paired candidate/baseline control.

## 5. Stage and native attribution

Engine timings (overlap between stages; do not sum as wall time; new vs older `final6` reference differs by parser/SDK and is not an isolated reset delta):

| Stage | New wall s (count) | `final6` reference s (count) |
|---|---:|---:|
| index_commit | 65.825 (840) | 92.941 (982) |
| index_streaming | 36.682 (2 passes) | 90.448 (1) |
| index_optimize | 23.171 (1) | 12.651 (1) |
| index_forced_seal_fragments | 22.477 (1) | 11.946 (1) |
| index_prepare | 13.678 (13,921) | 68.698 (13,911) |
| index_embedding | 12.041 (310,413) | 11.861 (407,436) |
| index_prepare_extract | 4.447 (13,921) | 58.289 (13,911) |
| index_prepare_read_source | 3.996 (13,921) | 4.308 (13,911) |
| index_prepare_chunking | 1.880 (114,731) | 1.495 (264,969) |
| index_plan | 1.553 (2) | (not present) |
| index_prepare_code_parse | 1.469 (7,863) | 36.006 (7,853) |
| index_scan | 1.186 (13,921) | (not present) |
| index_prepare_code_ast_walk | 0.523 (7,863) | 16.932 (7,827) |

The archive profile reports these as stage wall/thread-CPU values. Notable native stages (new vs `final6`; native SDK differs from 0069-era reference to 0001–0090 qualification stack, and fewer fragments/entities were indexed, so these are not controlled deltas):

| Native stage | New wall / thread CPU s (calls) | `final6` wall / CPU s (calls) |
|---|---:|---:|
| ffi_staging_upsert | 57.058 / 32.846 (5,086) | (not present in old profile) |
| staging_write_total | 56.759 / 32.647 (5,086) | 80.274 / 50.315 (5,608) |
| staging_prepare | 27.783 / 16.841 (5,086) | 43.623 / 30.301 (5,608) |
| collection_lock_held | 22.387 / 14.094 (5,086) | 26.164 / 17.776 (5,608) |
| staging_dispatch | 21.618 / 13.500 (5,086) | 24.997 / 16.971 (5,608) |
| fts_prepare | 17.454 / 13.689 (5,086) | 32.104 / 25.147 (5,608) |
| fts_finish | 18.516 / 10.918 (6) | 18.914 / 10.720 (8) |
| fts_finish_merge | 9.033 / 8.906 (6) | 10.037 / 9.996 (8) |
| fts_finish_batch_write | 5.241 / 5.156 (104) | 5.748 / 5.724 (128) |
| forward_batch | 6.556 / 4.239 (5,085) | 6.597 / 4.724 (5,621) |
| fts_tokenize | 7.342 / 5.884 (291,590) | 11.591 / 9.324 (468,569) |
| fts_group | 8.766 / 7.082 (291,590) | 10.685 / 8.699 (468,335) |
| segment_block_flush | 2.931 / 0.718 (9) | 1.546 / 0.563 (11) |
| vector_batch | 1.488 / 0.708 (5,085) | 2.167 / 0.827 (5,621) |

Observed hot-path attribution for this run is therefore native staging/FTS preparation and commit coordination (plus lock-held and dispatch time), not a hardware-sampled stack; full raw stage/counter names remain in `run/index/test.log` and native counters in `index-result.json`. `index_optimize` and `fragment_seal` are also significant engine-stage wall contributors.

## 6. Query, retrieval correctness and context assembly

- Query-only harness phase (`ZG_MEASURE_SKIP_INDEX=1`, 5 s sleep, same fresh workspace, model/SDK): exit 0, process wall **7.577 s**, user 6.105 s / sys 1.409 s, max RSS 1,057,260 kB, `read_bytes` 1.282 GB. The harness completed **one** sampled context query: `query_us=7,462,629`, **hits=10, empty=0**; reported first-query search timings were `load_results=259ms ranking=3ms recall=217ms search_total=480ms`.
- Reason the p50/p99 is not a valid distribution: the first query exceeded the 5 s query-phase window, so the harness stopped after one query (`queries=1`); it also triggered native segment-maintenance/GC output (`ZG-GC cand/drop...`) and modified workspace `manifest.json`/`health.json`/`gc.cursor` while the pre-existing 10 failed files remained pending. It is therefore not directly comparable to the older `final6` query reference (4 queries, p50 1.277 s, p99 1.678 s, empty 0, hit count 10 each; wall 5.67 s), which had a successful index and different parser/SDK. Do not interpret 7.46 s vs 1.28 s as a controlled query latency regression.
- Retrieval correctness / context assembly (direct CLI, `--refresh off`, cwd fresh workspace): exit 0, wall **1.928 s** including process/model startup, 10 ranked files, top result `Source/md/phan_tich_curing_interface.md` (markdown heading + source lines), code file detail/outline entries present; full output and process counters are preserved in `run/correctness_context/` (stdout sha256 `428e7e1277949be011a15c1a913d574d588981135549c27ec2823306f4104c55`).
- WAL/recovery check: targeted release tests `workspace::read_session::tests::wal_recovery::*` passed **3/3** (`first_search_recovers_interrupted_incremental_wal`, `first_status_recovers_interrupted_incremental_wal`, `wal_recovery_requires_exclusive_storage_access_and_restores_shared_readers`), 7.89 s; receipt `receipts/wal-recovery-tests.log`.

## 7. Incremental indexing check

A small Markdown probe (sha256 `341f5b6669a343506cab2a9a8dc26200c238480d09b33f77f72d573518de9767`) was added only to the clone and indexed with the built `zg --index` in direct mode without rebuild:

- Process wall 3.496 s, user 2.760 s, sys 0.568 s, max RSS 801,764 kB; manifest changed `865206ff...` → `980224b6...`.
- CLI reported 13,912 scanned, 1 added, 0 modified, **20 retried**, 13,901 unchanged, 10 failed, 1 entity created, 2,002 ms; **exit 1** because the workspace remained not ready due to the same 10 failed files. Raw output: `run/incremental_probe/test.log`.
- Query for the probe text with direct `--refresh off` returned exit 0 and ranked the new file **#1** (`run/incremental_probe/probe-query-correct.out`, sha256 `d37a57928c7036500f19cae6ca765ce97dee1108d20e4c300fd2b60f0794df2f`); status afterward 13,902/13,912 with failed files. Thus incremental mutation is visible/correct for the new file, but workspace readiness remains blocked by the pre-existing failures.

## 8. Comparison classification and transferable lessons

**Comparison against pre-reset evidence:**
1. `final6` (2026-12-17) is the closest preserved full E2E with query phases, but it predates the pre-reset `code-outline` replacement (`148305c2`, merged before `05ca5279`) and used SDK patch stack 0069-era (`bba79b3f…`) rather than the current 0001–0090 qualification SDK (`1e80a44b…`). Its lower prepare/parse time and 398,412 entities are therefore **not a clean pre-Architecture-Reset control**; the 105.7 s vs 62.3 s and RSS deltas combine parser/code-outline, native stack, entity-volume and host differences. No E2E baseline on exact `05ca5279` with the current SDK exists, so no controlled speedup/regression claim is made.
2. The 10 `duplicate entity id` failures are a pre-existing integration limitation at pre-reset `main` `05ca5279` (code-outline parser) by source/validator/dependency diff, not a reset-introduced refactor defect; they still make the new baseline **not clean**. They require a separate owner-approved correctness fix/retest before an all-files-success baseline can be declared.
3. Measurement variability: both runs are single-pass un-pinned shared-host runs; `final6` load moved 3.11→14.60 and this run 2.64→15.2 with CPU PSI peaks and no paired isolation. No hardware counters exist. These numbers are baseline evidence, not proof of a performance improvement.

**Transferable profiling lessons (to retain for a verified standalone profiling-skill repository when available):**
- Exit code alone is insufficient: the index test exited 0 with 10 `files_failed`/`files_pending`; always assert cardinality and failure counters before declaring a clean baseline.
- Capture `/proc/<pid>/io` while the child is a zombie before reaping; it matches rusage block counters and gives exact logical/physical I/O.
- Sample RSS/PSS/anon/file/swap and stage resource events together; one-second sampling can miss sub-second peaks, so use rusage max RSS plus stage peaks and record the sampling interval.
- Separate fresh-index maintenance/GC/auto-refresh from pure retrieval latency; a first query can be dominated by maintenance and leave too few samples for percentiles.
- Clear inherited `ZVEC_GREP_OBSERVABILITY*`/`ZVEC_PI_OBSERVABILITY` before harness/CLI runs; otherwise diagnostics fail closed on a shell-exported research environment.
- Freeze a clean corpus clone/manifest before measuring; verify git HEAD/status, ignored/unreadable paths, and index size rather than copying a live production index.

## 9. Raw evidence and reproduction locations

All task outputs are retained (no cleanup/delete of task evidence):

- Task root: `/home/masis/.cache/zvec-grep/architecture-reset-baseline-20261219/`
- Run manifest and artifacts: `receipts/run-manifest.json`, `receipts/evidence-sha256.txt`, `receipts/analysis.json`, `receipts/analysis-summary.txt`, `receipts/index-phase-driver.log`, `receipts/wal-recovery-tests.log`, `receipts/zg-*-help.txt`.
- Index evidence: `run/index/identity.txt`, `host-before.txt`, `host-after.txt`, `samples.jsonl`, `process-result.json`, `index-result.json`, `index-resource.jsonl`, `iostat.log`, `test.log`, `time.txt`, `out.jsonl`, `ignore.ignore`; baseline workspace index retained at `dataset-hisemr-clone-0059/.zvec-grep` (now contains the incremental probe; raw baseline results remain in `run/index`).
- Query/correctness/incremental evidence: `run/query_hisemr/`, `run/correctness_context/`, `run/incremental_probe/`.
- Source manifest/build binaries and SDK are recorded with hashes in `receipts/run-manifest.json`; qualification receipt `/home/masis/.cache/zvec-grep/architecture-reset-20261219/receipts/alignment-check-sh-clean.log` sha256 `49e8b1e69fd6e9b97b28d393182848cca96691757eb69483e4454cd1133c445d`.

Milestone closure: Architecture Reset merge and baseline recording are complete on `main`; the clean-baseline prerequisite remains owner decision due to the 10 code-outline duplicate-ID file failures and the older baseline's parser/SDK mismatch. No optimization, tuning, native rebuild, push, release, install or runtime change was performed.
