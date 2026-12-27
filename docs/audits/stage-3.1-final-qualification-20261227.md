# ZVEC-GREP Stage 3.1 Final Qualification Closure

Date: 2026-12-27

Qualification verdict: **NOT READY FOR RELEASE**

Owner decision (2026-12-27): **ACCEPTED DEVELOPMENT BASELINE; LOCAL MAIN MERGE AUTHORIZED**

Implementation candidate: `f20d7b5502716e0d659131e400902e2ac20090a7`

Stage 3 qualification checkpoint: `231631f433152c1d55e9e36abea8e907bc12a13d`

This addendum closes the Linux file-cache-cold retrieval probe and extends the generated lifecycle workload. It does not clear the global performance gate or the Windows native-lock gate. No implementation or dependency changed during Stage 3.1, so the Stage 3 Rust workspace, native SDK, and compatibility PASS results remain valid for the same candidate.

## Exact artifacts and workload

| Item | Identity |
|---|---|
| Candidate source | `f20d7b5502716e0d659131e400902e2ac20090a7` |
| Candidate release CLI | SHA-256 `55352e6cd5041d1b3174ae0421534657bb47bf2926fd3be97f9e296ddab57c05` |
| Candidate native SDK 0126 | SHA-256 `e83c1438d75ba64bae4bb53755411d95a34caab1c0eba51515403db160a70152` |
| Baseline source | `3948e27c11c1f4076859565eb1c58521cf182f69`; archived source tree and CLI identities are recorded in the Stage 3 report |
| Baseline native SDK 0125 | SHA-256 `db7eb58fb704ac221d0745b11c749fe7687b436f9cf734b01274b7dda2969e11` |
| Workload | Potion Code 16M v2 / Model2Vec / CPU, current Flat default, deterministic generated workspace of about 4,300 files |
| Model source tree | SHA-256 `9f4a765f2a6266c6d34a6998cd6520ddcea54ace0035de7fb52f10a68fe7d265`; unchanged after probes |
| Runtime library identity | Stage 3 and lifecycle MCP receipts record the expected mapped 0125/0126 SDK paths. The direct cold CLI used the same hashed binaries and SDK paths. |

All changed workspaces and model copies were synthetic scratch data. Existing Stage 3 indexes were opened with refresh disabled for direct retrieval; their manifests remained unchanged. Each direct retrieval arm had its own byte-identical model copy. The model sidecar could be generated in those copies, while model weights and the source tree stayed unchanged. No canonical dataset or index was changed or copied.

The measurements used per-file `POSIX_FADV_DONTNEED` and `mincore` observations. No global cache drop, PSI execution gate, external watcher, sampler, or post-write quiet wait was used. The normal product watcher was present only in the daemon lifecycle workload.

## Performance diagnosis

Stage 3's matched full-lifecycle pairs measured candidate-minus-baseline totals of +6.9% and +37.2%. Single-dimension Rust/SDK isolations in the Stage 3 report were close or reversed with run order. The Stage 3.1 probes add evidence but do not produce a stable candidate effect.

### File-cache-cold retrieval

The direct retrieval run evicted the exact scratch index and the arm's isolated model copy. `mincore` observed 0.0% resident pages before every query. Each first query incurred 722 major page faults, read 125,448–126,000 bytes reported as filesystem input, found the expected indexed path, and left the index manifest unchanged.

| Arm | First query | Two later fresh-process queries with page cache warm |
|---|---:|---:|
| Pair 20 baseline | 366.9 ms | 211.6 / 206.7 ms |
| Pair 20 candidate | 322.7 ms | 289.8 / 231.3 ms |
| Pair 21 candidate | 348.0 ms | 198.1 / 229.7 ms |
| Pair 21 baseline | 315.8 ms | 207.7 / 212.2 ms |

The candidate is faster in pair 20 and slower in pair 21. These are single observations per arm and include process/model startup. They do not qualify a latency difference. The direct CLI output has no explicit freshness field; separate MCP reopen and lifecycle canaries reported `freshness: fresh` and found the expected paths. The probe establishes a cold Linux page-cache retrieval path. It does not control storage-device/controller caches or claim physical-media coldness.

### Repeated incremental lifecycle

The first soak completed four add/modify/delete/rename cycles on four ABBA arms. The persisted Pair 23 baseline and candidate workspaces then received eight more cycles each. Each extension ran cycles 5–12 in one daemon process after reopening the existing index; it was a new process session after the first four cycles. Every one of the 64 extension operations succeeded. Every cycle status was ready with zero pending and zero failed files, and cycle 12's query canary was fresh.

| Pair 23 extension metric, cycles 5–12 | Baseline | Candidate |
|---|---:|---:|
| Total reply wall time | 19.686 s | 29.167 s (+48.2%) |
| Process CPU | 13.81 s | 14.24 s (+3.1%) |
| Process read bytes | 5.00 MB | 5.01 MB |
| Process write bytes | 701.6 MB | 699.6 MB |
| I/O PSI avg10 before operations | 0.37–3.86% | 4.44–5.98% |
| PSS at cycle-end snapshots | 197–244 MiB | 183–222 MiB |
| Open file descriptors / total threads | 15 / 107–110 at every cycle end | 15 / 107–112 at every cycle end |

Candidate wall time is substantially higher in this extension, so the measurement cannot clear a regression. The candidate arm ran under higher I/O pressure; process CPU and read/write volume were nearly equal, and several wall outliers were close to 1.5 seconds without a corresponding CPU or write-volume increase. This supports host/I/O wait contamination as a plausible cause but does not prove it. Stage 3's isolations also do not identify a candidate-specific component cause. The appropriate disposition is **performance unresolved**, not pass and not a confirmed code regression.

After cycle 12, both indexes had 598 files and 165,699,512 bytes. Both had 283 SST files, 26 RocksDB log/WAL files, and two fragment segment directories. The index grew by about 22.3 MB from cycle 4 in both arms. File/segment growth is real for this repeated synthetic workload, but the candidate and baseline inventories match; these observations do not establish a compaction or maintenance failure. PSS fluctuated rather than increasing monotonically in the candidate. The 8-cycle single-process extension and 12-cycle persisted history are not an hours-long service soak and do not qualify indefinite retention or maintenance debt.

No code change was justified by the extended soak. At the owner request, one matched ABBA run was executed on fresh scratch workspaces after the host-load snapshot was lower, followed by one scoped-settlement ABBA control. No benchmark loop was run.

### Owner-requested ABBA recheck after lower host-load snapshot

The host I/O PSI avg10 snapshot immediately before the run was 0.66%. It rose to 4.76% by the final snapshot, so this run did not stay at the initial pressure level. PSI was recorded as telemetry only and did not gate execution.

The run used the same Stage 3 baseline/candidate CLI and SDK hashes, four independently generated 4,307-file workspaces in baseline → candidate → candidate → baseline order, the production Potion Code 16M v2 / Model2Vec CPU model, current Flat default, and separate scratch model copies. All initial source manifests matched. The canonical model tree and each scratch copy's safetensors weights remained unchanged. Runtime map receipts identify the expected 0125/0126 SDKs. Final canaries passed with fresh results and each index ended at 310 files and 136,355,608–610 bytes.

| Wall-time phase | Pair 20 baseline / candidate | Pair 21 baseline / candidate | Two-pair mean candidate delta |
|---|---:|---:|---:|
| Initial full indexing | 3.012 / 2.949 s (−2.1%) | 3.425 / 4.660 s (+36.0%) | +18.2% |
| Add/modify/delete/rename replies summed | 5.439 / 3.133 s (−42.4%) | 3.999 / 2.107 s (−47.3%) | −44.5% |

The +48.2% candidate wall-time result from the prior extension did not repeat for incremental operations: candidate sums were lower in both pairs here. This makes host/I/O contamination a stronger explanation for that extension result, but does not prove it. Initial indexing remains split by pair. In pair 21, the candidate took 4.660 s versus 3.425 s baseline despite lower process CPU (4.67 versus 5.14 s) and lower process write bytes (165.5 versus 168.3 MB); meanwhile the host I/O PSI was rising and process read bytes also differed. The measurements do not isolate a cause or establish a stable global gain.

The recheck adds a short PSS observation: candidate PSS was 6.3–14.3 MiB above baseline at pair 20 incremental response boundaries and 21.7–34.6 MiB above at pair 21 boundaries. The difference was predominantly anonymous PSS; file PSS was slightly lower for candidate. Candidate PSS after final reopen queries was +10.1 MiB and +22.4 MiB in the two pairs. This is consistent with the previously observed retained-memory trade-off but does not attribute it to a specific patch. The earlier eight-cycle soak showed the opposite baseline/candidate endpoint ordering, so long-run magnitude remains unresolved.

This single ABBA strengthens the evidence that the earlier incremental wall-time outliers were host-sensitive. It leaves global performance unqualified because full indexing remains inconsistent across pairs, I/O pressure rose during the run, and the PSS effect needs to remain visible in the resource trade-off.

### Scoped-settlement ABBA versus continuous control

The owner reports that the benchmark was the only heavy workload; two other agents were research-only. This is the host context for the comparison. PSI remains global telemetry and cannot identify individual writers.

The prior continuous ABBA had no explicit filesystem settlement between completed index operations. The control here used fresh generated workspaces with the same baseline → candidate → candidate → baseline order and artifacts. Before it started, the harness synchronously fsynced only the preceding benchmark's owned scratch tree: 18,508 files and 249 directories covering 857,134,769 bytes, in 233.7 ms. Before each indexing request it fsynced the generated or modified source paths and parent directories. After each completed MCP index response it fsynced that arm's entire synthetic .zvec-grep tree and directories before starting the next index operation. All fsync time is reported separately from product reply wall time. No global sync, page-cache drop, PSI wait, or unrelated-process action was used.

The five post-response barriers per arm each visited 1,285 index files cumulatively. Total barrier time was 0.814 s baseline / 1.284 s candidate in Pair 24, and 1.162 s baseline / 1.309 s candidate in Pair 25. Per-barrier times ranged from 63.6 to 496.0 ms. Source setup fsync, outside index timing, ranged from 0.63 to 2.96 s for the same 4,307 files and 10.9 MB. These ranges show storage work continuing at the benchmark boundary; the barrier did not wait for PSI.

| Settled-mode wall time | Pair 24 baseline / candidate | Pair 25 baseline / candidate | Candidate delta |
|---|---:|---:|---:|
| Initial full indexing | 5.156 / 5.095 s | 3.365 / 3.387 s | −1.2% / +0.7% |
| Incremental add/modify/delete/rename replies summed | 3.584 / 4.627 s | 5.309 / 4.407 s | +29.1% / −17.0% |
| Incremental replies plus their four post-response fsync barriers | 4.223 / 5.714 s | 6.407 / 5.512 s | +35.3% / −14.0% |

The settled full-index pairs are near parity, while the continuous control had −2.1% and +36.0% candidate deltas. This does not support a stable candidate-specific initial-indexing slowdown. Both baseline and candidate initial indexing moved from about 5.1 s in Pair 24 to about 3.4 s in Pair 25 even though I/O PSI rose from 1.69% at run start to 5.90% at run end. The sequential phase shift therefore tracks benchmark state or cache/runtime warm-up more closely than artifact identity. The experiment supports benchmark-induced carry-over as the best explanation for the earlier +36% continuous pair; it does not isolate the split between pending writeback and warm caches.

Candidate initial-index process write bytes were not higher: 170.3 versus 171.2 MB in Pair 24 and 170.4 versus 171.5 MB in Pair 25. Incremental process write volume was also similar or lower for candidate. The owner-reported lack of another heavy workload plus the PSI rise during this benchmark supports benchmark-induced pressure over external contention. The run did not collect process-level I/O attribution, so small background activity cannot be excluded from global PSI.

The separate fsync totals were higher for candidate by 0.47 s in Pair 24 and 0.15 s in Pair 25, which could indicate post-response writeback cost. Including full-index replies and all five barriers, candidate was +15.2% in Pair 24 and −7.4% in Pair 25. Per-operation signs varied and process write bytes did not increase. This is a possible cost-displacement signal, not causal evidence of a candidate bottleneck. No optimization is proposed from it.

PSS remained order-sensitive in this control. Candidate-minus-baseline incremental boundary deltas ranged from −24.7 to +23.3 MiB in Pair 24 and −29.3 to −20.9 MiB in Pair 25. Final reopen deltas were −9.4 MiB and +27.9 MiB. The prior continuous ABBA had positive candidate deltas, so these observations do not establish a stable retained-memory effect.

## Platform support and native lock

The host is Linux x86_64 and has only `x86_64-unknown-linux-gnu` installed. No Windows runtime, Wine, PowerShell, or MinGW compiler is available. The package matrix includes Windows x64 and ARM64. `native/README.md` states that Windows builds use a kill-on-close Job Object, while also requiring target smoke tests before claiming Windows qualification.

Stage 3's cache-lock descendant and competing-admission regressions pass on Linux, including SIGTERM and SIGKILL cases. This does not execute the Windows Job Object path. Windows lock lifecycle is **not qualified**. Closing this gap requires a Windows runtime test of the supported native helper path covering descendant work after parent termination, cancellation/abnormal exit, competing admission, cleanup/recovery, and confirmation that unrelated processes are not terminated. No Windows PASS is inferred from source inspection or Linux simulation.

## Qualification matrix and finding disposition

| Area / finding | Stage 3.1 disposition | Evidence and limit |
|---|---|---|
| Owner-selected incremental contract (F1) | **PASS on qualified Linux candidate** | Stage 3 workspace/WAL/crash/reopen evidence remains valid. Stage 3.1 fresh/reopen canaries and all 12-cycle persisted-workspace statuses converge. This is not fault injection at every interruption point. |
| Native cache lock descendants (F2) | **PASS on Linux; Windows OPEN** | Linux baseline reproduction and candidate regression pass remain valid. Windows Job Object behavior was not run on a Windows host. |
| Native-cache fingerprint (F3) | **PASS on qualified Linux profile** | Stage 3 tests for inherited build inputs, tool identities and same-path replacement remain valid; no native input changed. |
| Optional RAG generation gap (F4) | **Deferred to separate RAG mission** | No RAG scope or implementation was added. |
| Full Rust, native ABI/linkage, formatting, lint, package and core correctness | **PASS inherited from Stage 3** | Source, SDK inputs and dependencies did not change after the candidate qualification. Comprehensive checks were not rerun. |
| Cold retrieval | **PASS for Linux page-cache-cold synthetic query path** | All four arms reached 0% page residency, incurred major faults, returned the expected path and preserved index hashes. Physical-device cache state and production-corpus breadth remain outside this evidence. |
| Freshness/reopen | **PASS for tested synthetic lifecycle** | MCP reopen canaries returned fresh results. Direct cold CLI query itself does not expose a freshness field. |
| Repeated resource lifecycle | **PARTIAL** | Twelve persisted cycles, eight in one extension process; stable FD/thread counts and matched index inventory. Fresh continuous and scoped-settlement ABBAs show conflicting PSS deltas, including −29.3 to +23.3 MiB at incremental boundaries and −9.4/+27.9 MiB at settled final reopen. Not a long-duration service soak; PSS and maintenance debt beyond the measured window remain unresolved. |
| Initial indexing slowdown | **No stable candidate-specific effect under scoped settlement; benchmark carry-over is best supported** | Continuous Pair 21 measured +36.0% candidate wall time; settled Pair 25 measured +0.7%, with Pair 24 at −1.2%. Both artifacts shifted together across run position. The exact split between writeback accumulation and cache/runtime warm-up remains unresolved. |
| Global performance | **NOT QUALIFIED** | Continuous initial-index deltas (+36.0% in Pair 21) fell to −1.2%/+0.7% in the scoped-settlement control, supporting benchmark-induced carry-over rather than a stable implementation slowdown. Incremental pairs and fsync-inclusive totals still change direction; candidate fsync tails are suggestive but not causal. PSS remains variable. |
| Persisted compatibility and production corpus diversity | **PASS only for Stage 3 tested fixtures; broader coverage OPEN** | Synthetic current Flat and selected historical HNSW checks remain valid. This does not qualify every historical layout or corpus shape. |
| Ignored-test inventory | **Unchanged from Stage 3** | No ignored tests were bulk-enabled. Existing environment-specific tests and gaps remain in the Stage 2 appendix and Stage 3 report; Stage 3.1 changed no implementation. |

## Owner decision and core-scope closeout

The owner accepts implementation candidate f20d7b5502716e0d659131e400902e2ac20090a7 as the development baseline and authorizes its local merge into main. This is a development integration decision, not a qualification PASS or release-readiness decision.

Stage 1–3 development-core work is closed at this baseline. The actual qualification matrix above remains unchanged: performance attribution/resource trade-offs are unresolved, Windows Job Object lifecycle is unqualified, and the broader persisted-index/platform/corpus limits remain open. These items move to the [release qualification backlog](../release/CORE-QUALIFICATION-BACKLOG.md). F4/RAG remains outside this mission.

## Final decision and retained receipts

The owner authorizes merging this development baseline into main. The qualification verdict remains **NOT READY FOR RELEASE**: global performance/resource evidence is unresolved and the Windows native-cache Job Object lifecycle has no runtime evidence. Acceptance criteria were not lowered.

The Stage 3 report retains the original qualification and finding evidence. Stage 3.1 raw scripts, JSON rows, command outputs, timing reports, server logs, runtime maps and model/index manifests remain in the preserved research worktree at /home/masis/src/zvec-grep-perf-open-20261220 under:

- `.research/bottleneck-core-optimization/receipts/stage3-1-final-qualification-20261227/`
- `.tmp/stage3-1-cold-isolated-20261227/`
- `.tmp/stage3-1-isolated-soak-20261227/`
- `.tmp/stage3-1-now-benchmark-20261227/`
- `.tmp/stage3-1-settled-abba-20261227/`

The committed [Stage 3.1 SHA-256 manifest](stage-3.1-final-qualification-20261227.sha256) covers every file in the Stage 3.1 receipt directory. The Stage 3 checksum manifest continues to cover its separate 196-file evidence set.
