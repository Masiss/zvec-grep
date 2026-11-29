# Continuation handoff — engine resource efficiency

**Prepared:** 2026-11-28 (Asia/Ho_Chi_Minh)

**Verdict:** `PARTIAL / OPERATION_BLOCKED` for release-build and integrated
candidate qualification. The investigation is substantial, but the mission's
acceptance criteria are not met. Resume only after disk is restored above the
frozen floor and guard.

## Immediate resume gate

Latest pre-documentation `df -B1` sample: **5,666,230,272 B free** on `/home`.
Frozen safety values remain:

- Hard floor: `10,737,418,240 B` (10 GiB).
- Abort guard: `11,005,853,696 B`.
- Scope: `MemoryMax=3,758,096,384 B`, `MemorySwapMax=0`, `CPUQuota=200%`,
  `TasksMax=256`.
- Candidate build plan expected up to 2,000,000,000 B of target artifacts,
  plus about 169 MB for a scratch index. Require **at least 13,500,000,000 B
  free (13.5 decimal GB)** before freezing the replacement build contract;
  sample again during the operation.

The available space fell from `12,995,420,160 B` just after task-index cleanup
to `5,666,230,272 B` without a campaign build or indexing run. The writer is
unknown. Do not inspect/signal/kill another workload or delete its data. Do not
run Cargo, indexing, or profiling below the hard floor. The user asked to resume
once disk is available; no more approval is needed for already authorized
scratch-only work within the fixed envelope.

Read-only `df` samples moved from `11,945,451,520 B` at `16:17 +07` to
`11,236,716,544 B` at `16:18 +07`. The latter is only `230,862,848 B` above
the abort guard and `2,263,283,456 B` below the 13.5-GB build preflight target.
Disk remains volatile; recheck and require the full `13,500,000,000 B` before
resuming.

## Current workspaces and source state

`git worktree list` currently shows four worktrees; do not create another or
remove any:

- `/home/masis/src/zvec-grep` — `main`, HEAD and `origin/main` at
  `7a2d1baf04f7cd39c7a49b1638272651e63dcd6d`; dirty source/report files from
  prior campaign work.
- `/home/masis/src/zvec-grep-rust-rag-20261126` —
  `work/recover-rag-evidence-20261126`, `088fa23`.
- `/home/masis/src/zvec-grep-rust-rag-potion-20261128` —
  `work/rag-potion-evidence-proposal-20261128`, `088fa23`.
- `/tmp/zvec-grep-indexing-perf-20261127` —
  `codex/indexing-perf-candidate-20261127`, base
  `7a2d1baf04f7cd39c7a49b1638272651e63dcd6d`, dirty/uncommitted candidate.

The isolated candidate contains both cgroup-aware native sizing and owned
per-file projection changes. Its nine relevant source hashes are frozen in
`.tmp/indexing-perf-20261127/receipts/owned-projection-test-v1/plan.json`; that
receipt—not the similar but hash-different files in the main worktree—is the
source identity for previous candidate tests/probes. No candidate release CLI
has been built. `.tmp/indexing-perf-20261127/rust-target-engine-candidate-v1`
was not created.

## Runtime and dataset provenance

- Baseline canonical-main CLI:
  `/home/masis/.cache/zvec-grep/index-engine-main-potion-20261127/runtime/bin/zg`,
  SHA-256
  `3f0cabec31197fd70edc08a1cf39ba1e317cb59efeb64fbfc7d537887b6a8c09`.
- Baseline production-bundle Zvec library:
  `/home/masis/.cache/zvec-grep/index-engine-main-potion-20261127/runtime/lib/libzvec_c_api.so`,
  SHA-256
  `5093c7d722304b0efaa7425f206456ca902dc377d5a0ae8056f1c5c010fe763e`.
  Diagnostic Zvec library used only by FTS source-profile experiments:
  `.tmp/indexing-perf-20261127/native-build-v2/lib/libzvec_c_api.so`, SHA-256
  `8a23cd71c211a8d7f53abe0295e684a6ee933e18e62bd4ec3daebd33a90e4401`.
  Native source commit/tree: `7b7532784a781e20541b4e315919e6abc6ff0ecb` /
  `727dad7e2aaecc0678f164fe212421df9d286f64` (Zvec 0.8.0).
- Potion CPU model `local/potion-code-16m-v2`, revision
  `e9d2a44ca6a05ac6685f3b23709ea57eb7352d5b`; model SHA-256
  `75cf7a6c2171b230ad19b1e7d8e0b1aee86da5a02af8e7cacedd9921d227623c`,
  tokenizer SHA-256
  `107bbdcbad4bff1d299b7a4c3a2fb17c52890688b7dd0e4c9deab79d3c4f3d45`;
  pinned model cache:
  `/home/masis/.cache/zvec-grep/core-acceptance-20261124/home/models`.
- ONNX Runtime: version 1.21.0, path
  `/home/masis/.cache/zvec-grep/index-engine-main-potion-20261127/runtime/lib/libonnxruntime.so.1`,
  SHA-256 `3c8181b339025dd18899916357e74290029722e1d5a5778b4071a733f813420d`.
- Frozen dataset archive SHA-256
  `7f4f06711bb19717dc68243b54b2d6d7c742bfa85b7b5dc3dfdd1dab053543ba` and
  source manifest SHA-256
  `caf7fac48e5d4c7efcc68c7f2d3aa139a2c7ed66e8752067cbcd970a1be930ba`.
  Prepared-workspace manifests: v1
  `a81faeef1fe70acf9e307ce0a700808a76169d51f46fcadf9a71b0115e98f4ad`; v2
  `2f0c843d6cdecab1c6c21fb04385b6f5859927fe9d7a36ffc6496ad252a32cc0`.
- Owned-projection test plan SHA-256:
  `ebb6d72982473b6f47c439c2ec37f50ece73ca492a70a0b5c9e68458d69c0932`.
  Its frozen plan is the source of truth for the nine modified-file hashes.

## Evidence that is complete

### FTS, source and runtime

- Frozen FTS v1: `receipts/fts-buffer-ab-v1/plan.json`; balanced two repeats
  each at 8 and 128 MiB; summary `fts-buffer-ab-v1/analysis-v1.json`.
- Frozen FTS v2: `receipts/fts-buffer-ab-v2/plan.json`; balanced
  128/32/32/128 MiB; summary `fts-buffer-ab-v2/analysis-v1.json`.
- Each run used canonical-main `zg` SHA
  `3f0cabec31197fd70edc08a1cf39ba1e317cb59efeb64fbfc7d537887b6a8c09`,
  Potion CPU model `local/potion-code-16m-v2`, the same frozen dataset and the
  same cgroup. The diagnostic native library SHA was
  `8a23cd71c211a8d7f53abe0295e684a6ee933e18e62bd4ec3daebd33a90e4401`; these
  timings are diagnostic, not clean production timing.
- v1 showed 128 MiB averaging 39.93 s versus 57.44 s at 8 MiB, with less CPU
  and higher memory. 8 MiB had up to four concurrent flushes and compactions.
- v2 showed a stable memory reduction for 32 MiB: mean cgroup peak 899 MiB vs
  1,230 MiB at 128 MiB; mean anonymous PSS 662 vs 969 MiB; mean simultaneous
  seven-CF memtables about 292 MiB lower. Mean wall favored 32 MiB, but paired
  timing directions reversed. Treat speed as **inconclusive**.
- All eight frozen lexical queries had exact top-10 identity, score, and trace
  parity across arms. This is not gold-recall or broad retrieval-quality
  qualification.
- Direct `mallinfo2` after FTS close showed about 68–69 MB live blocks but
  502 MB free arena at 32 MiB and 814 MB at 128 MiB. This supports native
  allocator retention after FTS close. It does not assign every byte to an
  allocation stack or prove all free bytes resident.
- Eight task-owned FTS scratch index trees were hashed and then removed. Their
  per-file hashes are in
  `receipts/fts-index-artifact-manifest-v1.json`; cleanup receipt is
  `receipts/fts-index-artifact-cleanup-v1.json`. Source workspaces, raw logs,
  samples, timelines, query outputs and receipts remain. The exact scratch
  roots were checked to contain no `authorization.json`; the main authorization
  file was neither read nor changed.

### Zvec native resource model

- Source confirms Zvec 0.8.0's cgroup helper reads mount-root controller files
  directly and falls back to host CPU/memory; it does not resolve the process
  membership/ancestor path. The candidate parser does. This is a real nested
  cgroup sizing mismatch, not a claim that the native memory budget is a hard
  cap.
- Native `GlobalResource` creates two global thread pools with the configured
  worker count and initializes a `MemoryLimitPool`. The latter accounts for
  selected vector-page/buffer/external-cache allocations, not all RSS and not
  FTS RocksDB memtables. It starts a cache evictor thread for a nonzero budget.
- Native `zvec_shutdown()` currently only clears an initialized flag; it does
  not destroy these global resources. The engine has no shutdown call at
  collection close, which is consistent with process-resident engine lifetime.
  The Rust wrapper's “releases all resources” docs do not match the C API
  implementation.
- Direct candidate host probe (not indexing) used current 20-CPU host session
  with unlimited memory/CPU quota: resolver reported memory override 0 and 20
  workers/pool; native init/shutdown passed, 42 threads and 29,100 KiB max RSS.
  The 2-CPU constrained init receipt accepted 3,006,477,107 B and 2 workers/pool
  with six threads. Both probes are init-only. Outcome hashes are in
  `receipts/cgroup-host-runtime-qual-v2/` and
  `receipts/cgroup-runtime-qual-v2/`.

### Existing engine candidate and speed reference

- Owned projection passes the previously run affected groups: 193 storage, 43
  indexing-pipeline, 10 cgroup-resource tests. The prior full run was 784 pass,
  11 fail, 28 ignored. Nine path-search failures came from a `TMPDIR` nested
  under the repo; two authorization fixture failures are unresolved. Do not
  rerun authorization tests until their side effects are understood.
- The ownership change consumes each `IndexedFragment` after its native `Doc`
  is formed, releasing the FTS string and FP32 vector earlier. It still
  materializes all per-file `Doc`s before deleting/replacing old rows. RSS and
  throughput impact are unmeasured.
- Prior native profile found 18.605 s fragment optimize with 14.835 s serial
  `CreateVectorIndexTask`/Proxima merge on one segment. This is HNSW/Proxima
  dominated for that workload only; no multi-segment FTS `ReduceFts` attribution
  is available.
- Model source indicates one cached runtime by default and a 15-minute idle
  timeout with lease/active-embedding checks. ONNX environment stays
  process-global across model eviction/reload. No matched idle-after-eviction,
  repeated-operation, or multi-workspace PSS run exists. The 0.9-GiB idle-PSS
  and ~4-GiB-with-swap observations have different runtime identities.

## Build plan state — do not run v1

`.tmp/indexing-perf-20261127/receipts/engine-candidate-build-v1/plan.json` is
frozen at SHA-256
`e9b44dfe5473a2fc4a46330d70762ef9bd28009385986cd86f9be316caa8f2af`; no build
was launched. A read-through found its watchdog calls blocking `read1()` on the
Cargo output pipe, which can stop disk sampling while Cargo is quiet. Preserve
v1; when disk is restored, create v2 with stdout/stderr redirected to a file
and an independent periodic disk sampler/process-group guard. Keep target under
`.tmp`, use offline/locked Cargo, 2 jobs, no debug/incremental artifacts, and
preserve baseline native library/model/runtime identities. No install or
production change is authorized.

## Exact next authorized sequence

1. Wait for user-provided disk restoration; read `df -B1` and require at least
   13,500,000,000 B free (13.5 decimal GB) with the original hard floor and
   abort guard intact.
2. Create a new versioned guarded build plan (do not edit v1), build the isolated
   release CLI into `.tmp`, then verify its binary/build-info and dynamic
   linkage. If the disk watcher trips, preserve the partial receipt and do not
   retry without a new preflight.
3. Freeze a matched baseline/candidate scratch indexing plan before viewing
   results. Use the same Potion model, source manifest, concurrency, chunking,
   direct indexing path and cgroup. Repeat balanced arms enough to distinguish
   noise; capture wall/CPU, RSS/PSS/anonymous, cgroup peak/current, storage
   bytes, counts, integrity, and the frozen lexical parity queries.
4. Run relevant candidate correctness checks only with safe fixture roots; do
   not rerun authorization tests. Qualify repeated operation, idle after the
   15-minute model eviction (or clearly label any test-only timeout override),
   multiple workspaces, and next cold/warm query/index behavior.
5. Report integrated candidate versus baseline and retain NO_GO for any
   candidate without measured benefit or with a correctness/resource
   regression. Do not merge, install, release, deploy, reindex production, or
   change defaults/native library without the specified owner authorization.

For a fuller source and metric discussion, see the 2026-11-28 addendum in
`rust/docs/index-engine-native-resource-followup-20261127.md`. This handoff is a
resume checkpoint, not a completion statement.
