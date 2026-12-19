# Native ingest/HNSW handoff — 2026-12-17

## State
- Worktree: `/home/masis/src/zvec-exp-parse` on branch `exp/parse-20261214`
- Base HEAD before delivery commit: `8c45d170cfa10bb1e3d5fbbe7445cb5bbd3b85c7`
- Remote: `origin https://github.com/Masiss/zvec-grep.git` (branch push tracked in delivery report)
- Patch series: `native/patches/0001..0069` (69 patch files), fresh apply from pin `8f6d600db769dcabf92f7af11a8242453b7ae5bf` reproduces `src/` and `tests/` byte-for-byte.
- New patch `0069-hnsw-context-probability-regression-bloom-guard.patch` sha256 `984d2b4e50e835c67c4585e8ffe35ede94f3fdc15ff03dcea8190285617b3b60`:
  - adds `HnswContext::filter_negative_probability()` test getter;
  - fixes bounded retry for distinct Bloom hash offsets (previous unbounded loop hung for `max_doc_cnt < 5`, incl. empty/1-doc graphs);
  - adds regression tests `HnswContextUpdateTest.AppliesUpdatedBloomNegativeProbability` and `BloomFilterInitWithTinyDocCountDoesNotHang`;
  - synchronizes pending `tests/c/c_api_test.c` test-suite changes into the patch series.
- `native/verify.sh` modified earlier to require patched API symbols; included in delivery commit.
- Cached external artifacts (not committed): `/home/masis/.cache/zvec-grep/native-ingest-continuation-20261216/real-e2e-final6-20261217`, `/home/masis/.cache/zvec-grep/native-ingest-continuation-20261216/receipts/`, SDKs, TSan artifacts. Working tree still has pre-existing modified Rust files unrelated to this native delivery commit; preserve them.

## Verification
- Context regression (gtest built with host gtest against rebuilt `libzvec_core.a`): **5/5 tests pass** (3 existing HnswDistCalculator + 2 new HnswContextUpdate tests).
- TSan final6 (`tsan-v11/libzvec_c_api.so` sha256 `88a80a691b2f60be36336dfda8952aa54181c935371504aada66c19edd619f1f`, built from 0069 source):
  - bulk build cases c2048_d64_s7, c4096_d64_s42, c2048_d128_s123: rc=0, **0 ThreadSanitizer warnings** each;
  - concurrent query case q1024_d64_s42 (4 threads × 4 queries on seal-built collection, bulk HNSW): rc=0, **0 warnings**, all queries returned hits.
  - Raw logs: `logs/build-tsan-sdk-v11.log`, `logs/run-tsan-v11-final6.log`, `logs/run-tsan-v11-query.log`.
- Final6 release SDK `recall-oracle/sdk-final6/libzvec_c_api.so` sha256 `bba79b3fffbee7496997e816c8fbb36dbf9c085b95c2613a93ae4d0c4ba951b5`; `native/verify.sh` PASS (static OpenSSL, no `libcrypto.so.1.1` NEEDED).
- C API + fault/publish suite final6: **85/85 fallback**, **85/85 bulk-enabled** (`logs/c-api-final6-modes.log`).
- Rebuilt Rust test binary: `rust-target/release/deps/runtime_starvation-03c148042a2055c2`, sha256 `0a23ebee79a17df1806ca1d99413e96d49c9957eea952842167dee283ff8a987` (built with `ZVEC_LIB_DIR` final6 SDK, cargo release, offline).

## Full-pipeline E2E profiling (final6 SDK + new Rust bin)
- Artifact: `/home/masis/.cache/zvec-grep/native-ingest-continuation-20261216/real-e2e-final6-20261217/`; script `scripts/run-real-e2e-final6-query.sh`.
- Index real HIS_EMR corpus: rc=0; files 13,911 / entities 398,412 / failed 0; pass wall **105.71s**; total process wall 1:45.74, user CPU 1149.16s, sys 10.49s, max RSS 2,045,600 kB.
- Index timings: prepare 68.70s (extract 58.29s; code_parse 36.01s; ast_walk 16.93s; arena_collect 8.41s), embedding 11.86s (407,436 unique inputs / 468,569 requests), streaming 90.45s, commit 92.94s (982 bulk commits), optimize 12.65s, forced seal 11.95s.
- Resource profile: fragment_write summed 71.36s wall across 982 commits; entity_write 8.59s; fragment_prepare 4.20s; entity_encode 2.74s; fragment_owners 1.13s. `bulk_commit_start` shows queue_full bursts; queue-full transitions handled without failed files.
- Native write profile: staging_write_total wall 80.27s / thread CPU 50.32s; staging_prepare 43.62s / 30.30s; fts_prepare 32.10s (tokenize 11.59s, group 10.69s); collection_lock_held 26.16s; staging_dispatch 25.00s; fts_finish 18.91s / 10.72s; fts_finish_merge 10.04s; fts_finish_batch_write 5.75s; forward_batch 6.60s; scalar_batch 4.02s; vector_batch 2.17s; fts_batch 6.65s; rollover 1.87s; idmap_batch 0.45s.
- Query hisemr: rc=0, 4 queries, all hits=10, empty=0; query times 1.23–1.68s (p50 1.277s / p99 1.678s; wake p99 1.31ms).
- Query ricons: rc=0, 1 query, hits=10, query time 7.36s (wake p99 1.26ms).
- Host identity: load before index 0.6–1.0; CPU PSI low initially, memory PSI 0; treat timings as single-run host-shared evidence.

## Remaining / deferred
- HNSW B4/B5/B6 and deeper build batch/cache optimization; B7 parameter tuning intentionally not done (keep M=50, efC=500, FP16/cosine).
- Forward/Arrow deeper materialization/copy removal pending isolated profile.
- Scalar/RocksDB deeper encoding/bitmap/write-amp pending profile.
- FTS deeper spill/merge/final-write profile pending.
- IDMap dedicated fault-injection beyond existing C API coverage.
- Broader collection lock redesign not pursued (no contention evidence).
- No install/release performed; no release artifact deployed.

## Next action
Owner review of delivery commit; decide whether to open any deferred optimization lane. Preserve dirty Rust working-tree changes until separately reviewed/committed.

## Research steering update — 2026-12-18

The active HNSW lane is narrowly scoped to offline proximity-graph construction for FP16 cosine 256d. Keep the established M=50 / efConstruction=500 configuration, persisted graph format, query acceptance gates, concurrency/failure behavior, and retrieval quality unchanged. The source research below guides experiments; it does not require porting an algorithm or predict paper speedups.

### Current builder evidence and architectural seam

The 2026-12-18 T0 E2E on the frozen HIS_EMR workload built 468,569-node graphs. The lifecycle profile attributes 4,112,797,230 L0 pruning pair evaluations and 796.40 aggregate thread-CPU seconds to pruning. Across the full recorded lifecycle the counter totals 5,118,449,012 pair evaluations and 755,379,420 vector fetches. These are structural counters, not a clean wall-clock A/B.

`HNSWIndex::merge` obtains a generic `IndexProvider` for each source. `HnswIndexProvider` holds an `HnswEntity`, including source adjacency, but exposes only vectors/keys through the provider interface. `HnswStreamer::bulk_build_from_providers` iterates those vectors, assigns fresh random levels, and invokes `HnswBulkGraphBuilder`; source graph topology is unavailable to the builder and rebuilt from scratch. The open question is whether real optimize/compaction calls reach this path with HNSW source segments often enough to matter. Topology reuse needs an old-ID→new-ID mapping for filtered/tombstoned rows and proof that bridges preserve navigability. A per-node map may materially increase peak RAM, so do not accept that trade to lower CPU.

### Literature and implementation comparison

- **FastKCNA / IterNSG / OptHNSW:** Iterative k-CNA refinement can improve candidate quality, and the paper identifies repeated query and pruning distances between iterations. Its P2K/K2P annotations avoid repeated work because successive graph states overlap. The current bulk builder is a single candidate-build/prune pass, so those iteration deltas do not transfer directly. OptHNSW is structurally similar at a high level (parallel construction by layer), but its iterative RNG subproblem adds graph states and candidate traffic. The transferable question is whether already-available graph neighborhoods can replace expensive candidate discovery without extra graph materialization. The implementation uses candidate graph / reverse-neighbor state and SIMD distances; its published results are not a prediction for 256d FP16 cosine. [Paper](https://arxiv.org/html/2410.01231) · [FastKCNA implementation](https://github.com/xdyangsh/FastKCNA/blob/main/code/src/kgraph.cpp)
- **EFANNA / NN-Descent:** the implementation retains per-node candidate pools, new/old forward lists, and reverse lists; iterations join new-new and new-old candidates and update bounded pools. This is a plausible selective refinement seeded from source graphs, but adds O(NL) candidate state plus reverse-list scratch and repeated passes. Prototype only if measured distance work falls enough to offset candidate generation, RAM traffic, and conversion to HNSW adjacency. Do not port its memory-heavy path wholesale. [Implementation](https://github.com/ZJULearning/efanna_graph/blob/master/src/index_graph.cpp)
- **SPTAG:** inspected `RelativeNeighborhoodGraph::RebuildNeighbors` scans sorted query candidates and applies the same relative-neighborhood dominance check used by this builder. It offers no directly evidenced shortcut for pairwise pruning here. Its tree/index initialization is a separate avenue but must beat current medoid candidate quality and total compute without raising peak resources. [Repository](https://github.com/microsoft/SPTAG) · [RNG implementation](https://sources.debian.org/src/sptag/0.0~git20230612.2ffaec6%2Bds-4/AnnService/inc/Core/Common/RelativeNeighborhoodGraph.h)
- **HNSW merge (NGM/IGTM/CGTM):** these algorithms reuse topology during graph compaction. IGTM traverses within one source graph and performs local search into the other; CGTM’s candidate-selection overhead can erase its expected advantage. The cited paper reports savings on two SIFT1M 128d subgraphs. zvec-grep has different source counts, tombstones, FP16 cosine and query gates, so measure real compaction distributions and mappings rather than adopting the reported numbers. [Paper](https://arxiv.org/html/2505.16064)

### Ranked hypotheses for the next prototype round

1. **Topology-aware merge for compatible HNSW sources (highest priority).** Detect graph availability without changing generic provider semantics; preserve valid source adjacency as candidate seeds and acquire cross-source edges via IGTM-like local traversal. Measure graph-build pair counts, CPU, peak RSS and compact duration. Gate by source type/layout and fall back to the existing builder. Reject if compaction rarely receives HNSW sources, ID remapping materially raises peak RAM, or recall/latency, connectivity, crash/retry or persistence gates fail.
2. **Selective NN-Descent refinement seeded from source adjacency.** Compare one bounded refinement pass with current full medoid candidate collection. Count unique/repeated candidate pairs, reverse-list bytes, distance work and total CPU; reject if joins/reverse maintenance move the same work or require more memory.
3. **Cross-partition bridge construction from graph representatives.** Reuse each partition graph traversal to choose exact cross-partition links rather than scan global/random candidates. Evaluate recall and connected components at each build stage; reject if it needs broad all-pairs bridging, repair passes or per-node auxiliary state that increases peak resources.
4. **Exact early edge-pruning with proven bounds.** Investigate triangle-inequality/cosine bounds or incremental distance reuse only where existing values certify the same pruning decision. Prior blocker-distance reuse had zero hits on its deterministic graph, unchanged pair counts and +11% CPU; do not repeat that cache hypothesis. A new pruning approach must reduce pair counters before E2E.
5. **Adaptive degree / remove fill and repair work.** Profile whether fixed-degree fill and `RepairLevel` add edges that matter to reachability or recall under existing query gates. Prototype only a deterministic stopping/degree rule preserving connectivity and recall; do not lower M, efConstruction or query resources. Prior 0067/0068 work and gates remain in force.

### Rejected prototypes carried forward

- Blocker-distance reuse during relaxed pruning: exact graph digest matched, but zero reuse on the controlled workload, equal pair counts and +11% CPU. Implementation removed.
- Random-projection hyperplane partition, Hamming radius 1 and radius 2: reduced some candidate-search work but failed low-ef recall gates; radius 2 also increased build CPU and memory. Implementation removed.

### Experiment and acceptance protocol

Use SDK 0102 plus the frozen E2E corpus/manifest as uninstrumented comparison and SDK 0103 T0 receipts for structural attribution. Build baseline/candidate with the same qualified Ubuntu 20.04/GCC 10 toolchain, dependencies and flags; verify actual artifact GLIBC symbols (qualified SDKs max at GLIBC 2.30). Start with isolated fixed-seed native construction and exact graph/query oracles. Run E2E only after a candidate reduces relevant work counters and passes isolated quality gates. Keep M=50, efConstruction=500, resource budgets and persisted format fixed. Preserve raw receipts/hashes; remove candidate source after a failed hypothesis.

**Next authorized action:** instrument source type/count and tombstone/filter shape at the bulk-merge boundary using the existing qualified build. Prototype topology-seeded cross-partition merging only if actual compaction has compatible HNSW sources. If it does not, select the next hypothesis from the ranked list using current counters rather than building a parallel plan.

## Follow-up evidence and disposition — 2026-12-18

This section supersedes the earlier ordering that placed topology-aware merge first for the frozen first-build workload.

### Topology availability

The source-type diagnostic E2E used qualified SDK 0110 (SHA-256 `4f1ac652c25f8f3ec921901a2bd2bcb4794c4c80ccbc7772b53a16c00db85abb`, GLIBC max 2.30) on the same frozen HIS_EMR manifest. It passed indexing: 13,911 files, 398,412 entities, zero failures. Across 13 bulk source providers covering 468,569 rows, every provider reported `graph=0` (vector-only/Flat). The run took 123.72s pass wall, 1,230.21s process user CPU, max RSS 2,140,468 KiB; query was skipped, so these timings are diagnostic only.

An 8,192-row probe with four 2,048-row segments followed by collection optimize likewise saw four vector-only providers; optimize after seal was a no-op. This does not rule out HNSW source graphs in multi-generation maintenance compaction, but it establishes that graph topology reuse cannot improve the current frozen first-build path. Keep graph-merge work conditional on a real compaction receipt showing compatible HNSW providers.

### Fixed-seed candidate selection prototypes

The full oracle receipt is `/home/masis/.cache/zvec-grep/native-ingest-continuation-20261216/receipts/native-hnsw-research-prototypes-20261218.md`. SDK 0103 baseline hash `50f54764f6996ddcd3196c61b709f6402e17425798584924f8bcd76d42a6ad9f` recorded 337,556,168 L0 prune pairs and 19.83s T0 builder CPU on the 65,536×256 fixed-seed case. Baseline recall across ef 50/100/200/500 and topK 10/100 was `.975000/.998438`, `1/.998438`, `1/.999531`, `1/.999531`.

- Random reservoir cap 512 reduced prune pairs by 44% and T0 builder CPU by 43.5%, but recall regressed at ef50/top100 and ef100/top10/top100.
- Random reservoir cap 768 regressed ef50/top10 recall to `.946875` and did not improve measured builder CPU.
- Keeping the full exact center-distance sort and pruning only its nearest 512 candidates cut pair checks by 60.5%, but ef50/ef100 recall fell substantially (`.959375/.982813`, `.984375/.982813`).
- Equal-quota medoid-cell sampling at cap512 improved on random cap512 but still regressed ef50/top100, ef100/top10/top100 and ef200/top100.

All candidates were rejected by the existing no-recall-regression gate. No source change from these prototypes is retained. Do not continue tuning cap values or sampling quotas: current evidence shows the nearest/diverse tail is required for the low-ef query gate. Candidate SDKs were built with the same qualified Ubuntu 20.04/GCC 10.5/Release configuration, all verified at GLIBC max 2.30.

### Research direction after this tranche

FastKCNA's repeated-state P2K/K2P savings do not map to this one-pass builder. EFANNA-style NN-Descent is the strongest remaining distinct construction hypothesis, but the standard forward/reverse candidate pools add O(NL) state; prototype only after showing how they reuse the already allocated graph adjacency/scratch so peak RAM does not grow. SPTAG's inspected RNG routine uses the same dominance relation and supplies no shortcut by itself. The earlier blocker-distance, RPTree, cap512/768 and sorted-prefix experiments remain rejected.

**Current disposition:** the patch-0088 builder is restored as the working baseline. No algorithm candidate from this tranche meets both work-reduction and recall gates. The next authorized experiment should first give a concrete memory-neutral selective NN-Descent design (or a new exact pruning certificate with measured expected hit rate), then test it on the fixed-seed oracle before E2E. Do not rerun the frozen E2E merely to remeasure the rejected variants.

## Follow-up experiment — exact cosine pruning bound (2026-12-18)

The saved patch-0088 baseline was used to test a suffix-norm certificate for the Level-0 RNG decision on FP16 cosine 256d. It packed upward-quantized suffix-norm ratios for prefixes 64 and 128 into the existing 32-bit per-node level metadata, so the metadata footprint stayed at four bytes/node. A conservative arithmetic margin covered reduction-order and stored-norm rounding. A verification build shadowed every certified decision with the existing full metric; only certified decisions could have skipped that metric.

The corrected bulk-path oracle (the first invocation omitted `ZVEC_HNSW_BULK_BUILD=1` and is not evidence for this candidate) exercised the fixed 65,536×256, seed-42 workload. SDK 0117 SHA-256 `2a9162dbb503153a4a3bc0195e65e9dfe3127882e4ad0156680a34e2c6493ec3`; qualified Ubuntu 20.04/GCC 10.5 Release image; actual maximum GLIBC symbol requirement 2.30. It reported 337,556,168 bound checks, 675,112,336 prefix evaluations, 337,556,168 exact pair evaluations, **0 shortcuts**, and **0 decision mismatches**. The certificate was safe on the observed pairs but did not eliminate any full evaluation. Since its measured hit count was zero, no non-verification build or E2E run was justified.

The fixed oracle retained the baseline recall values for ef 50/100/200/500 and topK 10/100. The verification run used 32.34s user CPU, 32.87s wall, and 308,960 KiB peak RSS; these are diagnostic single-run figures, not a performance A/B. The T0 prune stage still processed all 337,556,168 pairs. The SDK passed `native/verify.sh`; `objdump -T` confirmed GLIBC 2.30 as its maximum requirement. Raw output, timing, hashes, and build log are under `/home/masis/.cache/zvec-grep/native-ingest-continuation-20261216/hnsw-bound-verify0117-bulk-oracle-20261218/` and `logs/build-hnsw-0117-bound-layout-verify.log`.

The six modified files in the task-local native rebuild mirror were restored from `/tmp/hnsw-bound-baseline`; the saved patch-0088 baseline is active again. The rejected SDK and generated oracle collections were removed after recording hashes and retaining raw receipts. No product algorithm change is retained.

## Selective NN-Descent feasibility check

The current source path starts from vector-only providers on the measured first-build/compaction workload; no source HNSW adjacency is available to seed refinement. During a build, `BuildLevel0` creates per-worker medoid-cell candidate scratch, sorts candidates, then writes final adjacency through `HnswStreamerEntity`. Standard NN-Descent needs old/new neighbor lists and reverse-candidate joins. With the measured degree sum of about 3.4M edges (roughly 52 per node), even one full forward-neighbor join has an upper bound near 177M pair candidates before deduplication (`65,536 × 52²`); multiple iterations and list updates add more work. Keeping forward/reverse candidate state costs O(NK) memory. Reading and updating the just-written adjacency in place avoids that state but changes the problem to order-dependent asynchronous updates or requires snapshot/double-buffer and synchronization state; the former needs concurrency/reproducibility qualification, while the latter restores the memory cost. Since there is no demonstrated variant that removes work while preserving peak RAM, I/O and parallel semantics, no NN-Descent code prototype is retained from this check.

**Disposition:** reject the suffix-norm bound for zero hit rate; keep the current degree/repair policy and patch-0088 implementation. Do not repeat this certificate or revisit cap/sampling experiments without a materially different mathematical bound or candidate-generation design. A future NN-Descent prototype needs a concrete snapshot strategy that reuses existing buffers and a predicted total pair count below the 337.6M pruning baseline before code is built.
