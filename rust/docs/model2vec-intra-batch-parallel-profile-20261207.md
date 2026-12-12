# Model2Vec intra-batch parallelism — Ricons profile (2026-12-07)

**Status: DONE as an exploratory full-scale measurement; not a performance qualification.** The requested intra-batch implementation remains in place. A clean, full Ricons candidate run completed successfully at embedding concurrency 2. No runtime implementation or concurrency default was changed.

## Implementation and correctness

`rust/crates/zg-engine/src/models/backends/model2vec/model.rs` now processes a batch's inputs with indexed Rayon parallel iteration on the existing compute pool. Each input still uses the same tokenization, lookup, mean-pooling, f64 accumulation, and normalization operations; indexed collection preserves input order. A regression test verifies that multiple inputs run concurrently while result order and truncation indexes remain correct.

Verification on the final production source:

- Model2Vec unit tests: **9 passed, 0 failed, 1 ignored**.
- Pinned TypeScript model oracle: **1 passed** (bit-for-bit output match).
- `cargo fmt --all -- --check`: pass.
- `git diff --check`: pass.

## Full-scale comparison

Both runs rebuilt the frozen Ricons corpus at **embedding concurrency 2**. The candidate used the same pinned potion-code-16M-v2 model and native runtime; model-compute thread override was unset. The candidate used a separate clean COW root. After the run, source-only inventories (excluding `.zvec-grep/**` and `.git/**`) were compared: **29,393 files, 335,873,475 bytes; no missing, extra, or changed paths/content**. Each run produced 16,848 indexed files and 641,709 entities, with zero failures.

| Measure | Serial Model2Vec baseline | Intra-batch parallel candidate | Change |
|---|---:|---:|---:|
| External wall | 25:25.08 | 18:39.91 | **−26.6%** (6:45.17 saved) |
| Process user + system CPU | 3,023.44 s | 3,032.91 s | +0.3% |
| Average cores used | 1.98 | 2.71 | — |
| Peak RSS | 3,123,384 KiB | 3,234,964 KiB | +3.6% |
| `index_embedding` cumulative time | 2,267.87 s | 1,207.30 s | **−46.8%** |
| `index_prepare` | 372.06 s | 320.17 s | −13.9% |
| `index_commit` | 497.94 s | 469.59 s | −5.7% |
| `index_optimize` | 37.17 s | 100.34 s | +170.0% |
| manifest readback | 119.75 s | 108.15 s | −9.7% |
| manifest publish | 69.00 s | 60.94 s | −11.7% |

Stage timings can overlap and must not be added to derive wall time. These observations are consistent with intra-batch work using more CPU and reducing the embedding stage; they do not establish a general 26.6% speedup. This is one candidate run compared across different times, not a replicated controlled A/B.

Host conditions changed during the candidate: before it, available RAM was 7.7 GiB, CPU/memory PSI avg10 was 0, and I/O PSI `some/full` avg10 was 0.83/0.39. At the after snapshot, available RAM was 5.7 GiB, CPU PSI was 4.63, memory PSI `some/full` was 1.74/1.72, and I/O PSI `some/full` was 3.60/3.30; host swap use also rose. The profile process snapshot showed `VmSwap=264,776 KiB`, while `/usr/bin/time` reported `Swaps: 0`; neither the host-wide pressure nor swap growth can be attributed solely to the profile. `index_optimize` also varied substantially. Treat the measured improvement as strong directional evidence, not qualification.

The run did not test a higher `embedding_concurrency`; **the default remains 2**.

## Async continuation probe

A temporary test-only probe called the unchanged `ModelComputeRuntime::run` directly. With 64 sequential empty jobs, finish-to-resume latency was p95 **9 µs**, max **67 µs**. With 64 concurrent jobs doing 250 µs of CPU work each, it was p95 **868 µs**, max **879 µs**. The test-only probe was removed; no runtime behavior change remains.

The earlier indexing probe reported 2.528 s summed from worker-finish timestamp to the point after the awaited call resumed across 10 calls (max 1.863 s). That measurement is **not** pure Tokio wakeup latency: source review shows `index_candidates_inner` stores embedding futures in `FuturesUnordered` (`pipeline.rs:851`), awaits `prepare_candidate(...).await` inline (`:895`), and polls the embedding futures at explicit `running.next().await` points (`:997`, `:1007`). Applying outcomes/commits is also inline. The parent can therefore leave a child embedding future unpolled after its Rayon worker finishes.

A small controlled test-only probe reproduced that mechanism: direct worker-finish→resume was 25 µs; after the parent stopped polling its `FuturesUnordered` child for 30 ms, the already-finished child was observed 30,382 µs later. The temporary test code was removed. This confirms the metric can reflect parent poll cadence rather than runtime wakeup latency; it does **not** prove the entire 2.528 s production delay came from this mechanism. Host I/O and inline prepare/apply work may also contribute. **No runtime change was made.** Any fix would be a separate pipeline scheduling change and should first be tested end-to-end.

## Reproducibility and artifacts

- Worktree: `/home/masis/src/zvec-grep-batched-readback-20261206`, branch `experiment/batched-readback-20261206`, base HEAD `3fd2ae8c42e5e7053456e4214efd1a02afe714a3`.
- Full candidate profile and raw receipts: `/home/masis/.cache/zvec-grep/batched-readback-20261206/full-scale-intra-batch-parallel-v1/`.
- Machine-readable comparison: `/home/masis/.cache/zvec-grep/batched-readback-20261206/model2vec-parallel-full-scale-comparison-v1.json`.
- Async probe evidence: `/home/masis/.cache/zvec-grep/batched-readback-20261206/async-continuation-probe-v1.json`.
- Incremental A/B: `/home/masis/.cache/zvec-grep/batched-readback-20261206/model2vec-parallel-ab-v1.json`.
- Model2Vec production changes and tests are uncommitted. Existing batched-readback changes in the worktree were preserved.
- The separate batched readback/reuse report remains `rust/docs/batched-readback-experiment-20261206.md`; its conclusions are unchanged.
