# ZVEC-GREP Stage 3 Core Remediation and Qualification

Date: 2026-12-27

Verdict: **NOT READY TO MERGE**

Implementation candidate: `f20d7b5502716e0d659131e400902e2ac20090a7` (`fix(native): stabilize ccache fingerprints`)

Stage 2 checkpoint: `3948e27c11c1f4076859565eb1c58521cf182f69`

Stage 3 remediation and Linux qualification completed on the requested worktree and branch. The merge gates are not all satisfied: the matched global performance run has a large order-sensitive swing, and Windows process-tree lock behavior was not runtime-qualified. No push or merge occurred.

## Product contract and audit disposition

The owner decision is reflected in [PRODUCT.md](../../PRODUCT.md), [DESIGN.md](../../DESIGN.md), [ARCHITECTURE.md](../../ARCHITECTURE.md), [ENGINEERING.md](../../ENGINEERING.md), and the indexing/storage specifications:

- Full rebuild constructs a staged generation and atomically publishes it, preserving the previous published generation under the publication contract.
- Incremental indexing mutates in place under exclusive writer admission and reader isolation. It promises WAL recovery and eventual convergence to workspace state, not rollback to the previous generation.
- If safe recovery is unavailable, the engine returns an error/status. It does not report success or trust corrupt storage.

The owner-selected incremental contract has implementation evidence: serial workspace tests, the WAL recovery/subsequent-write/reopen regression, the corruption recovery tests, and the new forward-store error propagation path all pass on the candidate SDK.

| Stage 2 finding | Disposition | Evidence / remaining limit |
|---|---|---|
| F1 — incremental cancellation/recovery contract | **Resolved** | Owner decision documented; full rebuild and incremental contracts remain distinct. `recovered_incremental_wal_allows_subsequent_write_and_reopen` and the workspace crash/recovery tests pass. Fault-injecting every interruption point is not claimed. |
| F2 — native cache lock released while descendants still run | **Remediated on Linux** | Baseline SIGTERM and SIGKILL descendant tests reproduce early lock release; candidate `native/test-cache.py` passes. Windows Job Object behavior was not runtime-tested. |
| F3 — native cache fingerprint omitted inherited build inputs | **Remediated** | Tests cover CPATH, CMAKE_PREFIX_PATH, AR, RANLIB, PKG_CONFIG_PATH, other effective inputs, dependency/tool contents, and same-path compiler replacement. |
| F4 — optional RAG generation surface/evidence gap | **Deferred to the separate RAG mission** | No RAG scope or integration was added in Stage 3. |

The full Stage 2 review and its ignored-test inventory remain in [stage-2-independent-core-audit-20261226.md](stage-2-independent-core-audit-20261226.md).

## Exact candidate and runtime identities

| Artifact | Identity |
|---|---|
| Candidate source | branch `research/bottleneck-core-optimization-20261223`, SHA `f20d7b5502716e0d659131e400902e2ac20090a7`, clean at build |
| Candidate release CLI | SHA-256 `55352e6cd5041d1b3174ae0421534657bb47bf2926fd3be97f9e296ddab57c05`; build-info commit `f20d7b5502716e0d659131e400902e2ac20090a7`, `dirty=false` |
| Candidate native SDK | `round76-native-0126-ubuntu20-sdk/libzvec_c_api.so`, SHA-256 `e83c1438d75ba64bae4bb53755411d95a34caab1c0eba51515403db160a70152` |
| Candidate native patch 0126 | SHA-256 `b2bb71b3bfc7e1b96fd6c25a327404939f031e93469c1063efe22bb3148a0752` |
| Native profile | `linux-x86_64-glibc231-ubuntu20.04-gcc10-cmake3.31.6-static-openssl`; profile key `f8f819e380bcdcb02677b2d39cf650d0fc2a84209d277c93fa8a1a07831a5e55` |
| Stage 2 source baseline | Commit `3948e27c11c1f4076859565eb1c58521cf182f69`; tree `7c8879643b1488413bfa91c38deb34aa7c656373`; `git archive` SHA-256 `ad43009d75fdbd64059b589cb3a11fa9ae482177b45045bc92964cab96223c2c` |
| Stage 2 release CLI | SHA-256 `0d77b8ba9161f74ef40e1acd3b544ba42f6f7d39d109c2a95d5e973f9fb4bc42`, built from that source archive |
| Baseline native SDK | `round74-native-0125-ubuntu20-sdk/libzvec_c_api.so`, SHA-256 `db7eb58fb704ac221d0745b11c749fe7687b436f9cf734b01274b7dda2969e11` |

The baseline was built from a source archive in `/tmp`, not by switching the active worktree and not by creating a Git worktree or branch. Its embedded build-info reports `commit=unknown` because the archive has no `.git`; the commit/tree/archive SHA and build command are recorded externally in the receipt. Runtime loader maps in every performance arm show the expected 0125 or 0126 library path. The final candidate `zg` and its Cargo target SDK copy have matching SHA-256 values.

Native qualification reused the validated native object/cache artifacts and rebuilt the changed units for 0126. `native/verify.sh`, exact-profile validation, cache tests, symbol checks, static-OpenSSL linkage and the GLIBC symbol check pass. A cold full-source native SDK build was not repeated. The build log, stamp, profile/source keys, loader maps and verification receipts are under `.research/bottleneck-core-optimization/receipts/stage3-native-0126/`.

## Qualification matrix

| Area | Result | Evidence and scope |
|---|---|---|
| Canonical product/storage contracts | **PASS** | Full rebuild remains staged/atomic; incremental mutation is in-place, recoverable and convergent. No storage schema or public API change was made beyond the owner-approved behavior contract. |
| Full Rust workspace, formatting, lint and package checks | **PASS** | `bash scripts/check.sh` on HEAD `f20d7b55` and SDK `e83c…`: fmt, locked checks, clippy, serial workspace tests, metadata and npm package tests. Rust totals: 1,678 passed, 0 failed, 39 ignored. Node: 156 passed, 0 failed, 2 skipped. Existing pedantic clippy warnings remain; no new warnings were attributed to the remediation. |
| Corrupt forward-store and health trust handling | **PASS** | `index_corruption_recovery`: 2 passed; unusable-index classifier: 1 passed; older health-verification contract: 1 passed. The zero-byte scalar IPC case returns corruption instead of a success-shaped result. |
| WAL, crash recovery, tombstones and subsequent writes | **PASS on Linux candidate** | The serial workspace run includes `recovered_incremental_wal_allows_subsequent_write_and_reopen`, storage crash tests, crash-marker recovery and rebuild publication tests. The legacy rollback guarantee is intentionally not part of incremental indexing. |
| Native lock lifecycle | **PASS on Linux; Windows pending** | Baseline failure and candidate pass for parent/descendant SIGTERM and SIGKILL cases. Tests confirm competing admission stays blocked until the protected descendant exits and do not signal unrelated processes. Windows Job Object runtime behavior remains unqualified. |
| Native cache fingerprint | **PASS on Linux** | Final native cache regression suite passes, including CPATH, CMAKE_PREFIX_PATH, AR, RANLIB and PKG_CONFIG_PATH. Cache normalization also stabilizes ccache configuration across source labels/cache locations. |
| SDK build, ABI and linkage | **PASS on qualified Linux profile** | 0126 symbol/ABI verifier and profile check pass. Candidate runtime maps show the exact 0126 SDK. The SDK is static OpenSSL and has maximum GLIBC symbol `GLIBC_2.30`. Other OS/ABI targets remain untested here. |
| Extraction, FTS, vector, hybrid, ranking and deterministic ordering | **PASS for compiled workspace targets** | Full serial workspace run covers engine, CLI, MCP transport and daemon tests. Four live/reopen hybrid freshness canaries also pass in every performance arm. |
| Persisted index compatibility | **PASS for tested synthetic cases** | Current candidate Flat default is exercised. A persisted HNSW fixture was opened/query/closed read-only with 3 hits under the final SDK; a 13-file/3,716,658-byte pre-existing synthetic fixture remained byte-for-byte unchanged. A separate candidate seed/read-only test also passed. This does not qualify every historical native layout. |
| Model/config/auth/privacy boundaries | **PASS for workspace tests; external provider/platform paths pending** | Full test suite covers model routing, CPU selection, authorization, configuration and secret redaction. Potion model cache hashes match before/after performance runs. No remote provider, GPU or deployment was exercised. |
| PSS, CPU, disk and retained index resources | **Measured; no stable comparative conclusion** | Boundary snapshots cover full indexing and add/modify/delete/rename. Final inventory is 310 files and 136,355,612–614 bytes. PSS deltas vary by arm; no repeatable candidate-only growth was established. This is a short generated workload, not a long-duration soak. |
| Global performance qualification | **NOT QUALIFIED** | Two counterbalanced matched pairs have large order-sensitive wall/CPU changes while I/O pressure rises. Stage and single-variable isolation runs did not show a stable cause or stable candidate improvement. No global SLA, speedup, cost floor or 80%-of-avoidable-work claim is made. |

## Global performance evidence

The measured configuration used `local/potion-code-16m-v2` (Model2Vec), CPU, the current default Flat collection configuration and an unchanged model cache. Each arm used a fresh deterministic generated Rust workspace: 4,300 components, 4,307 initial files and about 43,013 entities. Operations were initial index, add six, modify six, delete six, rename one, restart/reopen, first query and warm queries. No canonical dataset or index was copied or changed.

The matched order was baseline → candidate → candidate → baseline. Candidate minus baseline lifecycle totals were:

| Pair | Full index | Add/modify/delete/rename | Full + lifecycle | Interpretation |
|---|---:|---:|---:|---|
| Pair 20 | 2.866 → 3.276 s (+14.3%) | 3.607 → 3.644 s (+1.0%) | 6.473 → 6.921 s (+6.9%) | Small lifecycle difference; no stable claim from one pair. |
| Pair 21 | 4.077 → 2.773 s (−32.0%) | 2.051 → 5.635 s (+174.8%) | 6.128 → 8.407 s (+37.2%) | Large operation-order swing; not suitable for a causal performance conclusion. |

CPU, query and PSS results also vary by arm. The first query after a service restart was 116–135 ms; later warm in-process queries were around 10–17 ms after an initial warm-up. This is process-cold with the OS page cache left warm, not a cold-filesystem measurement. All final freshness canaries returned `fresh`. Final persisted file counts match at 310, and byte totals differ by at most 2 bytes. These are short-workload observations, not a production corpus SLA.

Host I/O PSI rose through the sequence and reached about 4.5% avg10 in the last measured arm. PSI was recorded only as telemetry; it did not gate execution. No passive write-quiescence wait, process sampler, busy-wait or host gate was used. Process PSS, CPU/I/O counters and disk inventory were read once at synchronous index-response boundaries. The report therefore does not claim post-response writeback had settled at every individual snapshot.

A debug-stage pass showed higher candidate stage totals in a later, higher-I/O-pressure arm. Two isolations then held one artifact dimension constant: (1) one 3948 Rust binary with native SDK 0125/0126, and (2) Rust source 3948/f20 with SDK 0126. Both showed close or reversed stage results in the lower-pressure pair and order-linked drift in the later pair. This does not establish that 0126 or the Stage 3 Rust changes cause the large slowdown, but it also does not erase the observed pair-21 result. The global performance gate remains open.

For patch 0122, the existing no-gate 0146 evidence shows 6–24 MiB higher candidate PSS across repeated incremental operations, alongside a 52.8–107.9 ms reduction in the targeted optimize-file span. Stage 3 endpoint PSS deltas against the 3948/0125 baseline change sign across the two matched pairs; no new stable PSS penalty or benefit was established. There was no long-running many-cycle retention soak.

Raw run data, stage timing, exact maps and build identities are retained under the following directories; the committed [SHA-256 receipt manifest](stage-3-core-qualification-20261227.sha256) covers 196 files, including the Stage 2 source archive:

- `.research/bottleneck-core-optimization/receipts/stage3-performance-20261227-matched/`
- `.research/bottleneck-core-optimization/receipts/stage3-performance-20261227-sdk-isolation/`
- `.research/bottleneck-core-optimization/receipts/stage3-performance-20261227-rust-isolation/`
- `.research/bottleneck-core-optimization/receipts/stage3-qualification-20261227/`
- `.research/bottleneck-core-optimization/receipts/stage3-native-0126/`

## Ignored tests and residual limits

The current source has 44 `#[ignore]` attributes; the standard workspace run reports 39 ignored because feature/platform-specific targets differ. None were bulk-enabled. The two synthetic legacy-HNSW seed/read-only tests were run individually under the final SDK. The Round 11 probes still require their pinned older SDK/fixture runner. Other ignored categories include external HRM2/RAG research fixtures, real GGUF/ONNX/GPU model probes, manual controlled benchmarks, real-workspace residency, and native maintenance concurrency probes waived because pinned zvec 0.8.1 can abort direct maintenance calls. The complete source inventory remains in Appendix A of the Stage 2 audit.

Residual limitations that block a READY TO MERGE verdict:

1. The two matched global pairs and the targeted stage isolations do not produce stable performance/resource estimates. The one large candidate slowdown is not reproduced consistently but remains visible and unresolved as a release decision.
2. Native cache lock behavior and SDK ABI/linkage were qualified on Linux only. Windows process-tree/Job Object behavior and other release OS targets need runtime qualification.
3. Cold-filesystem retrieval, long-duration retained memory, many-cycle index/segment growth, and broader production corpus diversity remain unqualified. The production model/profile was used, but the generated 4.3k-file source workload is not the canonical production corpus.
4. F4 remains explicitly deferred to the separate RAG mission.

No implementation optimization was added in response to the noisy performance pair. Stage 3 is therefore **NOT READY TO MERGE**. Do not merge or push; keep the branch and receipts intact until the remaining qualification evidence is sufficient and the owner confirms the verdict.
