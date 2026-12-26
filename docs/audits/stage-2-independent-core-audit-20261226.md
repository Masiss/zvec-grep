# Stage 2 Independent Core Audit — 2026-12-26

**Audit status: source-level review complete; qualified merge: NO-GO until the P1 gates below are closed.** This is not a production qualification or a security certification. The branch remains unmerged. Evidence gaps and owner decisions are distinguished from confirmed source defects.

Priority labels in this report are release ordering, not CVSS/security severity: **P1** means a defect or owner decision that must be closed before a qualified merge; **P2** means a bounded defect or contract/evidence gap that needs an explicit disposition but is not automatically a merge blocker.

## Pinned candidate and method

- Repository: `/home/masis/src/zvec-grep-perf-open-20261220`
- Branch: `research/bottleneck-core-optimization-20261223`
- Candidate: `d7693d4fe70941958d106e967553520deb94e4dd`
- At audit start, `origin/research/bottleneck-core-optimization-20261223` was observed at the same SHA. No later push, merge, or fetch was performed.
- Candidate includes documentation consolidation `fabe5d9c`, native-cache change `1d4b2037`, and required lock helper/test `d7693d4f`.
- Candidate worktree was clean at audit start. The separate `/home/masis/src/zvec-grep` `main` worktree is dirty and was preserved. No worktree was created or removed. Only documentation files are changed by this audit; no application/native implementation was edited.
- Read the Stage 2 entry point and all canonical subsystem specifications: contracts, extraction, daemon interfaces, models/artifacts, observability/host integration, retrieval/context/RAG, workspace configuration/authorization, indexing/storage, and verification. Traced relevant Rust, native, CLI, daemon and MCP paths and reused dated receipts; prior reports/tests were treated as evidence rather than proof.
- The only new execution was bounded synthetic cache validation in local Docker image `zvec-grep-sdk:20.04` with no network, read-only native-source mount, read-only container root, dropped capabilities, `no-new-privileges`, 2 CPUs, 2 GiB memory, 64-process limit, and scratch-only writes. No benchmark, full SDK rebuild, full Rust suite, model/provider call, production exercise, install, deploy, push, or merge was performed.

## Executive disposition

1. **P1 — owner decision required:** Product §5.2 can be read as promising old-content preservation on any incremental cancellation/crash, while the implemented incremental path mutates active native storage in place and explicitly has no rollback. The implementation is not called a violation or excused by silently narrowing Product; the owner must decide what “previous published index readable” means for incremental operations.
2. **P1 — confirmed native-cache defect:** terminating the cache-lock wrapper can release its lock while a build descendant remains alive. A second process can then acquire the same lock during continued descendant writes.
3. **P2 — confirmed native-cache fingerprint omission:** several build-affecting environment inputs do not change the cache fingerprint even though CMake/compiler invocation inherits the environment. A wrong artifact was not built in this audit; this is a demonstrated key omission with a credible stale-reuse consequence.
4. **P2 — RAG contract/evidence gap, deferred:** canonical docs describe optional model-backed generation, but this candidate’s public model API is embedding-only and its evidence API says it does not generate text. Preserve the optional-generation contract and distinguish it from the future external-agent RAG direction; resolve the implementation boundary in the RAG mission, not by changing architecture here.

No additional defect was confirmed in the reviewed extraction, search/ranking, evidence-fidelity, authorization, or transport paths. That is not a claim that every runtime/platform path was executed.

## Findings

### F1 — Incremental cancellation does not roll back to prior contents

**Disposition:** `OWNER_DECISION_REQUIRED`; merge gate. This is a genuine contract violation if Product §5.2 promises preservation of the previous index contents. It is a documentation ambiguity if “readable and recoverable” means the same active store can recover and later converge despite partial in-place updates.

**Evidence and reachable path:**

- [`PRODUCT.md` §§5.1–5.2](../../PRODUCT.md) says publication is atomically old-or-new from readers’ perspective and that crash/cancellation during indexing leaves the previous published index readable and recoverable.
- [`ARCHITECTURE.md` §6.4](../../ARCHITECTURE.md#L168) and [`indexing-storage.md` §§Recovery, Invariants, Failure semantics](../specifications/subsystems/indexing-storage.md#L66) make the distinction explicit: full/rebuild stages and publishes a generation, while incremental refresh opens the active index in `Incremental` mode, mutates it in place, excludes readers during the pass, and provides no prior-row rollback. Incremental failure/cancel may leave partially changed native rows/WAL state; recovery and a later refresh converge.
- [`run.rs:45–57`](../../crates/zg-engine/src/pipelines/indexing/service/run.rs#L45) selects `StoreMode::Incremental` for an existing generation. [`run.rs:144–169`](../../crates/zg-engine/src/pipelines/indexing/service/run.rs#L144) closes storage and can return cancellation before manifest publication; that publication guard does not restore already-mutated rows.
- [`wal_recovery.rs:141–160`](../../crates/zg-engine/src/workspace/read_session/tests/wal_recovery.rs#L141) verifies first-status WAL recovery after an interrupted incremental write. It checks recovered status, not byte-for-byte preservation of the pre-update contents. The recovery/reader-lock cases at lines 162–205 similarly verify safe recovery and read access, not rollback.

**Impact:** a caller that cancels or crashes an existing-index refresh can later observe a recovered store whose rows include only part of the requested mutation until a convergent refresh. Readers are excluded during the writer pass, so this is not evidence that a concurrent reader sees an in-flight batch. It is a post-failure durability/contract question.

**Required decision / smallest next step:** owner explicitly chooses whether incremental operations owe old-content rollback or only recoverability plus convergence. If old content must survive, Stage 3 needs a transactional/versioned or copy-on-write mutation strategy and fault-injection tests at batch/close/publication boundaries. If recoverable partial state is acceptable, only after that decision should Product §5.2 define the incremental exception while preserving the full-rebuild atomic-publication guarantee. No contract text was weakened in this audit.

### F2 — Cache lock can be released while descendants still write

**Disposition:** confirmed native build/cache correctness defect. **Priority P1 for build integrity; not an authentication vulnerability.**

**Source:** [`cache-lock.py:55–75`](../../native/cache-lock.py#L55) launches one immediate child, forwards signals only to that PID, waits for that child, then closes lock handles in `finally`. [`build.sh:248–263`](../../native/build.sh#L248) invokes the helper around `env ... native/build.sh`; the locked command starts CMake/Ninja/compiler descendants.

**Bounded reproduction:** in the sandbox described above, a synthetic locked child ran `bash -c 'sleep 25 & echo $! > /scratch/work/grandchild.pid; wait'`. The parent sent SIGTERM to the lock wrapper. Observed output:

```text
wrapper_status_after_SIGTERM=241
grandchild_alive_after_wrapper_signal=True
contender_acquired_lock_while_grandchild_alive=True
```

The wrapper’s lock therefore ceased serializing the profile while a descendant was still alive. The cache helper test suite itself passed in the same sandbox. Its first attempt failed because the sandbox scratch mount was accidentally `noexec`; the rerun used an executable scratch mount and passed. Raw local evidence is retained under `/home/masis/security-audit-skill/zvec-grep-perf-open-20261220/2026-12-26-d7693d4f/agents/parent/scratch/` (`native-cache-sandbox-validation.log`, `native-cache-lock-signal-validation.log`, and the bounded harnesses).

**Impact:** a cancelled build can leave CMake/Ninja/compiler descendants modifying shared profile/source/output state after the lock is released. A subsequent same-profile build can overlap and publish or cache inconsistent output.

**Smallest effective fix:** make lock ownership span the complete process tree. On POSIX, launch a new process group/session, forward termination to the group and wait until it is gone before releasing locks; use the platform-equivalent job/process-group mechanism on Windows. Add a regression with a grandchild and assert that a competing lock acquisition blocks until that grandchild exits. Also close the signal-registration window between child creation and handler installation.

### F3 — Native cache fingerprint omits inherited build inputs

**Disposition:** confirmed fingerprint omission; **priority P2**. The audit demonstrated identical keys, not an incorrectly built SDK.

**Evidence:** [`build.sh:103–138`](../../native/build.sh#L103) hashes source/pin, profile, explicit CMake/compiler flags, selected tool signatures and versions. The CMake invocation at [`build.sh:394–400`](../../native/build.sh#L394) inherits the process environment. In a clean `env -i` fingerprint probe, changing each of `CPATH`, `CMAKE_PREFIX_PATH`, `AR`, `RANLIB`, and `PKG_CONFIG_PATH` left the fingerprint unchanged at `c58b01b5350cf3d125bab35b4f23b2d53d683bbb037c4eae6791675590fea6eb`. The committed tests at [`test-cache.py:39–56`](../../native/test-cache.py#L39) cover `CMAKE_ARGS`, profile, source override, stamp and restore behavior, but not these inherited inputs.

**Impact and limit:** these variables can influence include, tool or dependency resolution. If they change the effective build, an unchanged key can reuse an artifact from a different environment. No build was performed under an altered environment, so a wrong binary or ABI mismatch was not demonstrated. Compiler/tool binary replacement that preserves the current path/version/target/sysroot signature is another untested edge of the same fingerprint boundary.

**Smallest effective fix:** either sanitize the CMake/build environment to a documented allowlist or include all effective build inputs/tool identities in the key; add isolated fingerprint regression tests for every supported input. Keep the release profile contract explicit and version its profile label when the ABI/toolchain changes.

**Reviewed, not a defect:** `--check-profile` intentionally validates the named release profile independently of the host-specific full key. It still checks SDK digest, source, profile label, configuration and `verify.sh` (`build.sh:191–198, 240–245`; [`native/README.md`](../../native/README.md#L55)). Ignoring only the first-line host fingerprint in this mode is consistent with the documented cross-host profile check. Exact-key validation remains `--check`.

### F4 — Optional RAG generation contract lacks a source-backed public surface

**Disposition:** contract/evidence gap, deferred to the RAG mission; not a reason to rewrite the current architecture in this audit.

**Evidence and distinction:**

- [`PRODUCT.md` §3.4](../../PRODUCT.md#L82), [`DESIGN.md` §§Context and RAG boundary](../../DESIGN.md#L47), and [`models-artifacts.md` responsibilities/data flow](../specifications/subsystems/models-artifacts.md#L15) describe optional model-backed generation through engine-owned capabilities.
- In this candidate, [`EmbeddingModel`](../../crates/zg-engine/src/models/spi.rs#L105) exposes `embed`, not a text-generation operation; [`ContextResult`](../../crates/zg-engine/src/api/context/result.rs#L104) returns evidence/context items; the evidence module says it “does not search, generate text” ([`evidence.rs:1–6`](../../crates/zg-engine/src/api/evidence.rs#L1)). No `generate`, chat-completion, or text-generation API/endpoint was found in the Rust/native/transport source reviewed.
- The P5 answer-level design explicitly says “there is no generator” ([`P5-ANSWER-LEVEL-DESIGN.md:85–87`](../rag/P5-ANSWER-LEVEL-DESIGN.md#L85)). The HRM2 pilot describes an external agent that only finalizes after CHECK and says this is not a promise that zvec-grep itself answers ([`hrm2-pilot.md:100–110`](../rag/hrm2-pilot.md#L100)).

The canonical optional-generation capability and the future external-agent loop are distinct: the latter may consume evidence/context and own bounded answer/check/plan behavior; it does not silently replace the former. This audit leaves Product/Design/Architecture wording and implementation untouched. The RAG mission should identify any out-of-repository generation provider/API and reconcile it with the public surface before claiming that optional generation is currently reachable.

## Coverage ledger

| Audit area | Source/evidence reviewed | Result and remaining gap |
|---|---|---|
| Product, design, architecture, engineering and performance contracts | Root overviews; all canonical subsystem specifications; entry-point crosswalk | F1 is unresolved by design; no contract was silently narrowed. |
| Extraction and indexing pipelines | Scan, extraction, parser/model dispatch, incremental/rebuild services, fixtures and regression history | No additional concrete defect established. Full language/platform matrix and fault injection were not rerun. |
| Retrieval, ranking, context and evidence fidelity | Query route, recall/fusion/ranking/context/evidence APIs and retained read-side receipts | No additional concrete defect established. Exact recall-depth evidence supports current depth 200 for the canonical query; broader recall qualification remains open. |
| Persistence, publication, WAL, recovery and cancellation | Build/publish versus incremental paths, workspace locks, WAL recovery tests and storage spec | F1. Existing WAL tests prove recovery/read admission, not old-content rollback at every interruption point. |
| Concurrency, ownership and lifecycle | Writer/read-session barriers, model/runtime lease paths, native lock helper | F2 reproduced. The ignored native-maintenance tests below leave direct native concurrency scenarios unexecuted. |
| Native SDK, FFI, ABI, build/cache | Patch/pin/build scripts, cache helper/tests, CI cache behavior and loader receipts | F2/F3. Cache helper tests pass in sandbox; no clean SDK rebuild or full ABI/platform matrix was run. |
| CLI, MCP, daemon and engine parity | Typed route call paths and protocol/CLI adapters | No concrete mismatch established in reviewed paths; no complete live parity matrix was executed. |
| Privacy, authorization, configuration and model runtime | Workspace credential/config source, authorization checks and model runtime boundary | No authorization bypass established. Credentials are encrypted with a workspace-local key, but copying the full workspace also shares the key (see risk note). No remote provider or deployment was exercised. |
| Historical failures and ignored tests | Dated receipts, test logs and source scan at pinned SHA | One prior loader-mismatch failure is explained below; 44 actual Rust `#[ignore]` attributes were inventoried (43 in `zg-engine`, 1 in `zg-llama-native`). |
| Architecture boundaries and maintainability | Ownership/service boundaries, native bridge and transport adapters | No additional concrete boundary defect established; this is not a line-by-line proof over every module. |
| Performance and resource qualification | Retained read/write evidence maps and qualification notes | No broad E2E speedup or global cost floor is claimed; the current candidate is not production-qualified. |

## Tests, ignored tests and historical evidence

### New bounded cache checks

- `python3 native/test-cache.py` passed in the isolated Docker sandbox.
- Fingerprint probes showed the unchanged-key result for the five environment variables listed in F3.
- The SIGTERM descendant/contender reproduction in F2 passed as a bounded synthetic process test. No target build or SDK was run.
- The sandbox’s first test attempt was a harness setup error (`Permission denied` from an accidentally `noexec` scratch mount), not a target failure. The corrected `exec` scratch mount passed; both outputs are retained in the local scratch evidence directory named above.

### Existing Rust-suite evidence and prior failure

- The latest recorded exact-SDK `zg-engine` library suite used the pinned `round71-native-0124-sdk` and compatibility `libcrypto.so.1.1` via `LD_LIBRARY_PATH`, running the captured test binary with `--test-threads=1`. Receipt [`0141/full-suite.log`](../../.research/bottleneck-core-optimization/receipts/0141-idmap-lookup-buffer-20261226/verification/full-suite.log) records **914 passed, 0 failed, 33 ignored**. This is historical evidence, not a rerun in this audit and not a complete `cargo test --workspace` result.
- A prior wrapper-based run recorded **912 passed, 2 failed, 33 ignored** because the test process loaded a stale `libzvec_c_api.so`; the direct-loader run above used the intended SDK and passed. This is a test-loader/environment failure, not evidence that the candidate source failed those two tests. See [`0142` loader mismatch receipt](../../.research/bottleneck-core-optimization/receipts/0142-queue-accounting-scan-20261226/verification/cargo-wrapper-mismatch-full-suite.log).
- Full workspace tests, all integration targets, release/package tests, platform compatibility, and the full native SDK build remain unverified for this audit.

The source inventory contains **44 actual ignore attributes**: 43 under `zg-engine` and one in `zg-llama-native`. The recorded library-suite count of 33 ignored is narrower than the source-wide count because integration targets and feature/platform-specific tests are separate. High-impact examples include:

- Native maintenance concurrency waived against zvec 0.8.1: `scalar_optimize_releases_the_store_state_lock_for_readers`, `scalar_optimize_allows_concurrent_writes_and_queries`, `scalar_optimize_generation_change_preserves_marker`, `close_race_before_maintenance_lease_preserves_recovery`, and `native_query_and_write_during_optimize_on_pinned_zvec`. Reasons cite upstream handle rejection/SIGABRT and the product engine gate; see [`store/tests.rs`](../../crates/zg-engine/src/storage/store/tests.rs#L2564) and `GC-TEST-COVERAGE.md`.
- Manual or controlled performance probes: `probe_bulk_writer_batch_sizes`, `f3_bulk_fts_midterm_flush_preserves_common_term_postings`, `rank_view_memory_probe`, `benchmark_warm_queries`, and the model-layer benchmarks. Their skip reason requires explicit controlled execution/receipts; this audit did not run them.
- External HRM2 pilot fixtures: `real_hrm2_development_cases`, `r4a_r4b_followup_experiments`, `candidate_quality_pilot_against_frozen_b0`, `h7_e1_typed_reference_closure`, `h7_e1_external`, `h7_resource_profile`, `h7_e1r_compact`, `h7_e1r_compact_external`, and `real_hrm2_sql_gate`. These require external frozen data/receipts and are not core engine CI proof.
- Real model/GPU/platform probes require cached model artifacts, CUDA/Metal plugins or explicit isolated CI; they are not equivalent to the recorded unit suite. Legacy HNSW/read-only lifecycle probes require synthetic fixtures and a selected candidate SDK. The `e2_real_index_vector_equivalence` test is intentionally manual.

### Read-side performance evidence map

The concise retained read-side map was added to [`PERFORMANCE.md`](../../PERFORMANCE.md). It covers 0116 late scalar fetch (11× fewer selected scalar rows; single-run p50 281.848 ms vs 280.933 ms, no measurable median change), 0117 recall-depth parity (50/100/150 changed the exact first result versus 200), 0118 unique-owner materialization (35/35 output-hash parity, no timing control), 0119 FlatStreamer context rebind (756 resets/780 searches, 0.565 ms reset-span sum versus 5.258 s nested search-span sum), and cold IPC attribution still open. These are component/diagnostic results, not full workload qualification. Existing native-write evidence remains separate.

## Additional bounded risks and reviewed policy

- [`credentials.rs:1–3`](../../crates/zg-engine/src/workspace/credentials.rs#L1) explicitly documents that the encryption key is stored within the workspace: a principal able to copy both the manifest and `credentials.key` can decrypt saved API keys. This is a residual local threat-model limit, not a demonstrated authorization bypass; do not describe it as protection against whole-workspace disclosure.
- Repository [`AGENTS.md` §9](../../AGENTS.md#L154) caps local worktrees at main plus one experiment and says to commit/push before removing an experiment worktree. Its preceding authority rules say the current user request governs and the file does not grant standing permission. Therefore the push-before-removal rule is a cleanup precondition, not authorization to push. The current task authorized no worktree creation/removal or push; two worktrees were present and both were preserved. An explicit exception is needed before any future parallel work exceeds the stated cap.
- The default Flat backend and existing HNSW compatibility are supported by the candidate; no automatic migration was observed. No performance experiment was needed to establish this contract.

## Stage 3 gates and merge recommendation

1. Obtain and record the owner decision for F1 without weakening Product §5 by implication.
2. Fix F2 process-tree lock lifetime and add a descendant/contender regression.
3. Fix or explicitly sanitize the F3 fingerprint environment and add tests for effective build inputs/tool identities.
4. Run focused tests plus the required serial workspace/package/native ABI/platform qualification using the exact intended loader and candidate SDK. Preserve all receipts; do not infer qualification from the 914-pass engine library suite.
5. Keep RAG generation contract reconciliation in the separate RAG mission. Preserve it as distinct from external-agent answer/check orchestration; no RAG architecture change is part of this audit.
6. Only after these gates pass and the owner explicitly authorizes it, perform the qualified merge. This audit did not merge or push the branch.

See [`stage-2-core-audit.md`](stage-2-core-audit.md) for the bounded scope and source map.

## Appendix A — Full ignored-test source inventory

Each row is a source-level `#[ignore]` attribute at the pinned candidate; “ignored” does not imply the test is unreachable or unnecessary. Reasons below are abbreviated from the inline attribute.

| Source | Test | Inline reason class |
|---|---|---|
| [`crates/zg-engine/src/extraction/service.rs:516`](../../crates/zg-engine/src/extraction/service.rs#L516) | `measure_frozen_extraction_profile_fixture` | explicit fixture/environment required |
| [`crates/zg-engine/src/extraction/tests/rag_candidate/csharp_facts.rs:1494`](../../crates/zg-engine/src/extraction/tests/rag_candidate/csharp_facts.rs#L1494) | `real_hrm2_development_cases` | external HRM2/H7 fixtures or receipts |
| [`crates/zg-engine/src/extraction/tests/rag_candidate/expand.rs:736`](../../crates/zg-engine/src/extraction/tests/rag_candidate/expand.rs#L736) | `r4a_r4b_followup_experiments` | external HRM2/H7 fixtures or receipts |
| [`crates/zg-engine/src/extraction/tests/rag_candidate/expand.rs:1159`](../../crates/zg-engine/src/extraction/tests/rag_candidate/expand.rs#L1159) | `candidate_quality_pilot_against_frozen_b0` | external HRM2/H7 fixtures or receipts |
| [`crates/zg-engine/src/extraction/tests/rag_candidate/expand.rs:1663`](../../crates/zg-engine/src/extraction/tests/rag_candidate/expand.rs#L1663) | `h7_e1_typed_reference_closure` | external HRM2/H7 fixtures or receipts |
| [`crates/zg-engine/src/extraction/tests/rag_candidate/expand.rs:1954`](../../crates/zg-engine/src/extraction/tests/rag_candidate/expand.rs#L1954) | `h7_e1_external` | external HRM2/H7 fixtures or receipts |
| [`crates/zg-engine/src/extraction/tests/rag_candidate/expand.rs:2179`](../../crates/zg-engine/src/extraction/tests/rag_candidate/expand.rs#L2179) | `h7_resource_profile` | external HRM2/H7 fixtures or receipts |
| [`crates/zg-engine/src/extraction/tests/rag_candidate/expand.rs:2466`](../../crates/zg-engine/src/extraction/tests/rag_candidate/expand.rs#L2466) | `h7_e1r_compact` | external HRM2/H7 fixtures or receipts |
| [`crates/zg-engine/src/extraction/tests/rag_candidate/expand.rs:2567`](../../crates/zg-engine/src/extraction/tests/rag_candidate/expand.rs#L2567) | `h7_e1r_compact_external` | external HRM2/H7 fixtures or receipts |
| [`crates/zg-engine/src/extraction/tests/rag_candidate/sql_facts.rs:622`](../../crates/zg-engine/src/extraction/tests/rag_candidate/sql_facts.rs#L622) | `real_hrm2_sql_gate` | external HRM2/H7 fixtures or receipts |
| [`crates/zg-engine/src/models/backends/llama_cpp/model/tests.rs:168`](../../crates/zg-engine/src/models/backends/llama_cpp/model/tests.rs#L168) | `cached_embeddinggemma_cpu_handles_long_inputs_and_reuse` | real model cache / native backend / platform required |
| [`crates/zg-engine/src/models/backends/llama_cpp/model/tests.rs:175`](../../crates/zg-engine/src/models/backends/llama_cpp/model/tests.rs#L175) | `cached_embeddinggemma_cuda_handles_long_inputs_and_reuse` | real model cache / native backend / platform required |
| [`crates/zg-engine/src/models/backends/llama_cpp/model/tests.rs:267`](../../crates/zg-engine/src/models/backends/llama_cpp/model/tests.rs#L267) | `cached_embeddinggemma_runs_real_llama_cpp_inference` | real model cache / native backend / platform required |
| [`crates/zg-engine/src/models/backends/llama_cpp/model/tests.rs:351`](../../crates/zg-engine/src/models/backends/llama_cpp/model/tests.rs#L351) | `cached_embeddinggemma_uses_cuda` | real model cache / native backend / platform required |
| [`crates/zg-engine/src/models/backends/llama_cpp/model/tests.rs:410`](../../crates/zg-engine/src/models/backends/llama_cpp/model/tests.rs#L410) | `cached_embeddinggemma_uses_metal_and_supports_concurrency` | real model cache / native backend / platform required |
| [`crates/zg-engine/src/models/backends/llama_cpp/model/tests.rs:466`](../../crates/zg-engine/src/models/backends/llama_cpp/model/tests.rs#L466) | `cached_qwen3_runs_real_llama_cpp_inference` | real model cache / native backend / platform required |
| [`crates/zg-engine/src/models/backends/llama_cpp/model/tests.rs:500`](../../crates/zg-engine/src/models/backends/llama_cpp/model/tests.rs#L500) | `e8_vector_parity_profile` | real model cache / native backend / platform required |
| [`crates/zg-engine/src/models/backends/model2vec/model/tests.rs:779`](../../crates/zg-engine/src/models/backends/model2vec/model/tests.rs#L779) | `embed_microbench_separates_tokenize_and_pool` | manual or controlled probe |
| [`crates/zg-engine/src/models/backends/transformers/model/tests.rs:349`](../../crates/zg-engine/src/models/backends/transformers/model/tests.rs#L349) | `cached_minilm_runs_real_onnx_inference` | real model cache / native backend / platform required |
| [`crates/zg-engine/src/models/backends/transformers/model/tests.rs:501`](../../crates/zg-engine/src/models/backends/transformers/model/tests.rs#L501) | `cached_minilm_uses_cuda` | real model cache / native backend / platform required |
| [`crates/zg-engine/src/models/backends/transformers/model/tests.rs:541`](../../crates/zg-engine/src/models/backends/transformers/model/tests.rs#L541) | `cached_minilm_routes_metal_to_cpu_with_warning` | real model cache / native backend / platform required |
| [`crates/zg-engine/src/models/tests/catalog_main_oracle.rs:41`](../../crates/zg-engine/src/models/tests/catalog_main_oracle.rs#L41) | `print_current_catalog_fixture` | manual or controlled probe |
| [`crates/zg-engine/src/models/tests/model2vec_main_oracle.rs:26`](../../crates/zg-engine/src/models/tests/model2vec_main_oracle.rs#L26) | `model2vec_matches_the_main_typescript_vector_bit_for_bit` | pinned model download/cache required |
| [`crates/zg-engine/src/models/tests/model_layer_bench.rs:26`](../../crates/zg-engine/src/models/tests/model_layer_bench.rs#L26) | `model_layer_throughput` | manual or controlled probe |
| [`crates/zg-engine/src/models/tests/model_layer_bench.rs:311`](../../crates/zg-engine/src/models/tests/model_layer_bench.rs#L311) | `model_layer_fixed_workload` | manual or controlled probe |
| [`crates/zg-engine/src/models/tests/model_layer_bench.rs:419`](../../crates/zg-engine/src/models/tests/model_layer_bench.rs#L419) | `model_layer_semantic_sanity` | manual or controlled probe |
| [`crates/zg-engine/src/models/tests/real_model_smoke.rs:27`](../../crates/zg-engine/src/models/tests/real_model_smoke.rs#L27) | `selected_local_model_downloads_loads_and_embeds` | real model cache / native backend / platform required |
| [`crates/zg-engine/src/pipelines/indexed_search/pipeline/tests/rank_view_probe.rs:49`](../../crates/zg-engine/src/pipelines/indexed_search/pipeline/tests/rank_view_probe.rs#L49) | `rank_view_memory_probe` | manual or controlled probe |
| [`crates/zg-engine/src/pipelines/indexed_search/ranking/replay.rs:26`](../../crates/zg-engine/src/pipelines/indexed_search/ranking/replay.rs#L26) | `replay_rule_ablation` | explicit fixture/environment required |
| [`crates/zg-engine/src/storage/store/tables_tests.rs:310`](../../crates/zg-engine/src/storage/store/tables_tests.rs#L310) | `probe_bulk_writer_batch_sizes` | manual or controlled probe |
| [`crates/zg-engine/src/storage/store/tables_tests.rs:566`](../../crates/zg-engine/src/storage/store/tables_tests.rs#L566) | `f3_bulk_fts_midterm_flush_preserves_common_term_postings` | manual or controlled probe |
| [`crates/zg-engine/src/storage/store/tests.rs:2564`](../../crates/zg-engine/src/storage/store/tests.rs#L2564) | `scalar_optimize_releases_the_store_state_lock_for_readers` | waived native maintenance concurrency (upstream handle behavior) |
| [`crates/zg-engine/src/storage/store/tests.rs:2613`](../../crates/zg-engine/src/storage/store/tests.rs#L2613) | `scalar_optimize_allows_concurrent_writes_and_queries` | waived native maintenance concurrency (upstream handle behavior) |
| [`crates/zg-engine/src/storage/store/tests.rs:2673`](../../crates/zg-engine/src/storage/store/tests.rs#L2673) | `scalar_optimize_generation_change_preserves_marker` | waived native maintenance concurrency (upstream handle behavior) |
| [`crates/zg-engine/src/storage/store/tests.rs:2780`](../../crates/zg-engine/src/storage/store/tests.rs#L2780) | `close_race_before_maintenance_lease_preserves_recovery` | waived native maintenance concurrency (upstream handle behavior) |
| [`crates/zg-engine/src/storage/store/tests.rs:3077`](../../crates/zg-engine/src/storage/store/tests.rs#L3077) | `native_query_and_write_during_optimize_on_pinned_zvec` | waived native maintenance concurrency (upstream handle behavior) |
| [`crates/zg-engine/src/storage/store/tests.rs:3194`](../../crates/zg-engine/src/storage/store/tests.rs#L3194) | `e2_real_index_vector_equivalence` | manual or controlled probe |
| [`crates/zg-engine/src/workspace/read_session/tests.rs:625`](../../crates/zg-engine/src/workspace/read_session/tests.rs#L625) | `benchmark_warm_queries` | manual or controlled probe |
| [`crates/zg-engine/tests/round11_readonly_mmap.rs:90`](../../crates/zg-engine/tests/round11_readonly_mmap.rs#L90) | `readonly_mmap_query_does_not_change_native_index` | synthetic compatibility / candidate SDK required |
| [`crates/zg-engine/tests/round11_readonly_mmap.rs:325`](../../crates/zg-engine/tests/round11_readonly_mmap.rs#L325) | `hnsw_readonly_open_query_close_preserves_index_contents` | synthetic compatibility / candidate SDK required |
| [`crates/zg-engine/tests/round17_legacy_hnsw_readonly.rs:39`](../../crates/zg-engine/tests/round17_legacy_hnsw_readonly.rs#L39) | `seed_legacy_hnsw_fixture` | manual or controlled probe |
| [`crates/zg-engine/tests/round17_legacy_hnsw_readonly.rs:128`](../../crates/zg-engine/tests/round17_legacy_hnsw_readonly.rs#L128) | `read_only_open_query_close_legacy_hnsw` | manual or controlled probe |
| [`crates/zg-engine/tests/runtime_starvation.rs:164`](../../crates/zg-engine/tests/runtime_starvation.rs#L164) | `real_workspaces_co_resident` | real workspace fixtures required |
| [`crates/zg-llama-native/src/tests.rs:99`](../../crates/zg-llama-native/src/tests.rs#L99) | `real_cpu_plugin_ignores_gpu_override` | explicit fixture/environment required |


## Stage 3 final disposition — 2026-12-27

The complete Stage 3 report and qualification matrix are in [`stage-3-core-qualification-20261227.md`](stage-3-core-qualification-20261227.md). The evaluated implementation candidate is `f20d7b5502716e0d659131e400902e2ac20090a7`; this update does not grant merge approval.

- **F1 — remediated under the owner-selected contract.** Incremental indexing is in-place and owes recoverability plus eventual convergence, not prior-generation rollback. Full rebuild remains staged and atomically published. Serial workspace/WAL/crash tests pass on the final 0126 SDK; corruption and failed-recovery paths surface errors rather than success-shaped state.
- **F2 — remediated on Linux.** The preserved baseline reproductions show premature lock release after wrapper SIGTERM and SIGKILL while descendants remain. The candidate cache suite passes. Windows Job Object runtime behavior remains unqualified.
- **F3 — remediated.** Fingerprints include the omitted inherited build inputs, relevant tools and dependency contents; the final cache tests pass, including stable ccache configuration handling.
- **F4 — deferred to the separate RAG mission.** No RAG integration or product-scope expansion was made in Stage 3.

`bash scripts/check.sh` passed on the evaluated candidate: 1,678 Rust tests passed, 0 failed, 39 ignored; Node package checks passed 156, skipped 2. The current source inventory has 44 `#[ignore]` attributes. The two synthetic legacy-HNSW seed/read-only tests were run individually with the final SDK; the Round 11 pinned-SDK probes and unrelated model/GPU/manual research probes remain unrun.

The final 0126 SDK passed the Linux symbol/ABI, profile, cache and linkage checks. The matched global performance ABBA used the production Potion Code 16M v2 / Model2Vec CPU profile and default Flat on generated scratch workspaces. Wall time and PSS varied by run order while host I/O pressure rose; the same-Rust SDK isolation and same-SDK Rust isolation did not establish a stable causal speedup or regression. This evidence is insufficient for global performance qualification. The Stage 3 verdict is **NOT READY TO MERGE** until the performance/resource evidence is sufficient and Windows lock lifecycle is qualified. No push or merge occurred.
