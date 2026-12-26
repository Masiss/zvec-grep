# Receipt 0134 — targeted-writer phase profile and large-workload attempts

Date: 2026-12-26. This receipt adds native per-operation phase evidence for patch 0122 and records three uninstrumented large-workload A/B attempts. **The phase-level work-elimination is isolated; no production end-to-end A/B is qualified.** The 128-file corpus is diagnostic, not a production-size workload, and the large-run latency values are not acceptance results.

## Identity and workload

- Small diagnostic corpus: 128 files, 312,816 source bytes, manifest SHA-256 `224fd253a98773fdccb2c8ae6e877c84c68256fd692005ac3dac23112df63456`.
- Small-profile order: baseline → candidate, then candidate → baseline. Baseline SDK SHA-256 `04a7acd3be27d5c6b53d6f7feb41ede644e914a24960a4dedd95d131cc8baf5b`; 0122 candidate SDK SHA-256 `437fe3b532d680921c87e3dc84d7d382d61df9143bd653cb53db45590e9195b7`. Each run records `/proc/<pid>/maps` evidence for the actually loaded library.
- Large uninstrumented lifecycle: 4,300-file workload with six-file add/modify/delete phases, production Model2Vec/Potion CPU setup. Baseline SDK SHA-256 `c5f6d8ee2c129d1281b27f31b55974c2d6a0f80f9d6d46707f80928d6f95467f`; candidate SDK SHA-256 `950f21ce721b45fc9ff8a9e3823116777018d6755edf98aa44230c9af58c3cc6`. All six runs have exact loaded-library maps, model source/copy manifests, operation manifests, host snapshots, process I/O/RSS/PSS snapshots, and post-reopen query canaries.
- Host context for the four small runs: CPU PSI `avg10=0.00%`; I/O PSI `avg10=0.78–1.71%`; memory PSI `avg10=0.00%`; `MemAvailable` 6.7–7.2 GiB. A long-lived background `zg` server used about 106% CPU and the per-run test server about 18–24%; no competing compiler was in the top-process snapshots. This is not an idle host, so treat wall ratios as descriptive. The absence of `writer_seal` and the 1–2 μs no-op candidate span are the robust component evidence.
- Instrumented spans are nested. The tables below compare the explicit outer `collection_optimize_diag:total` span and its named children; do not sum nested timers.

## Matched small native phase profile

Times are wall milliseconds from the native profile, with each pair counterbalanced. `writer_seal` is baseline phase-1 work; the candidate takes `writer_flush_for_preserve` instead. The candidate's flush span was 0.001–0.002 ms because Rust maintenance had already flushed the dirty fragment collection before targeted optimize.

| Operation / pair | Baseline total | Candidate total | Baseline writer seal | Candidate preserve flush | Baseline selected phase-2 execute | Candidate phase-2 execute |
|---|---:|---:|---:|---:|---:|---:|
| modify / AB | 243.703 | 115.469 | 110.669 | 0.001 | 131.794 | 114.795 |
| modify / BA | 214.067 | 161.306 | 92.392 | 0.001 | 120.688 | 160.003 |
| delete / AB | 248.504 | 111.905 | 105.493 | 0.002 | 141.857 | 110.757 |
| delete / BA | 210.422 | 115.598 | 98.488 | 0.002 | 110.934 | 114.398 |
| **modify mean** | **228.885** | **138.388** | **101.531** | **0.001** | **126.241** | **137.399** |
| **delete mean** | **229.463** | **113.752** | **101.991** | **0.002** | **126.396** | **112.578** |

The writer-seal phase is eliminated (>99.97% reduction of that measured phase). Whole native targeted-optimize time falls 39.5% for modify and 50.4% for delete in these two instrumented pairs. The residual 111–160 ms `phase2_execute` is selected persisted-segment compaction, needed to materialize tombstone removal and rebuilt indexes; phase-2 planning was 0.012–0.038 ms and manifest publication 0.114–0.389 ms. The causal code-path result is removal of the avoidable unselected-writer seal. The observed total-span ratios are descriptive under this host state, not a claim that 0122 reduces production mutation latency by those percentages or that all native write work is removable.

Instrumented application mutation-to-MCP-reply means were 590.9 ms baseline / 614.6 ms candidate for modify and 430.7 / 398.0 ms for delete. These values are not production latency evidence (diagnostic SDK and only two pairs); they show that this small corpus does not establish an end-to-end win. The direct native phase is the causal result.

### Flush, lock, and dirty-state interpretation

Rust `run_maintenance()` flushes dirty fragments and scalar collections before executing its planned action (`crates/zg-engine/src/storage/store/finalize.rs:213–234`). At the later native targeted optimize, the unselected active writer is already clean. `SegmentImpl::flush_impl()` returns immediately when both `has_unflushed_changes_` and WAL-record state are clear (`native source: src/db/index/segment/segment.cc:3813–3815`). Thus `writer_flush_for_preserve` is a no-op, not a second data flush; this avoids the seal without moving work into a later flush. The normal dirty collection flush remains in both paths. Its profiled `flush_unsafe` spans were 70.9–91.9 ms for modify and 24.9–28.0 ms for delete; actual maintenance/schema/write lock waits were 4–23 μs in these runs. The large `index_flush_fragments`/`index_flush_scalars` spans are separate dirty-store work; the uninstrumented large A/B is not qualified to attribute their variance.

**Correction to the 0130/0133 interpretation:** the profile counter named `segment_lock_wait` is not an isolated mutex-wait timer. In `SegmentImpl::upsert_prechecked_owned_batch()` its timer starts before `ensure_scalar_indexers_loaded()`, `ensure_fts_indexers_loaded()`, and `ensure_doc_ids_loaded()`, then ends after acquiring `seg_mtx_` (`segment.cc:1609–1618`). The reported 0.189 s / 563 calls therefore combines lazy loading plus acquisition; exclude it from lock-contention claims. The separate 0.163 ms / 412-call `collection_lock_wait` remains an actual, small wait measurement. Do not launch an ownership/lock optimization from the mislabeled aggregate.

## Large uninstrumented A/B attempts — not qualified

The older 0131 instrumented 4,300-file spans are also excluded as quantitative evidence: their own host snapshots show concurrent `resource_boundary` and `large_components` jobs near 100% CPU, a `qmd.js embed` job, the native server, and load averages above 6. They can illustrate the code path, but not a qualified large-workload timing. The 0134 uninstrumented timing spread was likewise too large to support an end-to-end claim. Values are `index_optimize_files` / mutation-to-MCP-reply, in ms:

| Pair and order | Modify baseline → candidate | Delete baseline → candidate | Qualification |
|---|---:|---:|---|
| 6, baseline → candidate | 201.5 / 1568.1 → 344.5 / 1716.4 | 197.0 / 612.7 → 416.6 / 1554.4 | No CPU PSI or visible competing build in snapshots, but candidate intermediate stages varied sharply (`index_optimize` 651 ms vs baseline 283 ms on modify); unexplained run variance invalidates the pair. |
| 7, candidate → baseline | 241.9 / 1601.4 → 112.2 / 1586.3 | 304.3 / 1586.2 → 130.5 / 1561.0 | Baseline overlapped `qmd.js embed` at 69.5% CPU / 739 MB RSS; available memory fell from 7.2 GB to 3.2 GB. Invalid. |
| 8, candidate → baseline | 881.9 / 2202.3 → 117.4 / 785.5 | 2655.1 / 3574.0 → 120.2 / 644.5 | Both overlapped an unrelated `target/debug/examples/grammar_codegen --help` process at 94.5% CPU, launched by a concurrent `cargo run` in the other worktree. Invalid; process was left untouched. |

Do not average these pairs or claim the large-workload latency gates passed. Pair 6 is not a valid causal result despite quiet host PSI; pairs 7–8 have explicit competing workloads. A clean production A/B window is still required for a total-latency claim.

Across all six large runs, the same source manifests and model payloads were used; the expected add/modified-new/modified-old/deleted text-presence canaries all passed after reopen. Baseline and candidate had identical fragment-group file counts and bytes: 82 → 90 files (85,846,436 → 87,205,285 bytes) after modify, then 90 → 92 files (87,205,285 → 87,205,780 bytes) after delete. Net growth was identical within each phase: +1,555,239 bytes for modify and +128,821 bytes for delete. Total inventory differed by one manifest byte because the recorded candidate scratch-root string is one character longer; run-specific UUID/timestamps also differ. This is not segment accumulation or a disk-growth penalty. PSS varied across runs (roughly 202–329 MB), swap stayed zero, and no candidate memory trend is established.

`wchar` remained approximately 2.39 MB for modify and 1.97 MB for delete while `write_bytes` varied materially (about 17–27 MB). This confirms that process `write_bytes` is not user payload or device bytes. Existing 0130 path-annotated write syscalls account for 5.37 MB, final index net growth is 5.17 MB, and the process counter was about 18 MB; `mmap` dirty-page writeback and kernel/filesystem metadata are outside the write/pwrite payload accounting. The 204 `fsync`/`fdatasync` calls totaling 148.5 ms span index stores and are not shown to be redundant; no durability batching change is justified from this trace.

## Decision / next gate

- Keep 0122: it removes the measured, out-of-scope active-writer seal while preserving the writer under the explicit safe predicate. The tested lifecycle shows no extra segment count or persisted fragment bytes, no query/correctness regression, and WAL/reopen/crash-recovery coverage is in the 0132/0133 receipts.
- Keep 0121 separately for its proven 3,932,160-byte FlatStreamer capacity reduction per six-file add/modify; no stable latency gain is claimed.
- Cost-floor estimate uses the mission formula on the identified avoidable component: `Achievable floor = baseline total − measured baseline writer_seal`, holding all other baseline phases fixed. For wall time, modify baseline/floor/80% target/candidate mean = 228.885/127.354/147.661/138.388 ms; delete = 229.463/127.473/147.871/113.752 ms. For thread CPU, modify = 117.450/60.339/71.762/66.009 ms; delete = 116.785/59.167/70.690/54.172 ms. Mean candidate values clear the flexible target; one modify BA pair is above it, so this is supportive component evidence, not a stable hard gate. The delete candidate saves >100% of baseline seal time only because selected-compaction time also varied; do not attribute that extra to 0122. This floor covers targeted optimize only, not the global write path.
- Remaining measured work is dirty-store flush and selected tombstone compaction. No evidence supports deferring it, skipping durability, or reducing its materialized output. No additional low-risk native patch is justified by this receipt.
- Do not run another large performance pair while the concurrent `code-outline` grammar build is active. Resume only when its resource window is clear; preserve this receipt and the production SDKs.
