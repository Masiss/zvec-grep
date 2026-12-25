# Stage 1 Convergence — Integrated Core Closeout (2026-12-25)

## Decision

**Engine-core Stage 1 convergence is complete and the candidate is ready for an independent core audit. This is not a whole-application performance qualification.** No single run measured indexing, incremental maintenance, and query together in one daemon/application lifecycle. The query A/B calls `ZvecGrep::context` from an `zg-engine` test against the real read-only Ricons index; full indexing and the one-file incremental update call `ZvecGrep::index` against generated synthetic source in temporary directories. No daemon/API/UI/client/network path was included. The audit has not started. No formal qualification, RAG, merge, push, production install, or production mutation was performed.

The remaining dominant query work is the exact Flat search itself. Lowering its recall depth changes the result set; no safe, material alternative to searching the 20 disjoint vector indexes was established. The major avoidable work found in scalar fetch/materialization and IPC residency was reduced and the integrated query candidate now has a repeated end-to-end win against the pre-campaign baseline. The remaining experiments were either rejected for correctness/performance or bounded as no-go; no unprocessed candidate with demonstrated material upside remains.

## Baseline and final candidate

| Arm | Rust source | Runtime test binary SHA-256 | Native SDK / C API SHA-256 |
|---|---|---|---|
| Baseline | `cd1dd5a2b0da82654a9aeafee2c0495cfb443d27` | `caf59e385d4195b9c40997dbe8477a81e7438ade53f1e3dcc33f0a4c3879196b` | Round26 `56d6ea125e10fa3c418045d49941cfc30de4e57ba731cf7fc187d9c41bf53bbe` |
| Final candidate | `3db4a6eb1f48a23191e576d8b9b3633f1468a705` | `1b9feafc62bc53903f270ebf862fed67a981e30cbdb4500cd8a767c325f5faff` | Round62 `4f167fe25f177fb0b0ebfb4ab80bbe90f1461b8dfbd569dc0bdbcac0126f996f` |

The integrated delta contains the accepted read/query changes through native patch `0120` and Rust checkpoint `3db4a6eb` (including deferred scalar top-k fetch, sparse IPC access, and selected-row materialization). No accepted source change was made in this closeout. The experimental `0121` heap precheck was removed from the active patch stack and archived as a no-go; see `receipts/0125-indexdocumentheap-fast-reject-20261225/`.

## Integrated query benchmark

The canonical read-only workload was `pdf export controller`, returning 10 results. Baseline/candidate test and SDK identities above were pinned. Each mode had two measured 4-second runs in balanced order after both arms were warmed. `cache-on` means the engine's read-session cache; OS page cache was warm for both modes. The query runner had indexing and freshness refresh disabled. Measured runs showed zero process `read_bytes` after warmup.

| Read-session mode | Baseline run p50s | Candidate run p50s | Median p50 | Change | Median CPU/query | Median peak PSS |
|---|---:|---:|---:|---:|---:|---:|
| off | 251.8, 232.8 ms | 221.1, 208.3 ms | 242.3 → 214.7 ms | **−11.4%** | 756 → 732 ms (**−3.2%**) | 1,537 → 1,488 MiB |
| on | 46.6, 46.8 ms | 29.8, 34.8 ms | 46.7 → 32.3 ms | **−30.8%** | 285 → 219 ms (**−23.1%**) | 1,457 → 1,213 MiB |

Each candidate run returned 10 hits and the expected first-result SHA-256 `f45455b370e196109f77ea5ce68d427a371fb0c9a6b5fa8f1c197742ef50b9ec`. Query counts per run were 13/14 vs. 15/15 with cache off, and 38/38 vs. 46/43 with cache on. First-query p50 was 397.5 → 356.7 ms with cache off and 342.6 → 331.2 ms with cache on. The main repeat-query gains are therefore not just a first-open effect.

### Targeted-cold I/O and latency

A separate ABBA cache-off test evicted exactly 51 existing canonical files before each arm: 20 Flat-vector files plus 31 previously selected scalar IPC files, totaling 1,983,020,534 bytes. `mincore` reported zero resident bytes before each query. This is **targeted-cold**, not a claim that the entire machine or index was cold.

| Run | First query | Run p50 | Process read bytes (sample max) | `time` filesystem input blocks | Targeted files resident after query | Ordered result SHA |
|---|---:|---:|---:|---:|---:|---|
| Baseline A1 | 1,529.5 ms | 368.2 ms | 1,827.4 MiB | 3,742,616 | 1,891.2 MiB | expected |
| Candidate B1 | 920.5 ms | 312.1 ms | 377.7 MiB | 773,600 | 436.1 MiB | expected |
| Candidate B2 | 735.9 ms | 246.7 ms | 372.3 MiB | 762,464 | 436.1 MiB | expected |
| Baseline A2 | 1,567.5 ms | 246.2 ms | 1,827.4 MiB | 3,742,616 | not captured after runner stopped on hash check | alternate once |

Across the two runs per arm, median first-query latency was **1,548.5 → 828.2 ms (−46.5%)** and median run p50 was **307.2 → 279.4 ms (−9.1%)**. Candidate process reads were about 375 MiB versus 1,827 MiB in baseline (about **79.5% lower**); targeted post-query residency was 436 MiB versus 1,891 MiB in baseline A1. These are observed process/file-system counters after explicit page-cache eviction, not extrapolations from projected buffer lengths.

One baseline run emitted a different order-sensitive first-result hash (`a5bef9…64847`); all its queries still returned 10 hits and the test itself passed, but the runner correctly marked parity as failed. The raw result was not retained. A privacy-preserving follow-up computed per-item serialized hashes, sorted before hashing: four additional targeted-cold baseline/candidate runs all returned the expected ordered hash, and all four had the same unordered item-set hash `bdb945ade1407e9db7122dd7f64f2d920917549c36414e8edd4f49827d541ead` (10 items). This points to a non-repeatable ordering variation rather than changed membership, but the original mismatch cannot be reconstructed from the intentionally discarded raw output; keep this caveat visible.

The query batch's before/after metadata inventory (relative path, inode, size, mtime, ctime, mode) had identical SHA-256 `1783a38c56fff2b2506989c69423fafb96bd950440ef554b0c2e2367ef7b5b85`; the diff was empty. The query runner used skip-index/no-refresh settings. No canonical data/index was cloned, copied, or written.

Raw receipts: `receipts/0126-integrated-e2e-20261225/query-runs/`, `cold-targeted/`, and `cold-targeted-hashonly-verified/`.

## Full indexing and incremental maintenance

To avoid copying canonical data, a synthetic test generated a temporary workspace under `.tmp/` and let the test clean its index on exit. The corpus was 240 generated source files / 38,400 entities; a one-file edit changed 160 entities. Four runs per arm were made in alternating order. All runs indexed 240 files without failures and all edits modified exactly one file without failures.

| Measurement | Baseline range / median | Candidate range / median | Interpretation |
|---|---:|---:|---|
| Initial synthetic build | 2.421–4.567 s / 2.807 s | 2.494–4.310 s / 2.799 s | effectively tied; substantial host/workload spread, no speedup claim |
| One-file update | 346–490 ms / 395.5 ms | 376–890 ms / 498 ms | noisy and overlapping; two candidate outliers, so no reliable improvement or regression attribution |

A paired stage-level diagnostic in the same generated workload measured update wall at 376 ms candidate vs. 388 ms baseline. Candidate `index_optimize` was 78 vs. 100 ms, fragment flush 52 vs. 70 ms, and scalar flush 24 vs. 28 ms; streaming/commit were close (156/146 vs. 152/143 ms). Other single-run update timings varied substantially. Host I/O PSI was elevated during some of the synthetic runs. **Do not claim an incremental-maintenance speedup or hide the candidate outliers.** No write-path change was made in this closeout, and the existing per-file-seal candidate remains rejected; production-scale incremental maintenance is still a limitation for an audit/qualification, not an open optimization with demonstrated safe upside.

The synthetic probe diff and all time/host logs are in `receipts/0126-integrated-e2e-20261225/synthetic-ingest/` and `receipts/0126-integrated-e2e-20261225/probes/`.

## Findings, accepted work, and no-go decisions

### Accepted in the integrated candidate

- **Scalar fetch after global top-k:** fetch/materialize only globally selected candidates; scalar row fetch fell about 11× in the campaign. Exact first-result hashes and hit counts were preserved in the integrated query runs.
- **Sparse IPC row access and ownership:** avoid full IPC body copies for selected-row fetch and move uniquely owned result payloads. Targeted-cold read bytes/residency above provide end-to-end evidence for the combined stack, not per-patch attribution.
- **Row-count metadata:** read the already-present RecordBatch length instead of loading a body just to count rows.
- **Scoped mmap advice and conservative subpage behavior:** retained as part of the measured stack; this report does not claim an isolated win for each advice patch.
- **Freshness prefilter (earlier Stage 1 work):** prior `RefreshPolicy::Wait` probe reduced wrapped `includes_file` work from about 240 to 102 ms per 52,725 calls and full probe from about 480–507 to 395–408 ms (17–20%) under host load. The raw filesystem metadata-walk floor remains about 190–200 ms for ~56k files. This predates the `cd1dd5a2` query baseline and is not attributed to the query A/B.

### Rejected or bounded

- **0121 `IndexDocumentHeap` full-heap fast reject:** native focused tests passed 5/5, including ties, threshold equality, indexed overload, and NaN. But isolated 2-run warm cache-off p50 was 237.4 → 240.7 ms (slightly slower); cache-on was 34.45 → 34.4 ms (no change). Targeted-cold p50 was directionally 239.3 → 222.5 ms, but pair ordering crossed and first-query latency was not consistent. No repeatable normal cache-on end-to-end benefit; remove from active patches. Exact patch SHA-256 `b18738f4a27b968dc23e9dc8b40dcf179aa5f1b8f6ca683bc8839526136417cb` is preserved in the 0125 receipt.
- **Recall depth below 200:** depths 50/100/150 changed the exact first-result hash. Keep 200 for this contract; latency alone is not a reason to reduce it.
- **Eager per-file native seal (B2):** one valid synthetic pair isolated files but increased whole-probe wall 2.238 → 3.223 s and initial build 0.936 → 2.065 s, for a one-file update saving only 1.100 → 0.913 s. Reject this sealing strategy; do not infer that all future maintenance-locality approaches are impossible.
- **Separate direct dense-docid variant beyond the existing 0111 range path, hit-only owner-map, and payload-projection experiments:** not promoted without matched parity and benefit evidence; no such candidate remains in the active patch stack.
- **Batch-64 and Flat-distance representation variants:** no matched E2E gain; reverted/parked. Do not restart broad Flat representation tuning without a declared measurable target.

## Remaining core costs and limits

- Exact Flat scan: 676,984 vectors across 20 distinct indexes. The 0115 trace observed ~5.98 ms total `Collection::Open` span and ~403.8 MiB of vector-index mappings over a ~45 ms event span; these nested/mmap spans are not additive physical-I/O measurements. The large semantic search remains required by exact retrieval. Lower recall depth failed result parity.
- Result loading and scalar hydration were major avoidable amplifiers; late fetch and zero-copy selected-row paths now remove most of that work. The remaining query cost is exact search plus required result hydration, not a proven general-purpose scan bound.
- Freshness still pays the OS stat walk floor unless a watcher-backed proof is introduced. No watcher or freshness-contract change was made.
- Full production indexing and production-scale incremental updates were not run: canonical index/data copying or mutation is forbidden. The synthetic full-build/update test is bounded evidence, not a substitute for production qualification.
- Warm A/B used two independent measured runs per arm; targeted-cold used two per arm plus four hash-only parity follow-ups. Host had a persistent ~108% CPU daemon and browser activity; memory/CPU/I/O PSI and process telemetry are preserved. Treat percentages as repeated local evidence, not cross-host qualification.

## Verification and cleanup

- Final Round62 native patch-stack stamp check and `native/verify.sh` passed after removing 0121.
- 0121 focused native test: 5/5 passed; it was rejected on performance evidence, not correctness.
- Every valid integrated query arm returned 10 hits; the one ordered-hash anomaly and its follow-up are documented above.
- Synthetic initial-index/update probes passed their count/failure assertions; temporary generated workspaces were removed.
- No canonical content was modified; metadata before/after was identical for the integrated query batch.
- Temporary baseline worktree, 0121 build/source outputs, and temporary test binaries were removed after their hashes/logs were preserved. Available disk space increased by about 1.30 GB (25.29 → 26.59 GB). Active Round26 baseline and Round62 final SDKs, receipts, and research tools were retained.
- Full workspace tests and formal performance qualification were intentionally not run. The independent core audit is the next separate activity, not part of this Stage 1 work.
