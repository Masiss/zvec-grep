# Native write-path campaign: FlatStreamer reservation reduction

Date: 2026-12-25. Worktree: `zvec-grep-perf-open-20261220`. Model/config stayed **Potion Code 16M v2 / Model2Vec / CPU**. No canonical/production index was copied or mutated; all indexing used `.tmp/native-write-campaign-0131-*` synthetic scratch workspaces. No read-side optimization, audit, or RAG work was reopened.

## Outcome

A measurable, narrow source of persisted-capacity waste was confirmed and patched: new FlatStreamer segments reserved 4 MiB even when a short-lived fragment needed much less. Changing the default to 256 KiB reduces `fragments_bf8b` logical file growth by exactly 3,932,160 bytes on six-file add and modify (4 MiB minus 256 KiB), without changing staged write counts, payload counters, result contents, or observed warm-query latency. The patch is `native/patches/0121-flatstreamer-segment-reservation-256k.patch`.

This is a **disk-capacity reduction, not a demonstrated latency optimization**. Matched latency is noisy and mixed; the full-index latency gates are not met. The native write campaign remains open and no cost floor has been proven.

## Mechanism and native call path

At the pinned source, `FlatStreamer::kDefaultSegmentSize` was 4 MiB (`native/patches/0121...` changes it to 256 KiB). `FlatStreamerEntity::adjust_segment_size` clamps the size to at least a linear block and page-aligns it (`src/core/algorithm/flat/flat_streamer_entity.h:355–363`); `alloc_segment` passes that capacity to `IndexStorage::append` (`flat_streamer_entity.cc:1283–1315`). `IndexMapping::append` page-aligns the capacity and extends the backing file with `file_.truncate(index_size_ + size)` (`src/core/framework/index_mapping.cc:378–410`). The capacity therefore persists in file length. It is distinct from the subsequent content writes; this explains why the `.proxima` file shrinks while `/proc/<pid>/io:write_bytes` does not reliably shrink.

The actual candidate kept 256 KiB in the persisted segment metadata. A 4 MiB-default SDK reopened the candidate indexes, so this change did not require changing the reader's default to read the stored indexes.

## Workload and method

- Two valid matched A/B lifecycles, counterbalanced order (4 MiB→256 KiB, then 256 KiB→4 MiB), fresh scratch each time.
- Each lifecycle: initial index, six-file add, six-file modify, six-file delete; small corpus 127 files/1,213 entities, large corpus 4,307 scanned files/43,013 entities.
- Same release `zg` binary, same Potion model, CPU, same MCP entry path and native profiling. Baseline SDK SHA `10a642d2…cb09`; actual 256 KiB SDK SHA `38f01349…f101737`.
- A third initial-only pass with the official patch-stack build is retained for build/correctness provenance but excluded from latency results: the host had load average 2.8–4.5, the installed `zg-2c93560` process at ~109% CPU, and other active processes. Its times were far outside the first two pairs.
- A prior directory named `candidate-256k` was reclassified as a 4 MiB control: its build wrapper reset the COW source to the pin/patch stack, restoring 4 MiB before compilation. It is not candidate evidence. The separate `baseline-4m` directory is an earlier diagnostic build with extra native events and is also excluded from A/B.

Raw configurations, host/process snapshots, results, native profiles, scripts and correction notes are in [receipt `flat-streamer-256k-pair/`](../receipts/0130-native-write-campaign-20261225/flat-streamer-256k-pair/README.md).

## Storage growth and process writes

Net index size delta, two valid runs (MB):

| Operation | Corpus | 4 MiB | 256 KiB | Delta |
|---|---|---:|---:|---:|
| Initial | 1,213 entities | 9.182 | 5.758 | −3.424 (−37%) |
| Initial | 43,013 entities | 133.875 | 131.614 | −2.261 (−1.7%) |
| Add 6 files | either corpus | 5.615 | 1.683 | −3.932 (−70%) |
| Modify 6 files | either corpus | 5.487 | 1.555 | −3.932 (−72%) |
| Delete 6 files | either corpus | 0.129 | 0.129 | unchanged |

The changes are in `index/fragments_bf8b`; entity, file and directory components are unchanged. The 4 MiB `.proxima` artifact is 5,263,360 bytes; at 256 KiB it is 1,331,200 bytes. Large initial indexing saves only 2.261 MB because more capacity is occupied by payload; incremental short-lived fragments save the full 3.932 MB each.

Process `write_bytes` does **not** show a corresponding reduction. Two-run medians (4 MiB→256 KiB): initial small 47.05→45.14 MB; initial large 168.17→168.38 MB; add small 18.03→20.04 MB and large 20.09→17.76 MB; modify small 26.38→26.53 MB and large 26.30→26.01 MB; delete small 18.45→18.41 MB and large 18.49→18.32 MB. The deltas are mixed. The separate 14–26 MB process-write volume is **not yet attributable to physical writes by storage component**; it must not be inferred from net index growth or native serialized-buffer counters.

One existing **4 MiB baseline** strace of the large six-file modify provides partial component attribution (receipt `cpp-finalize-profile-v1/strace-modify/`). It captured 462 successful `write`/`writev` calls on `index` paths totaling 5,369,255 bytes, plus 1,633 bytes to two atomic metadata files. Within `index`: `fragments_bf8b` 2,448,753 bytes, `entities` 2,003,305, `files` 909,633 and `directories` 7,311. The two largest syscall outputs were `fragments_bf8b/idmap.0/000037.sst` (2,291,199 bytes) and `entities/idmap.0/000037.sst` (1,945,118 bytes); numerous RocksDB `OPTIONS-*.dbtmp` files each received roughly 50–64 KB. Inventory showed 172 changed files: fragments +5,288,869 bytes, entities +6,973, files −126,329, directories unchanged; total net growth was 5,169,513 bytes. The trace also observed 36 `ftruncate` calls, including `fragments_bf8b/1/embedding.index.7.proxima` at 5,263,360 bytes, and 204 `fsync`/`fdatasync` calls totaling 148.5 ms. This supports two distinct costs: a 4 MiB Flat capacity reservation and multi-MB ID-map/RocksDB maintenance writes.

The same process reported `write_bytes=18,006,016` and `wchar=5,462,208`. The path-annotated syscall return bytes nearly explain `wchar`, but not the 18.0 MB storage-layer counter: about 12.6 MB is not assigned to files by this trace (likely mmap dirty-page writeback and/or kernel accounting; exact cause remains unproven). The syscall totals are not physical block-write attribution. The large modify ratio `write_bytes/net-growth ≈3.48×` is an observed amplification for one baseline pass, not a stable corpus-wide factor. No matching component-level trace exists yet for the 256 KiB candidate or 1.2k corpus.

## Latency and requested gates

Engine times (ms; median of two valid runs per variant):

| Operation | Corpus | 4 MiB | 256 KiB | Change |
|---|---|---:|---:|---:|
| Full index (gate ≤730 ms) | 1,213 | 809 | 866 | +7.0% |
| Full index (gate ≤3,140 ms) | 43,013 | 3,945 | 3,534 | −10.4%, high run-to-run spread |
| Add 6 files | 1,213 | 214 | 213 | −0.3% |
| Add 6 files | 43,013 | 223 | 236 | +6.1% |
| Modify 6 files (gate ≤440/590 ms) | 1,213 | 398 | 423 | +6.4% |
| Modify 6 files (gate ≤440/590 ms) | 43,013 | 415 | 429 | +3.4% |
| Delete 6 files (gate ≤345/320 ms) | 1,213 | 327 | 319 | −2.6% |
| Delete 6 files (gate ≤345/320 ms) | 43,013 | 334 | 321 | −3.7% (about 1 ms over target) |

Per-run raw values are in the receipt. The apparent large-index full-build improvement is not causal evidence: one 256 KiB run was 3.878 s and the other 3.191 s, while 4 MiB runs were 3.811 s and 4.080 s. The third official-SDK run was excluded for host contention. Small full indexing moved in the opposite direction. The incremental gates are near the observed range, but baseline already sits near them and these two-run medians do not establish a latency gain. No 80%-of-gap gate is claimed.

Interleaved warm query guard, same daemon/SDK, 8 observations per persisted index: small-corpus p50 26.5 ms (4 MiB) vs 24.6 ms (256 KiB), p90 27.7 vs 28.5 ms; large-corpus p50 36.3 vs 34.6 ms, p90 38.1 vs 37.8 ms. This is a narrow no-regression guard, not a query-speed claim.

## Native write-stage attribution

`NATIVE_WRITE_PROFILE` aggregates the complete lifecycle per daemon; spans overlap and are not additive. Across both valid A/B lifecycle profiles, work counts are exactly identical:

- 43k corpus: 412 staging batches, 90,340 staged docs, 1,755,479 FTS tokens, 1,047,615 terms, 365,653 scalar rows; 125.0 MB forward appended-doc memory, 69.7 MB evicted record-batch bytes, 31.9 MB estimated final FTS buffer, 86.0 MB FTS finish-batch output.
- FTS spill calls = 0; segment rollovers = 0. No work-count reduction or obvious repeated per-row/rollover path was observed at this workload size.
- Two-run native-profile medians (4 MiB→256 KiB, whole lifecycle): staging-write wall 2.254→2.095 s / thread CPU 2.080→1.941 s; FTS finish wall 1.189→1.076 s / CPU 424→390 ms; FTS merge CPU 398→366 ms; forward batch CPU 422→391 ms; scalar batch CPU 316→284 ms; FTS batch CPU 155→145 ms; vector batch CPU 75→99 ms. These lower candidate times are not isolated to the segment change and disagree with the small-corpus result; same counters plus shared-host variance prevent a causal speed claim.

Engine-level large full-index phase medians also overlap: 256 KiB `index_commit` 2.738 s, `index_optimize` 1.887 s, `index_streaming` 1.618 s, `index_prepare` 0.760 s and embedding 0.264 s. Small `index_optimize` was 0.644 s. Their broad spans cannot be added to estimate exclusive cost. They show why the 3.140 s gate is tight, but do not establish an achievable floor or prove the gate impossible.

## Correctness, build, and limitations

- Restart/reopen and freshness passed on the actual candidate. Candidate canary result text matched the 4 MiB control; added/modified markers were present and deleted markers absent.
- The 4 MiB-default reader opened the candidate-written indexes and found the new markers.
- Official `native/build.sh` pin-and-patch rebuild applied patch 0121; `native/build.sh --check` and its `native/verify.sh` passed. Official SDK SHA exactly matches the directly compiled candidate. The build emitted warnings in untouched native files (`-Wshadow`, `-Wreorder`, unused parameters, initializer/variadic-macro warnings); the changed `flat_streamer.h` line emitted none.
- The second full lifecycle's thread sampler had a non-fatal `/proc/<pid>/task` disappearance race during shutdown. Engine/MCP times, process I/O, file inventories and results were recorded; per-thread attribution from that pass is excluded.
- All measurements are synthetic and single-host; no production mutation, exclusive CPU, cold-boot distribution, or corpus larger than 43k entities was tested. Full storage-layer `write_bytes` still lacks component attribution; one 4 MiB baseline trace captures the syscall-return payload by storage family, but not mmap dirty-page writeback. The counters are application/native logical-work evidence, not proof of disk physical writes.

## Cleanup audit

After the third initial-only pass, removed only completed synthetic scratch and a temporary patch-check directory (no receipts or SDKs): `.tmp/native-write-campaign-0131-repeat3-baseline-4m` (221,356,572 logical bytes), `.tmp/native-write-campaign-0131-repeat3-candidate-256k` (215,671,424), and `.tmp/patch-check-0121` (13,531); total logical size 437,041,527 bytes. Filesystem available space rose from 25,989,738,496 to 26,214,354,944 bytes (+224,616,448; sparse/reflink accounting may explain the difference). Kept the 0130 strace workspace, raw receipts, all SDKs whose hashes are referenced by measurements, profile source, and active Cargo target. Canonical/production paths were not touched.

## Cost-floor assessment and next work

The only proven avoidable amplification in this experiment was fixed Flat segment reservation. It is now reduced. The largest remaining observed costs are native commit/finalization and required representation work (FTS finish/merge, forward and scalar batches, forced seals); existing evidence shows no FTS spill and no segment rollover at 43k. Per-file sealing and bounded/deferred-maintenance approaches remain rejected/out of scope; no such NO-GO was repeated.

The current data is insufficient to assign an exclusive cost floor because stage timers overlap, native profile is lifecycle-aggregate, physical write bytes are not assigned by component, and host contention causes large variance. Therefore the campaign is **not complete**. Next: explain the ~12.6 MB gap between traced syscall payload and storage-layer `write_bytes` (e.g. mmap/writeback accounting), obtain a matched candidate/small-corpus component trace if host conditions permit, and split native finalize/commit phases per operation; only then test an evidence-backed non-deferred write-path change. Keep Potion/CPU and all durability, freshness, recovery, query-result and format-compatibility invariants.

## 0132 follow-up — targeted compaction preserves an unselected WAL writer

Added `native/patches/0122-preserve-unselected-writer.patch`. For targeted snapshot compaction, when the active writer is not among explicitly forced segments, WAL is enabled, and its physical row count is below the output target, native optimize flushes the writer instead of switching to a new segment. Existing sealing remains for cases outside that predicate. The flush keeps the writer durable/searchable; it does not build a new persisted segment that this targeted compaction cannot select.

The Rust regression test covers both a clean active writer and an active writer containing a tombstone, targeted removal of persisted tombstones, FTS/vector filtering, close/reopen recovery, and a subsequent durable append. The test uses the one-document planner-cap hook to establish the persisted fixture; a no-cap diagnostic did not produce the required tombstoned persisted segment and was reverted.

Verification: direct full `zg_engine` suite and a Cargo full-suite run with an explicit native-SDK runner each passed **912, 0 failed, 33 ignored**. The first Cargo run's single failure was traced to Cargo's prepended `.tmp/build/cargo-target/debug/libzvec_c_api.so` (SHA `04a7…`), not the intended candidate SDK (SHA `950f…`); the pinned runner fixes the loader selection. Full receipts are under `receipts/0132-targeted-writer-clean-sdk-ab-20261225/verification/`.

This correctness result does not close the campaign or change the prior conclusion that the 0121 full-index latency gates and exclusive native cost floor remain unproven. The clean-SDK lifecycle A/B receipt is retained separately; its single counterbalanced pass remains exploratory and is not a latency acceptance claim.

## 0133 follow-up — targeted writer cost and convergence (2026-12-26)

The candidate stack passed the full `zg-engine` suite with **914 passed, 0 failed, 33 ignored**, including a child-process kill after targeted optimize followed by reopen and query/tombstone checks. The baseline negative control fails at the expected active-writer assertion; the candidate passes. Exact loader maps, SDK hashes, and Potion Code 16M / Model2Vec CPU payload hashes are captured in the 0133 receipt.

Direct 0131 native diagnostics attribute the avoidable work: the baseline seals unselected active writers in roughly 127–360 ms (one is a tombstone-only writer with six physical, zero live rows); the candidate's flush-preserve branch takes roughly 1.2–1.5 μs for the two observed preserved writers. This is a causal reduction of the identified seal component, not a total write-path speed claim. The candidate’s below-target physical-row guard bounds the writer; 0122 leaves all other optimize cases unchanged.

Five further counterbalanced 4,300-entity lifecycle pairs show the candidate generally lowering `index_optimize_files` for modify/delete. They are not a valid end-to-end qualification: one candidate run coincided with rising I/O pressure, and unrelated `code-outline` compilation overlapped baseline runs in the remaining pairs. The attempted repeat’s per-thread sampler also hit a non-fatal process-exit race. All source manifests match, all live and post-restart query canaries pass, and no candidate-specific write-byte or memory increase is established. After normal close, pair1 and pair3 had byte-identical total index sizes and the same segment-directory counts; pair2 differed by 4,178 bytes/two RocksDB files. This 0133-era run did not establish a candidate-specific memory delta; later no-gate 0146/0147 measurements do show higher candidate PSS, recorded below.

The direct avoidable seal cost is removed, so 0122 is retained in the patch stack and the lifecycle/crash regression stays. Do not claim the 80% threshold for total indexing: the 43k profile’s FTS finish, forward/scalar/vector batches, and IDMap writes represent required index construction; lock/metadata costs were not isolated as a safe high-ROI reduction. The global exclusive cost floor and stable end-to-end latency remain unproven because the phase timers overlap and no uncontended A/B window was available. 0121 remains an independent persisted-capacity reduction, not a latency result. No further low-risk native patch is justified by this evidence.


## 0134 — phase-accurate targeted optimize and residual work

The 0134 receipt adds four matched native profiles on a 128-file corpus. In each modify/delete optimize, baseline phase 1 seals the unselected active writer (92–111 ms); the candidate instead executes a clean-writer flush short-circuit (1–2 μs). Selected phase-2 compaction remains 111–160 ms. Whole native optimize spans fell 39.5% (modify) and 50.4% (delete) in the two diagnostic pairs, but host I/O PSI was 0.78–1.71% and background `zg` daemons were active; those ratios are descriptive, not production-latency estimates. Thus 0122 removes the measured avoidable writer-seal component; the remaining span is the selected persisted-segment rewrite needed to remove tombstones and rebuild indexes. This is component-level causal evidence only; the 128-file corpus is not production-size and instrumented application mutation-to-reply latency is mixed.

The flush/dirty-state audit explains the no-op: `Store::run_maintenance` calls `fragments.flush()` before the maintenance action, then native targeted optimize evaluates the already-clean writing segment. `SegmentImpl::flush_impl` returns when neither unflushed changes nor WAL records remain. The patch therefore does not add a second effective flush or move cost into later maintenance. Post-reopen query canaries and crash/WAL recovery tests are green; fragment count/bytes and net index growth match control (manifest metadata differs only due run-specific path/generation/timestamps).

For the flexible 80% convergence estimate, define the diagnostic achievable floor as baseline `collection_optimize_diag:total` minus its measured `writer_seal`, holding the remaining baseline phases fixed. Wall baseline/floor/target/candidate mean is 228.885/127.354/147.661/138.388 ms (modify) and 229.463/127.473/147.871/113.752 ms (delete). Thread CPU is 117.450/60.339/71.762/66.009 ms and 116.785/59.167/70.690/54.172 ms, respectively. Means clear the component target; one modify pair misses. This is a component-level estimate on a diagnostic corpus with nonzero I/O PSI, not a production-size latency gate or global cost floor.

Metric correction: the 0130 counter named `segment_lock_wait` wraps lazy scalar, FTS, and document-ID indexer loads before acquiring `seg_mtx_`; 189 ms/563 calls is not an isolated lock wait. The actual separately instrumented collection/schema/write lock waits are microseconds. Do not pursue a lock-ownership optimization based on that aggregate. The 0130 fsync/fdatasync trace spans fragment and scalar/file stores; those durability syncs have no evidence of redundant work. The process `write_bytes` versus syscall payload gap remains mmap/writeback and kernel-accounting territory, not a missing write/pwrite trace path.

The three uninstrumented large A/B attempts in 0134 are not qualified: pair 6 has unexplained component variance, pair 7 overlaps a `qmd.js embed` job, and pair 8 overlaps a concurrent `grammar_codegen --help`/`cargo run` in another worktree. The earlier 0131 large instrumented profiles are also excluded quantitatively because their host snapshots show concurrent `resource_boundary`/`large_components` CPU jobs, `qmd.js embed`, and load averages above 6. Loaded SDK/model/source identities and correctness canaries are verified, but no end-to-end latency claim is made. The external process was not stopped. The owner later cancelled the 180-second quiet-window watcher and explicitly disallowed a replacement gate. Subsequent no-gate runs 0146/0147 were executed with host telemetry recorded; clean global E2E latency remains unqualified, but the mission does not wait passively on a resource window. Continue source/profile work when a local measurement is informative.


## 0135 — production-size repeat blocked by external work

A predeclared ABBA with baseline/candidate SDKs on the synthetic 4,300-file lifecycle completed, and actual loaded-library maps, SDK hashes, Potion/Model2Vec file manifests, source manifests, live/post-reopen query canaries, fragment counts, and net growth all match. It cannot support latency: host snapshots show a repeating code-outline `cargo`/`rustc`/`grammar_codegen` process (90–100% CPU) overlapping all measured modify/delete windows. Preserve the measurements but exclude the entire ABBA batch; no averaging or candidate latency claim. The task-owned scratch index was removed after recording exact bytes and free space. At that historical checkpoint a 180-second no-compiler/low-PSI interval was proposed before another production-size A/B; the owner later cancelled that wait and prohibited replacement gates. See the subsequent no-gate receipts 0146/0147.

## 0136 — one clean production-size pair; second pair still required

After a 180-second window with no compiler/generator and CPU/I/O/memory PSI avg10 below 1%, guarded 0136 ran the 4,300-file lifecycle ABBA. The first matched baseline→candidate pair was clean. `index_optimize_files` fell 444.2→110.7 ms on modify (75.1%) and 547.8→117.7 ms on delete (78.5%); mutation-to-MCP-reply fell 1576.6→840.7 ms (46.7%) and 1554.2→696.4 ms (55.2%). This is one strong, representative, uncontended matched observation, consistent with 0122; it is not enough to establish a stable distribution, global achievable floor, or 80% of all avoidable write-path cost.

A second candidate→baseline pair was attempted in the same batch. Candidate snapshots passed; the baseline workload completed, but the guard rejected that arm because pre-operation I/O PSI avg10 reached 1.58% before add and 1.21% before modify. No compiler/generator signature was present in those snapshots. Do not use this pair for latency or pool the candidate-only arm with pair11. The `ABORTED` label in `run-order.log` is corrected by an appended qualification note: the workload finished; only its latency qualification failed.

All four runs load the intended SDKs (verified SHA and `/proc` maps), use the same 4-file/33,514,702-byte Model2Vec payload and matching operation source manifests, and pass live plus post-restart text canaries. Fragment files and growth are identical across arms (82→90 files and +1,358,849 bytes on modify; 90→92 and +495 bytes on delete; index growth +1,555,239 and +128,821 bytes). Swap is zero. Pair11 PSS was 255–259 MiB baseline and 270–272 MiB candidate; one pair does not establish a memory trend. The 0136 receipt includes raw outputs, host snapshots, checksums, and the exact scratch cleanup.

At the time this 0136 receipt was first analyzed, the next step was one counterbalanced candidate→baseline pair after another 180-second clear window. That pair is now recorded in 0137 below; the combined two-pair evidence remains mixed end-to-end.

## 0137 — counterbalanced confirmation; no stable full-write latency claim

After a second fresh 180-second clear window, pair13 (candidate→baseline) passed its process/PSI guard and the same SDK/model/source/canary checks. It did **not** replicate pair11's modify latency direction: candidate→baseline `index_optimize_files` was 324.3→201.3 ms and reply was 1667.4→733.0 ms. Delete `index_optimize_files` was 121.5→195.8 ms and reply 663.3→587.7 ms. In both qualified pairs, whichever arm ran first was slower in the overall reply and many phase timers. This is consistent with a first-run/cache/carryover effect; its cause is not isolated.

Across only the two clean counterbalanced pairs (0136 pair11 and 0137 pair13), candidate means are: modify/delete `index_optimize_files` 217.5/119.6 ms versus baseline 322.8/371.8 ms (−32.6%/−67.8%); total `index_optimize` 394.9/145.0 ms versus 443.4/421.4 ms (−10.9%/−65.6%); mutation→MCP reply 1254.1/679.8 ms versus 1154.8/1070.9 ms (+8.6% slower/−36.5%). Modify's end-to-end sign reverses with order, and candidate means also show higher modify flush-fragment/scalar timers. These two pairs support the targeted stage effect but not a stable whole-write latency or global-floor claim; the flush difference cannot yet be attributed to the patch separately from first-run effects.

Campaign convergence: retain 0122 for the directly proven elimination of the unselected-writer seal, with full correctness/recovery coverage and no observed disk/segment regression. Retain 0121 only for its demonstrated capacity reduction. The production-size evidence is now two clean counterbalanced pairs, but it is mixed end-to-end; do not claim the 80% global threshold. The remaining 0130/0134 write stages are required compaction/flush or not isolated as redundant work, and lock/sync ideas have no evidence-backed ROI. A broader latency claim would require a new design controlling cold/warm order and phase attribution; repeating the same harness is not currently justified.

Memory qualification across the two clean pairs adds a real tradeoff: candidate PSS exceeds baseline at all modify/delete endpoints by +14.2/+25.4 MiB and +12.4/+23.9 MiB respectively (pair11/pair13), with nearly all delta in anonymous PSS. It is already visible after initial indexing and persists through the lifecycle, consistent with the intentionally retained under-`output_target` writer; exact allocation attribution is not instrumented. Mean PSS delta is about +19.8 MiB modify and +18.2 MiB delete (about 7–8% of this process). Process swap remains zero and fragment/index growth is unchanged. This is a modest but explicit memory tradeoff on the measured host, not “no memory regression”; the byte ceiling at larger payloads is not established.

## 0139–0140 — empty-IDMap preflight and finalize/close cost-floor follow-up (2026-12-26)

### Fresh empty IDMap reads

`native/patches/0123-skip-empty-idmap-preflight.patch` is a narrow, experimental follow-on to 0122. On a fresh IDMap path only, it avoids RocksDB `Get`/`MultiGet` misses until a successful persisted write makes the state conservative. Pending-map checks remain intact; existing paths and reopened databases still query RocksDB. This separates required duplicate detection from avoidable absent-key reads. It changes no persistence format or commit/flush behavior.

Exact SDK and correctness evidence is in `receipts/0139-idmap-empty-db-preflight-20261226/`: round70 candidate library hash `4404788131a018ed302c8c431366ac77b81e8020a95661006bd1dd28f80c5fc9`; focused native fresh-staging C API test 1/1; direct serial engine suite 914/0 failed/33 ignored with loader identity confirmed. The first Cargo-run attempt used a stale debug library and is explicitly excluded.

Receipt 0140 contains two order-reversed component pairs on the same generated source and production-default Potion/Model2Vec CPU setup. Both arms recorded 412 calls. Candidate preflight wall was 31.702 ms and 30.081 ms; baseline was 73.909 ms and 84.319 ms. Mean reduction: 48.222 ms, or 61.0% of this full measured stage; thread-CPU reduction 47.608 ms, or 60.8%. The remaining ~31 ms is still part of the pending overlay/preflight. The candidate removes the DB probe branch, but the precise per-call RocksDB-only slice is not separately instrumented. The measured stage delta is the conservative causal estimate.

This is not a whole-write speedup. In both exploratory fresh-index pairs candidate MCP wall time was slower (+895 ms and +437 ms); finalize/seal timings varied substantially and are outside the changed branch. Incremental post-restart writes had zero preflight calls. The observations therefore support a fresh-build component win while leaving end-to-end latency unresolved. Restart add plus FTS canaries passed on both SDKs; file counts and fragment-store counts matched, with only tiny byte differences. PSS/RSS snapshots vary by order and allocator; they do not establish memory neutrality or a stable memory regression. No long-run memory/disk/maintenance claim follows.

### Collection lifecycle and repeated flush audit

The 0130 large profile shows `index_flush_fragments` 140.493 ms and `index_flush_scalars` 114.696 ms, aligning with the first four actual native collection flushes (~255 ms total) during finalize. After `finalize_end`, `IndexStore::close` calls flush again; the four native collection flushes at close total only ~92.9 μs. They are an idempotent no-op floor, not a viable 80%-of-avoidable-cost target. The broader close span is ~63.9 ms and includes durability/health/teardown work; do not attribute it to native flush or remove close-on-error guarantees.

`read_only_noop_pass` is invoked only under `TryNoopPass` when the manifest matches. It uses a read-only store to establish no-op vs work and reuses the plan for a real write; native fragment handles are lazy on that route. A second writable store open is required for the write lock/ownership boundary, not an accidental second native writer open per batch. `Fragments`/native collection handles are cached within a write session. Current evidence does not justify cross-operation handle caching or close-flush elision.

### Convergence and next direction

Required work remains: pending-key duplicate checks, RocksDB writes/flushes, forced sealing/building needed to publish a fresh index, and close-time durability/health. Measured avoidable work so far includes unselected-writer sealing (0122 component result) and empty-DB preflight reads (0123). The 0123 component reduction is useful, but total write-path achievable floor is still not quantified; E2E observations are noisy and sometimes directionally adverse. Keep 0121 (capacity only), 0122 (writer-seal component), and 0123 (fresh empty-IDMap component) separately attributed. At this pre-0144 checkpoint the campaign still lacked cost-floor evidence. The owner cancelled all 180-second quiet monitoring; PSI is telemetry, not a gate. Follow-up on commit/finalize and collection/segment costs is recorded in 0144–0148; the final component-level disposition is in 0148.

### 0124 — reuse the pending-IDMap lookup buffer

The 0123 fresh-empty fast path correctly retains the pending overlay to detect duplicate keys across batches. That overlay still used `pending_.find(std::string(keys[i]))`, allocating a new temporary for every probe. Entity IDs are 32 ASCII bytes and fragment IDs 40; both exceed the 15-byte libstdc++ SSO capacity in the pinned toolchain. 0124 reuses one string buffer per batch and assigns each key into it before the existing map lookup. This changes no map ownership, lock, duplicate, persistence, or reopen semantics.

Profiles in both reversed-order 0141 pairs report 412 calls and 90,340 rows per arm. The source-based allocation estimate is ~90,340 temporary lookup strings down to ~412 batch buffers (99.54% fewer; allocator calls were not directly instrumented). The mean remaining `staging_id_preflight` fell from 34.224 to 28.450 ms wall (16.9%) and 33.960 to 28.324 ms thread CPU (16.6%); both individual pairs favor 0124. This is a small absolute win (~5.8 ms for the generated 4,307-file fresh build), but low code complexity and repeatable component direction support retaining the candidate.

Validation used round71 (SHA `49c382f09a81b04300569d7f1d33c9b4e98bccdc47a9ac19325cebdd4e24d7fd`) and exact loader mapping: focused fresh-staging native C API 1/1; serial `zg-engine` 914 passed, 0 failed, 33 ignored; restarted add and FTS canaries passed on both 0123 and 0124. File counts and fragment counts match. Candidate build PSS/VmHWM was higher in both pairs, but the few-dozen-byte buffer cannot explain multi-MiB differences; retain as unexplained resource variance and avoid claiming memory neutrality.

Whole-operation MCP wall time favored 0124 by 0.67–0.99 seconds in these pairs, but the changed component saved only 3–9 ms and unrelated commit/stream/seal stage timings differed by hundreds of milliseconds. This is **not** clean E2E evidence. The 0124 change is retained as an isolated preflight component improvement, not as a whole-write-path claim. Receipt details, raw profiles, exact SDK identity and scripts: `receipts/0141-idmap-lookup-buffer-20261226/`.

The mission remains open: 0121 capacity growth, 0122 unselected-writer seal work, 0123 empty-IDMap DB probes, and 0124 per-key temporary allocations are separate effects. Clean E2E qualification is still pending; the owner cancelled the quiet-window watcher and PSI is telemetry only. Continue investigating other attributable commit/finalize and collection/segment work rather than waiting.


## 0142 — queued commit accounting and next RocksDB lead

The Rust queue already computed row and payload-byte totals at admission for threshold/accounting. `CommitSink::flush` then traversed the same queued `PendingFileCommit`s a second time for `pending_commit_row_count` and `pending_commit_payload_bytes`. The 0142 candidate transfers the exact queued counters with `mem::take`; release builds remove those two duplicate traversals, while debug assertions validate that counters still match the commits. Batch grouping and persistence are unchanged.

Two production-default-model AB/BA pairs used the same runtime-mapped native SDK (`49c382f0…`) and identical 4,307-file/98,945-native-row/135-flush workload. Wall and process CPU deltas reversed with order; an unaffected native preflight stage also varied. Thus this is retained as source-level work elimination only, not an E2E speedup claim. Full exact-SDK engine suite passed 914/0/33; after restart both binaries added one file with 4,307 unchanged and zero failures. Receipt and hashes: `receipts/0142-queue-accounting-scan-20261226/`.

A new native lead is a likely duplicate RocksDB default-CF flush. `RocksdbContext::flush_unlocked` flushes every `cf_handles_` entry, then invokes the no-argument `DB::Flush(options)` again. Pinned RocksDB 8.1.1 documents that no-argument overload as a default-column-family flush, not an all-CF flush; `FlushOptions.wait` defaults true. The writable context's handle list includes the default CF and all extant CFs, while `atomic_flush` is false by default and not set by `prepare_options`. Public collection flush serializes mutations through collection write/maintenance locks; both IDMap and inverted-indexer contexts are flushed beneath segment flush. This is strong source-level evidence of repeated default-CF work, but its wall/CPU contribution and crash-recovery behavior are not yet measured. Investigate as 0143 using a matched SDK pair, preserve the 0121/0122 disposition, and keep clean 0122 E2E qualification pending.


## 0143 — RocksDB duplicate default-CF flush and close lifecycle

The new 0125 patch removes the redundant no-argument `DB::Flush` after `RocksdbContext::flush_unlocked()` already awaits every CF handle, including default. Exact SDK suite passed 914/0/33 ignored, candidate loader identity verified, and the existing process-kill/reopen writer regression is included. Four counterbalanced 4,307-file production-model pairs did not show a stable end-to-end improvement: candidate-minus-baseline initial MCP deltas were +200/+47/+1,131/−141 ms; restart/add deltas −754/+112/+55/−58 ms. The `storage_close` substage was faster in 3/4 incremental pairs (median −31 ms), but IDMap stage time was slower in 3/4 and inverted-indexer stage time slower in 4/4; bytes were similar. Retain 0125 only as a proven no-semantics duplicate-call elimination, with no E2E or physical-write claim. Full details are in receipt 0143.

Receipt 0144 completed the close-lifecycle follow-up: the native close-time Collection flush pass is 0.097–0.222 ms across four handles; IDMap nested RocksDB close flush is 6.7–9.1 μs; destructor teardown is 7.244 ms across six collections, with no material rollover-builder or lock wait. No suppression patch is warranted. The 77–227 ms Rust `storage_close` boundary is not accounted for by native flush/teardown; Store integrity verification/trust-record work or related I/O remains unprofiled. The large `drain_rollover_phase2` span is a wait overlapping required FTS sealing (~1.262 s, ~45 μs drain-thread CPU), not independent idle work. The 12.6 MB `write_bytes`/syscall-byte gap remains unattributed; do not optimize it without evidence.


### 0144 — native close lifecycle measured; no suppression patch

Receipt 0144 directly traced `IndexStore::close`, native Collection destructor close, `RocksdbContext::close`, and IDMap close flushes. Four native Collection flushes inside Store close total only 0.097–0.222 ms. IDMap close is sub-ms, with 6.7–9.1 μs in nested RocksDB close-flush spans. Six `CollectionImpl::close_internal()` destructor calls total 7.244 ms; 12 full RocksDB closes total 4.516 ms; close-flush subspans total 94.6 μs. Rollover-builder stop and maintenance/schema lock waits sum to ~32.6 μs. The 149–227 ms Rust `storage_close` wall boundary is not explained by native flush/teardown; its integrity-verification/trust-record path and related I/O were not separately attributed.

No close-flush suppression patch is justified; preserve durability and error paths. Incremental process `write_bytes` remains ~5.5 MB versus ~0.82 MB `wchar`, an unresolved accounting/writeback gap, not evidence that close flushes are expensive. 0125 remains structural default-CF duplicate removal with no stable E2E or physical-write claim. 0122 clean E2E qualification remains pending. Receipt 0144 preserves scripts, exact SDK hashes, raw timelines, resource snapshots, and source-restoration evidence.


### 0145 — forced finalize call-order audit (no patch)

The forced path performs explicit flush, seal, then build-index. The later build-only stage is negligible in existing 4,300-file traces: fragment 49–153 μs and scalar 117–338 μs across ten arms; seal stages are 1.111–1.530 s and 219.5–329.0 ms respectively. Native `dump_forward()` calls the shared `flush_locked()` helper, but after a successful preflush `flush_impl()` returns early on clean state, so native component/IDMap flush work is not duplicated. Removing the preflush would move the required persistence into dump, not eliminate it; combine/remove seal/build only for a sub-ms maximum gain with lifecycle-order risk. No patch. See receipt 0145 for source references and the reproducible aggregation script.


### 0146 — 0122 no-gate ABBA (not a clean E2E qualification)

A counterbalanced four-arm run used the same pinned Rust binary and verified round66/round68 runtime maps. Query/restart canaries and matched source manifests passed. 0122 improved the `index_optimize_files` stage by 52.8–107.9 ms in each modify/delete pair, but whole reply latency reversed sign across pair order (+54.3/−10.2 ms modify; −57.6/+33.5 ms delete). PSS rose 6.1–23.6 MiB; index inventory growth and file counts were identical. I/O PSI rose during the run, so this supports component improvement only, not stable E2E latency. Keep 0122 for the directly removed 127–360 ms unselected seal span, with memory cost explicit. No watcher or PSI gate. Receipt 0146 preserves per-arm maps, model/source parity, canaries and telemetry.


### 0147 — cumulative current stack (0122–0125) against 0121 baseline

The exact Rust binary and round66/round74 SDK maps were verified; all query/restart canaries passed and inventory file counts matched. In low-I/O pair16, summed initial/add/modify/delete reply time was 4.7034 s baseline vs 4.6019 s candidate (−101.5 ms, one pair only); target optimize-file spans for modify+delete fell 434.1→253.8 ms (−180.3 ms). The add and modify reply times rose, so this is not a clean overall latency result. Pair17 overlapped a sudden I/O PSI rise to 3.04% and a `kaggle kernels status` process at 91% CPU; candidate arms were +0.5–1.4 s slower and PSS up to +70 MiB. Preserve but do not attribute those deltas to source.

The write-counter discrepancy is still unattributed: process `write_bytes` differed from traced `wchar` by about 12.6 MB in the relevant audit. mmap/page-cache/kernel attribution may explain it, but no redundant syscall or lost durability write was proven. `storage_close` residual (77–227 ms) is post-write file/directory/native-storage verification and a trust fingerprint/record written after native owners drop. It is correctness work that lets the next pass skip a full probe; no redundant step is demonstrated. Avoid changes to verification or flush semantics absent causal evidence.

**Campaign status:** component-level redundant work has been removed where directly demonstrated; the cumulative candidate retains correctness and short repeated add/modify/delete/restart behavior. A stable full-path E2E floor and global 80%-of-avoidable-work claim remain unqualified. No quiet-window watcher or PSI execution gate is active.


### 0148 — final convergence disposition

The campaign converged at the component/work-elimination level: the fresh empty-IDMap component and unselected-writer seal each have a source-backed floor and direct component evidence; duplicate default-CF flush and Rust queue accounting were removed structurally; FlatStreamer capacity reduction is separately attributed. Full-stack correctness and repeated lifecycle canaries pass. The candidate carries a measured PSS cost and the 0147 cumulative end-to-end estimate is not stable (one low-I/O pair, one pair contaminated by an external I/O spike). Therefore there is no global end-to-end speedup or global 80%-of-avoidable-work claim. The remaining close-path verification/trust record and native FTS/scalar construction are required by the current correctness/durability contract; no redundant high-ROI step was identified. The clean global E2E qualification remains pending as an evidence limit, not a reason to wait or a gate. See receipt 0148 for the quantified component floors and residuals.
