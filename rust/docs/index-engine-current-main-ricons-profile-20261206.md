# Current-main Ricons indexing profile (2026-12-06)

## Scope and status

This is an exploratory cold rebuild of the frozen G2 Ricons source on local
`main` at `3fd2ae8c42e5e7053456e4214efd1a02afe714a3`, after merging the cap,
lease-contention and verify-trust fixes. Both `embedding_concurrency=1` and
the model's configured default (`2`) completed. This remains **exploratory,
not a production qualification or clean/repeated A/B**: the 1-arm overlapped
external CPU-heavy work, and the 2-arm ended with elevated host CPU/I/O pressure.
No production code was changed by this profile. The temporary profiling example
is archived (with SHA-256) in the external task-artifact directory and has been
removed from the working tree.

Run materials are outside the repo at
`/home/masis/.cache/zvec-grep/engine-profile-ricons-20261206/`:

- frozen original plan: `run-plan.json`
- post-baseline amendment identifying the catalog default: `run-plan-amendment-001.json`
- machine-readable arm comparison: `comparison-summary.json`
- source dataset: `dataset-v2.manifest.json` (29,393 files, 335,873,475 bytes;
  manifest SHA-256 `0c178bc6b8fd5919b4f91839246f21350af2a6b565faac81040410ac15649aad`,
  tree SHA-256 `ccf721db8ee1a45ef3020c70f17cd3b7337f261425fb5ce8f06a8a1a78c8cb00`)
- arm receipts: `concurrency-1/` and `concurrency-2/`; raw profile, GNU time,
  host before/after, command, status, and minute PSS samples are checksummed in
  each arm's `receipts.sha256`
- original `/home/masis/itc/Ricons/.zvec-grep/manifest.json` was not modified;
  its SHA-256 before and after both runs was
  `e1069bdc6c384a73e5b39810de789424c2a4aeced10170435959bafcfad88cf6`.

Both arms used the same binary, native library, model, source/plan manifests,
and source-file hashes (`input-artifacts.sha256` files compare identical); each
produced the same file/entity/skipped cardinalities. The 29,393-file curated
source is not byte-for-byte the older 29,405-file profiling corpus. The
`TimingEntry` counters are aggregate timers, not an exclusive wall-time
decomposition. In particular readback/publish are nested in `index_commit`; do
not sum the stage counters to infer total elapsed time.

## Completed arm: concurrency 1

| Measure | Result |
|---|---:|
| End-to-end wall (`profile.json`) | 2,876.665 s (47:56.7) |
| Pipeline duration | 2,874.216 s |
| GNU time user / system / CPU | 3,363.78 s / 50.70 s / 118% |
| GNU time max RSS | 3,190,488 KiB (about 3.04 GiB) |
| Maximum sampled PSS | 2,572,763 KiB (about 2.45 GiB) |
| Maximum sampled process swap | 1,161,988 KiB (about 1.11 GiB) |
| Files scanned / added; entity rows | 16,848 / 16,848; 641,709 |
| Failures / skipped | 0 / 30 |

Aggregate timings:

| Timing entry | Duration | Count field |
|---|---:|---:|
| `index_prepare` | 444.471 s | 16,848 |
| `index_embedding` | 2,489.787 s | 16,745 |
| `index_commit` | 618.009 s | 16,848 |
| `index_reconcile_manifest_publish` | 79.736 s | 16,848 |
| `index_reconcile_manifest_readback` | 147.783 s | **0** |
| `index_optimize` | 40.546 s | 1 |
| `index_forced_seal_fragments` | 37.762 s | 1 |
| `index_flush_fragments` / `index_flush_scalars` | 1.483 s / 0.350 s | 1 / 1 |

The `index_embedding` timer covers the embedding future's elapsed time, including
scheduler/runtime waits; this profile does not separate tokenizer, vectorization,
and queue wait. The previous detailed profile (`index-engine-pipeline-profile-
audit-20261204.md`, §6.5) measured 339.7 s queue wait in single-file batches,
but that binary included an unmerged Model2Vec ASCII fast path and therefore is
not a pristine-main comparison.

### Concurrency comparison

| Measure | Concurrency 1 | Concurrency 2 (catalog default) | Change 2 vs 1 |
|---|---:|---:|---:|
| End-to-end wall | 2,876.665 s | 1,371.789 s | **−52.3% (2.10× faster)** |
| Pipeline duration | 2,874.216 s | 1,370.209 s | −52.3% |
| GNU-time user + system CPU | 3,414.48 s | 2,668.46 s | −21.8% |
| GNU-time peak RSS | 3,190,488 KiB | 3,625,708 KiB | +13.6% |
| Maximum sampled PSS | 2,572,763 KiB | 2,816,641 KiB | +9.5% |
| Maximum sampled process swap | 1,161,988 KiB | 0 KiB | lower in arm 2 |
| Files / entities / failures | 16,848 / 641,709 / 0 | 16,848 / 641,709 / 0 | identical |

The concurrency-2 run is a strong directional signal that using the model's
existing default materially improves wall time on this corpus. Peak RSS grew
13.6%; this is below the 25% peak-RSS increase threshold the plan specified
when screening a possible concurrency-4 arm, not a con1-vs-con2 acceptance gate.
The concurrency-1 arm is below the configured default; this does **not** justify
a code change to the default, because `entries.rs` already sets it to 2. It does
not qualify a higher concurrency or establish a production SLA. Both arms are
one-shot and resource-confounded (see limitations below).

Aggregate-stage changes 1→2: prepare 444.47→324.37 s, embedding
2,489.79→2,021.70 s, commit 618.01→456.28 s, optimize 40.55→31.17 s,
forced fragment seal 37.76→28.53 s, vector readback 147.78→108.34 s, and
manifest publish 79.74→68.69 s. These are not mutually exclusive shares of
wall time; `index_commit` includes readback and publish. The high-level profile
still does not separate tokenizer/model compute from scheduler wait.

### Interpretation and remaining targets

1. **Embedding path remains the largest measured cold-index stage.** The
   accumulated timer was 2,489.8 s at concurrency 1 and 2,021.7 s at the
   catalog-default concurrency 2; these per-task timers may overlap and include
   scheduler/runtime waits, so they are not wall-time shares. The exact model
   catalog entry `local/potion-code-16m-v2` has `default_concurrency=2`
   (`rust/crates/zg-engine/src/models/catalog/entries.rs`). The apparent
   improvement is directional only: one run per arm and host pressure differed.
   Do not raise the default or claim a production SLA from these runs.

2. **Per-file vector round-trip is still a notable commit subcost.**
   `bind_manifest_to_stored_vectors()` in
   `rust/crates/zg-engine/src/pipelines/indexing/pipeline.rs` calls
   `load_reusable_vectors()` after new rows are committed, fingerprints the
   *stored* vectors, and only then publishes the reuse manifest. The stored
   payload is deliberately read back because cosine/FP16 storage can normalize
   or rotate encoder output; hashing the input vectors instead is not presently
   proven equivalent. In the concurrency-1 run, readback plus publish totals
   227.519 s (36.8% of its 618.009 s `index_commit` timer); in concurrency 2,
   they total 177.029 s (38.8% of its 456.275 s commit timer). These timings are
   nested, not extra wall time. The storage loader batches IDs within a file,
   but the caller performs this per-file. A correctness-preserving candidate is
   to batch exact stored-vector fetches across files within each embedding
   outcome, then publish each file's manifest using verified owner IDs. Another
   option is a native insert API that returns the exact stored payload. Either
   needs parity/failure/crash tests before changing the round-trip.

3. **Readback telemetry is misleading.** The readback duration is accumulated
   for every committed file, but `record_reconcile_timings()` assigns its
   `TimingEntry.count` from `hit_files`; on a cold build this is zero. Add a
   dedicated readback invocation/row count before using that count for
   per-operation analysis. This is an observability defect, separate from the
   storage optimization.

4. **Native maintenance is no longer the dominant cold-path timer here.**
   Optimize was 40.5 s at concurrency 1 and 31.2 s at concurrency 2; forced
   fragment sealing was 37.8 s and 28.5 s respectively. These one-shot cold
   runs are consistent with the earlier GC/maintenance work, but do not replace
   incremental-update/GC-only measurements or prove production latency.

5. **Preparation/commit need finer attribution.** At concurrency 2,
   `index_prepare` was 324.4 s and `index_commit` 456.3 s. Current aggregate
   counters cannot separate extraction, native write, vector readback and
   filesystem publication cleanly; the older detailed profile found extraction
   and native-write pressure but used a non-main binary. A current-main event
   profile should establish those substage shares before proposing another
   extraction or native-write change.

## Measurement limitations / next authorized step

The concurrency-1 run overlapped other local CPU-heavy jobs during parts of the
run; its post-run snapshot showed a Python probe at about 198% CPU and 1.5 GiB
RSS, with host CPU PSI avg10 around 24.7%. The concurrency-2 run began with low
CPU/I/O PSI and 6.4 GiB available memory, but its post-run host snapshot showed
CPU PSI avg10 around 9.62% and I/O PSI avg10 around 0.25. Each arm is a single
run, so the apparent speedup is promising but not an uncontended repeated A/B.
Both runs completed with identical cardinalities; process swap was 0 in arm 2.
The existing Ricons index and source remained untouched.

No implementation change is recommended from this comparison: concurrency 2
is already the catalog default. A concurrency-4 ceiling measurement was not run
because it is not needed to decide whether to change the current default. The
remaining code-level candidate is batching exact stored-vector readback across
files while retaining per-file ownership and stored-payload fingerprints;
prototype it only with focused correctness, crash/recovery and parity tests. A
current-main event-level profile should be collected if separating model compute
from scheduler/queue wait or extraction from commit becomes decision-relevant.
Keep the current model default and readback contract unchanged until repeated
low-pressure measurements or a correctness-tested storage change justify
otherwise.

## Provenance

Code: local `main` `3fd2ae8c42e5e7053456e4214efd1a02afe714a3`; profiling harness
source archived at `/home/masis/.cache/zvec-grep/engine-profile-ricons-20261206/profile_ricons_current.rs`
(SHA-256 in the adjacent `.sha256` file); native pin:
`8f6d600db769dcabf92f7af11a8242453b7ae5bf`. Model: pinned
`local/potion-code-16m-v2` (`e9d2a44ca6a05ac6685f3b23709ea57eb7352d5b`), CPU.
Workspace: per-arm isolated `ZVEC_GREP_HOME`; segment cap 65,536; original
Ricons index excluded. This is one run per arm, not a repeated/qualified
performance result.

See the historical detailed instrumentation and prior candidate measurements
in [`index-engine-pipeline-profile-audit-20261204.md`](index-engine-pipeline-profile-audit-20261204.md).
