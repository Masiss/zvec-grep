# ZVEC-GREP Performance and Qualification

Status: **canonical evidence overview**; the owner accepted f20d7b5502716e0d659131e400902e2ac20090a7 as the development baseline and authorized local merge. This does not change release qualification: global performance/resource evidence remains unresolved and Windows native-lock lifecycle is not runtime-qualified.
Authority: product resource objectives are in [`PRODUCT.md`](PRODUCT.md); measurement and verification rules are in [`ENGINEERING.md`](ENGINEERING.md); source ownership and read/write paths are in [`ARCHITECTURE.md`](ARCHITECTURE.md). Raw logs, scripts, manifests and per-run analysis remain in their receipts and are linked below.

## 1. Executive status

- The native write-side has **converged at the evidence-backed component level** for the accepted 0121–0125 and queue-accounting changes.
- **Global end-to-end performance qualification remains unqualified.** Stage 3.1 added cold page-cache retrieval and repeated lifecycle evidence but did not resolve whether the observed candidate wall-time slowdown is host/I/O contamination or a candidate-specific regression. No global 80%-of-avoidable-work result or global cost floor is claimed.
- The candidate stack is **not production-qualified** by these component receipts. A passing engine suite and lifecycle canaries do not replace a matched, representative full-workload qualification.
- Component savings and tradeoffs are reported separately. Do not add nested profiler spans, extrapolate one pair to a stable whole-operation speedup, or describe reduced capacity/reservation as a latency win.

This document does not reopen the optimization campaign. A later measurement should answer a concrete decision, use an exact candidate/runtime identity and preserve contamination as evidence; host PSI is telemetry, not an execution gate, unless the owner explicitly authorizes a preregistered gate.

## 2. Performance model and cost centers

The indexing/write critical path contains distinct, sometimes overlapping work:

```text
workspace scan/diff -> extraction/structure -> model embedding (when selected)
  -> bounded commit preparation/queue -> native segment/IDMap writes
  -> commit/finalize -> FTS/vector build or seal -> maintenance/optimize
  -> storage verification, close and trust-record publication
```

Read/query work has a different path: workspace/read-view admission -> lexical/FTS and/or vector search -> filtering/fusion/ranking -> context ordering or verified source-evidence assembly. Context ordering is not globally byte/token bounded in the current API. The core has no answer-generation operation. Direct `--rg` bypasses the index, model runtime and daemon.

| Cost center | What can dominate | Evidence/interpretation |
|---|---|---|
| Scan and freshness | Tree traversal, diff and refresh policy; default refresh is not equivalent to `refresh=off`. | The 2026-12-20 historical E2E measured both paths; its query refresh overhead was about 1.06 s/query on that HNSW workload. This is not a current Flat-default SLA. |
| Extraction and model | Language-specific parsing, embedding work, model cold/warm startup and persistent compute threads. | Keep the production-default model (`local/potion-code-16m-v2`) as the primary workload unless the owner explicitly approves another model. Do not substitute a backend and call it production behavior. |
| Native vector build/search | New collections use Flat; HNSW remains a supported persisted/optional backend. | The 2026-12-20 Flat-vs-HNSW study found Flat competitive at 287,823 entities on its measured workload, but larger-scale crossover, memory lifecycle and recovery were not thereby qualified. |
| IDMap and RocksDB | Fresh-ID preflight, pending overlay, batched writes, WAL/CF flush and commit. | 0123/0124 eliminate avoidable work only for proven-empty fresh state and reuse the pending lookup buffer; existing/reopened DB paths keep conservative reads. 0125 removes a duplicate default-CF flush invocation without proving fewer physical writes. |
| Commit/finalize and FTS | Queued file commits, IDMap/entity/file finalization, segment sealing, FTS build and rollover. | 0145 profiles overlapping spans. `collection_optimize` 2.150 s, `segment_finalize/ensure_sealed` 1.630 s and `collection_flush` 0.749 s must not be summed as exclusive work. FTS construction/rollover contains required work. |
| Storage close and trust | File/directory/storage verification, native close, post-drop fingerprinting and atomic trust-record publication. | The Rust `storage_close` boundary measured 77–227 ms; native Collection flush within it summed to 0.097–0.222 ms, and the traced native `CollectionImpl::close_internal` total was 7.244 ms across six calls. A separate 0125 follow-up showed candidate `storage_close` shorter in 3/4 pairs (median −31.1 ms), while native flush spans were slower in 2/4. The residual allocation and candidate effect are not causally attributed to a redundant substep. Preserve verification/trust behavior absent evidence and a contract review. |
| Memory and persistent data | Model/runtime residency, Flat index buffers, daemon caches and retained allocator/RSS/PSS; index/segment growth. | 0122 observed about +6–24 MiB PSS across its no-gate ABBA arms. Exercised 0147 index file counts were stable by arm; this does not establish long-running production memory or maintenance behavior. |

A process `write_bytes` versus traced `wchar` difference of about 12.6 MB in the native profile remains unattributed. mmap, page-cache or kernel accounting may contribute; it is not evidence of redundant application writes.

## 3. Source-confirmed work changes and measurement limits

The 2026-12-27 architecture reconciliation removed work with a direct source-level cause but did not run a performance benchmark:

- Discovery trace rows are now built lazily. Without `ZVEC_DISCOVERY_TRACE_FILE`, the row-building closures are not invoked. With tracing enabled, rows are built after the trace file opens. No latency, allocation or CPU delta has been measured for this change.
- Production indexed search now has one entity-level fusion/ranking/selection route. The `ZVEC_RAG_*` environment overrides for fragment flow, alternate rankers and context selectors were removed. The supported default ranking and recall policy did not change by this removal. Historical RAG experiments remain in their receipts.
- Adaptive recall now returns the route plan's RRF normalization to ranking instead of rebuilding route/filter objects after recall. This removes a second route-plan construction per non-empty query; no CPU/latency delta has been measured. Repeated top-k calls and candidate dedup remain unchanged.
- Ranking uses `fetch_rank_rows` with the serialized entity `payload` field and decodes a compact rank view before top-K hydration. `rank_payload_bytes_returned` counts serialized payload bytes returned by the storage API; it is not a measure of physical disk reads, FFI cost or bytes later retained by Rust. No rank storage projection was adopted.
- Verified evidence acquisition is capped at 256 requests, 64 source files and a 64 MiB source-byte budget, in addition to output item/content-byte limits. These caps bound work; no throughput or memory delta has been measured.

Tests and native linkage for these changes remain subject to the exact SDK availability recorded in the active task report. Source inspection or added tests do not qualify performance or production readiness.

## 4. Evidence ledger

| Change / question | Observed result | Decision and limit | Primary evidence |
|---|---|---|---|
| **0121 — FlatStreamer reservation 4 MiB → 256 KiB** | Reduced logical capacity growth. | Retain for capacity/resource behavior only; stable latency improvement was not demonstrated. | [`STATE.md`](.research/bottleneck-core-optimization/STATE.md), campaign finding and native receipts. |
| **0122 — preserve an unselected writer during targeted optimize** | Identified seal span fell from 127–360 ms to 1.2–1.5 μs. The 0146 no-gate ABBA reduced the target `index_optimize_files` span in all four pairs by 52.8–107.9 ms; observed candidate PSS was about 6–24 MiB higher. The 0147 cumulative pair16 was −101.5 ms / −2.16% over summed replies, but only one low-I/O pair; its reversed pair was contaminated by I/O pressure and an unrelated high-CPU process. | Retain as a narrow work-elimination change. Do not call it a stable whole-indexing latency win or a global cost floor. | [0122 evaluation](.research/bottleneck-core-optimization/receipts/0133-targeted-writer-0122-evaluation-20261226/performance/README.md), [0146](.research/bottleneck-core-optimization/receipts/0146-0122-no-gate-abba-20261226/README.md), [0147](.research/bottleneck-core-optimization/receipts/0147-current-stack-abba-20261226/README.md), [0148 convergence](.research/bottleneck-core-optimization/receipts/0148-native-write-convergence-20261226/README.md). |
| **0123/0124 — fresh empty-IDMap preflight and pending lookup buffer** | Fresh-stage preflight estimate: 79.114 ms → 30.891 ms → 28.450 ms over 412 calls / 90,340 rows. About 50.664 ms removed (64.04% of baseline); 28.450 ms pending-overlay work remains necessary for duplicate semantics. | Retain. The 80%-of-avoidable target is met for this component estimate, not for total indexing. Existing/reopened DB lookups remain conservative. Exact-SDK suite and fresh/reopen/restart canaries passed; long-run maintenance debt is not established. | [0139](.research/bottleneck-core-optimization/receipts/0139-idmap-empty-db-preflight-20261226/README.md), [0140](.research/bottleneck-core-optimization/receipts/0140-idmap-preflight-component-pair-20261226/README.md), [0141](.research/bottleneck-core-optimization/receipts/0141-idmap-lookup-buffer-20261226/README.md), [0148](.research/bottleneck-core-optimization/receipts/0148-native-write-convergence-20261226/README.md). |
| **0125 — skip duplicate default-CF flush** | Source confirms one duplicate default-CF flush invocation is removed; explicit flushes for requested column families remain. A follow-up set showed `storage_close` shorter in 3/4 pairs (median candidate-minus-baseline −31.1 ms), but native flush spans were slower in 2/4 and attribution is unresolved. | Retain the source-proven redundant call removal; no robust independent E2E latency or physical-write reduction is claimed. Preserve close/error/durability semantics. | [0143 receipt](.research/bottleneck-core-optimization/receipts/0143-rocksdb-default-flush-20261226/README.md), [source audit](.research/bottleneck-core-optimization/receipts/0143-rocksdb-default-flush-20261226/source-audit.md), [0144 close diagnostic](.research/bottleneck-core-optimization/receipts/0144-idmap-close-flush-diagnostic-20261226/README.md). |
| **0142 — queued commit accounting** | Removed duplicate release-only accounting traversals. | Retain the bounded redundant-work removal; no whole-operation latency or physical-write saving is claimed. | [0142 receipt](.research/bottleneck-core-optimization/receipts/0142-queue-accounting-scan-20261226/README.md), [0148](.research/bottleneck-core-optimization/receipts/0148-native-write-convergence-20261226/README.md). |
| **Forced/no-op finalization and close-flush suppression** | Profiled no-op/finalize spans were too small or not proven redundant; skipping durability or trust verification would weaken guarantees. | Rejected/deferred. Keep close flush/error handling, low-ROI no-op paths and health/trust verification. | [0145 audit](.research/bottleneck-core-optimization/receipts/0145-forced-finalize-no-op-audit-20261226/README.md), [0144](.research/bottleneck-core-optimization/receipts/0144-idmap-close-flush-diagnostic-20261226/README.md), [0148](.research/bottleneck-core-optimization/receipts/0148-native-write-convergence-20261226/README.md). |

### Read-side campaign evidence map

The retained query-side probes below are mechanism-specific evidence, not global performance qualification. No measurements were repeated for this audit.

| Probe | Evidence and decision | Limit |
|---|---|---|
| 0116 — late scalar fetch | Moving selected scalar-row materialization after global top-k reduced that materialization by about 11× with exact result parity. | Single cache-off runs had p50 281.848 ms before and 280.933 ms after, with no measurable median change; they were not a paired comparison. This is a component/correctness result, not a latency claim. See [`findings/0116-late-vector-fetch-20261225.md`](.research/bottleneck-core-optimization/findings/0116-late-vector-fetch-20261225.md). |
| 0117 — recall depth | Depths 50/100/150 changed the canonical query's exact first result versus depth 200; retain the established depth. | No recall-depth reduction is accepted as a performance optimization. See the read-side sequence in [`STATE.md`](.research/bottleneck-core-optimization/STATE.md). |
| 0118 — result materialization | Unique-owner result handling preserved the full serialized result hash across 35/35 positive queries. | There was no matched timing control, so this is output-parity evidence only. See [`STATE.md`](.research/bottleneck-core-optimization/STATE.md). |
| 0119 — FlatStreamer context rebind | The live Flat path recorded 756 resets over 780 searches; the reset span was 0.565 ms total (including trace work) versus 5.258 s of nested search spans. | The reset span is an upper bound and nested totals are not wall time; context-ownership changes were rejected as low ROI. See [`findings/0119-flat-streamer-context-rebind-20261225.md`](.research/bottleneck-core-optimization/findings/0119-flat-streamer-context-rebind-20261225.md). |
| Cold query/IPC attribution | Route traces identify 20 Proxima sub-indexes mapped to 11 native segments. | Cold IPC/physical-read attribution and uninstrumented full-query qualification remain open; do not infer physical I/O from mmap lengths or expand caches from these traces. See [`cold-query-read-amplification-20261224.md`](.research/bottleneck-core-optimization/findings/cold-query-read-amplification-20261224.md). |

## 5. End-to-end and qualification context

The clean HIS_EMR run after the JS/TS code-outline correctness fix is recorded in [`docs/code-outline-fix-e2e-baseline-20261220.md`](docs/code-outline-fix-e2e-baseline-20261220.md). It indexed 13,911/13,911 eligible files and 287,823 entities on a single shared-host run with the then-pinned HNSW profile: 61.45 s wall, 681.77 s process CPU, 1,830,880 kB max RSS and a 1,861,553,997-byte index footprint. It is valuable correctness/attribution evidence, but it predates the current Flat default and native writer candidate stack; it is not the missing matched global qualification. The run's query refresh comparison and detailed CPU attribution are in the linked historical report; neither is a current SLA.

The 0147 cumulative workload used 4,307 files. Pair16 summed reply wall was 4,703.4 ms baseline versus 4,601.9 ms candidate; pair17 was not usable for causal attribution due to host I/O pressure and an unrelated process. The only supported conclusion is a single-pair point estimate plus the directly measured component savings. The exact candidate-SDK serial `zg-engine` suite passed 914 tests, with 0 failures and 33 ignored; that does not qualify the full workspace, package, all models/platforms, long-running memory, or global performance.


### Stage 3 global qualification — 2026-12-27

The final Linux candidate was measured against a release CLI built from the exact Stage 2 source checkpoint and the 0125 native SDK. The final candidate used current HEAD `f20d7b55` and SDK 0126. Both arms used Potion Code 16M v2 / Model2Vec / CPU, default Flat, and fresh deterministic generated 4,307-file workspaces. Full indexing, add/modify/delete/rename, restart/reopen, first and repeated retrieval, PSS, CPU, I/O, and index inventory were recorded. See the [Stage 3 qualification report](docs/audits/stage-3-core-qualification-20261227.md) for exact hashes and the matrix.

Two ABBA pairs did not yield a stable global comparison. Pair 20 candidate-minus-baseline totals were +6.9%; pair 21 was +37.2%, with a large order-sensitive incremental swing. Host I/O PSI rose during the later arms. Single-dimension Rust/SDK stage isolations also changed direction with run order. They do not establish a causal candidate regression or speedup. The large observed slowdown remains a qualification limitation; global performance is **not qualified**.

Final index inventories were 310 files and 136,355,612–614 bytes. Reopen queries returned fresh results and the lifecycle canaries passed. PSS after repeated incremental operations changed direction between matched pairs. The earlier 0122 no-gate evidence still shows its observed +6–24 MiB PSS tradeoff; Stage 3 did not establish a stable additional PSS effect or long-duration retention behavior. No latency target, global cost floor, or 80%-of-avoidable-work result is claimed.

### Stage 3.1 final qualification closure — 2026-12-27

The [Stage 3.1 qualification addendum](docs/audits/stage-3.1-final-qualification-20261227.md) uses the same exact candidate CLI/SDK and baseline identities as Stage 3; no implementation or dependency changed. Its raw receipts are hashed by the [Stage 3.1 manifest](docs/audits/stage-3.1-final-qualification-20261227.sha256).

A direct Linux cold page-cache query reached 0% residency by mincore in all four arms, incurred 722 major faults, found the expected indexed path, and left each index hash unchanged. First-query times were 366.9/322.7 ms for pair 20 baseline/candidate and 315.8/348.0 ms for pair 21 baseline/candidate. The direction flips; these single process-start-inclusive observations do not establish a latency effect. Separate MCP reopen canaries reported fresh results. Device/controller caches were not controlled.

The repeated lifecycle extension applied eight additional add/modify/delete/rename cycles per Pair 23 arm in one process after reopening the persisted index. Candidate reply wall time was 29.167 s versus 19.686 s baseline (+48.2%), while process CPU was 14.24 versus 13.81 s and process write bytes were 699.6 versus 701.6 MB. Candidate operations ran with higher I/O PSI (4.44–5.98% avg10 versus baseline 0.37–3.86%). This leaves performance unresolved: host/I/O wait is plausible, but a candidate-specific incremental regression is not ruled out.

At each cycle end, both arms retained 15 file descriptors; total threads stayed within 107–110 baseline and 107–112 candidate. Candidate PSS did not grow monotonically and ended below the baseline sample. Both indexes reached 598 files, 165,699,512 bytes, 283 SST files, 26 log/WAL files, and two fragment segment directories. This is repeated-operation evidence across a 12-cycle persisted synthetic history, with cycles 5–12 in one daemon process; it is not a long-duration service or maintenance-debt qualification.

One further ABBA was run at the owner request after the pre-run I/O PSI avg10 snapshot fell to 0.66%; it rose to 4.76% by run end. Initial indexing candidate deltas were −2.1% and +36.0% across the two pairs (mean +18.2%). Incremental add/modify/delete/rename reply sums were −42.4% and −47.3% candidate-minus-baseline (mean −44.5%). Thus the earlier +48.2% extension slowdown did not recur for incremental replies, but full indexing remains mixed and pressure rose during this run. It is evidence of host-sensitive timing, not a stable global speedup.

This ABBA also measured candidate PSS 6.3–14.3 MiB above baseline in pair 20 and 21.7–34.6 MiB above in pair 21 at incremental response boundaries, predominantly anonymous PSS. Final reopen deltas were +10.1 and +22.4 MiB. Keep that retained-memory trade-off visible; the earlier repeated soak showed a different endpoint ordering. The global gate remains open.
The owner confirmed no other heavy workload was running during the latest ABBA; two other agents were research-only. A scoped-settlement ABBA followed the continuous run. It fsynced only benchmark-owned source/index files between index operations, outside the measured product reply. Initial-index candidate deltas moved from continuous −2.1%/+36.0% to settled −1.2%/+0.7%; the later pair was faster for both artifacts as the run progressed. This supports benchmark-induced sequential state/carry-over over a stable candidate-specific initial-index regression. I/O PSI still rose from 1.69% to 5.90% during the settled run, and the experiment did not separate delayed writeback from cache/runtime warm-up.

Incremental replies in settled mode remained mixed (+29.1% and −17.0% candidate deltas). Scoped post-response fsync time was higher for candidate by 0.47 s and 0.15 s in the two pairs, but per-operation combined reply-plus-fsync results changed direction and candidate process write bytes were not higher. Treat this as an unresolved possible cost-displacement signal; it is not causal evidence for an optimization. PSS signs also changed across arms. The owner accepted the development baseline for local merge; release qualification remains **NOT READY**.
The owner accepts this candidate as the development baseline for local integration. The Windows native-cache lock gap remains open, and the release qualification verdict remains NOT READY; see the [release qualification backlog](docs/release/CORE-QUALIFICATION-BACKLOG.md).


## 6. Tradeoffs, non-claims and future evidence

- **No universal SLA:** Product resource-efficiency objectives are not throughput/latency promises. A future claim must name workload, source manifest, model/index type, exact binaries and loaded native libraries, configuration, host/toolchain, run order, raw observations and uncertainty.
- **Component versus total:** An 80% target applies to the measured avoidable portion only when that portion is identified. Never convert it into 80% of total work without evidence that the remainder is avoidable.
- **Nested measurements:** Parent/child spans are not additive. State whether a number is wall time, thread CPU, process CPU, queue wait, or summed operation replies.
- **Memory/disk:** PSS/RSS, retained allocator memory, index file count/bytes, segment count, WAL, cleanup and maintenance debt are distinct. A short test does not qualify a long-running service.
- **Contamination:** Record concurrent jobs, load and CPU/I/O/memory PSI as telemetry. Label a run unusable for a causal claim when appropriate, but do not passively wait for a quiet window or install an execution gate unless explicitly authorized.
- **Artifact identity:** Verify candidate executable and native SDK hashes plus the actual mapped `libzvec_c_api.so` path/hash at runtime. A successful compile or stale `LD_LIBRARY_PATH` is not candidate evidence.
- **No new campaign is implied:** The component campaign is closed at its current ROI/evidence boundary. The remaining global qualification gap is recorded, not a reason to loop on the same benchmark or claim a cost floor.

Primary navigation: campaign [`STATE.md`](.research/bottleneck-core-optimization/STATE.md), synthesis [`native-write-path-campaign-20261225.md`](.research/bottleneck-core-optimization/findings/native-write-path-campaign-20261225.md), latest convergence receipt [0148](.research/bottleneck-core-optimization/receipts/0148-native-write-convergence-20261226/README.md). Earlier reports under `docs/` remain dated project knowledge, not current universal guarantees.
