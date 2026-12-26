# Verification Specification

Sources of truth: [`PRODUCT.md`](../../PRODUCT.md) and [`DESIGN.md`](../../DESIGN.md) for acceptance behavior, [`ARCHITECTURE.md`](../../ARCHITECTURE.md) for changed boundaries, [`ENGINEERING.md`](../../ENGINEERING.md) for verification obligations, and [`PERFORMANCE.md`](../../PERFORMANCE.md) for measurement interpretation. Practical tooling: `scripts/check.sh`, workspace tests, `compat/`, `benchmarks/`, `native/`, `.github/workflows/bin.yml`, and package/native validation scripts.

## 1. Principles

- Verify the real boundary changed; unit tests alone do not establish persistence recovery, native/FFI safety, GPU/runtime behavior, transport compatibility, or resource claims.
- Prefer focused tests during development; run the comprehensive workspace check at completion. Do not weaken/skip tests or acceptance gates to get PASS.
- Verification evidence must match the code actually tested. Note ignored/blocked tests, environment constraints, host noise, and unverified claims explicitly.
- Use existing qualified infrastructure and caches; do not repeat expensive qualification unless affected or required. No release/publish/install operations outside authorization.

## 2. Verification layers

| Layer | Covers | Typical means |
|---|---|---|
| Unit/module | Pure domain rules, parsing/ranking/extraction helpers, error mapping, config precedence | `cargo test -p ...` module tests, property/fixture cases |
| Integration (Rust/workspace) | Engine operations on temp workspaces, index persistence/recovery, context/ranking, models with fixtures, daemon/CLI/MCP flows | Workspace test binaries; serial execution where process-wide native locks require it |
| Contract/compat | Public engine API, JSON/MCP schemas, daemon protocol, CLI machine output, config/auth/persisted schema compatibility | Typed round-trip tests, `compat/` fixtures, golden/schema tests |
| Concurrency/recovery | One-writer ownership, readers during refresh, full-build publication recovery, incremental WAL recovery plus later convergence, daemon restart/job loss, lock cleanup | Multi-process/thread integration tests, fault injection, temporary workspaces |
| Native SDK/FFI | Pinned zvec build, ABI/handle behavior, storage/native lifecycle | `native/build.sh`, `native/verify.sh`, native/C API tests, documented container/toolchain |
| Real model/runtime | Model2Vec CPU, ORT/Transformers, llama.cpp CPU/GPU, authorization/network paths | Ignored real-model tests via CI/manual qualified workflow, recorded model/cache/runtime evidence |
| Packaging/release scripts | Launcher/npm/package assembly, ORT runtime staging, linkage/ABI, CLI smoke | Package workflows, scripts tests (e.g. npm local/meta/install), platform baseline images |
| Resource/performance | Startup/cold search, refresh throughput, memory/retained state, native call/allocator behavior | Frozen dataset/input, paired measurements, resource counters/receipts per section 4 |
| Documentation/static analysis | Links/commands consistency, architecture debt findings | Link/check scripts, `deslop-please` where requested/structural moves |

## 3. Comprehensive workspace check

- `bash scripts/check.sh` is the standard comprehensive repository gate; it runs formatting/check/clippy policy/tests/doc/hygiene checks as configured. Its exact steps are defined by the script/CI and must remain consistent with this specification and `CONTRIBUTING.md`.
- Workspace tests use serialized harness/process rules where native leases or shared state require it (CI nextest isolation vs local single-thread harness); do not parallelize in ways that invalidate lease assumptions.
- Real-model ignored tests and native qualifications are required when the changed path crosses those boundaries; otherwise report them as not run/not affected. CI workflow (`Bin CI`) is the single authoritative workspace/real-model CI entry; native/package workflows cover separate qualification where documented.
- Keep test failures visible: no test filtering/allow-listing to hide regressions, no overwriting stale expected values without verifying intentional contract changes, no pretending unrelated environment failures are product success.

## 4. Performance/resource verification protocol

When execution path, resource lifetime, batch/lock scope, startup, native/model calls, or memory behavior changes:

1. Define the question and metric(s): wall time, CPU, peak/retained memory/RSS/PSS, allocator/counts, native calls, queue depth, startup bytes/ms, etc. State what is meaningful for the change.
2. Freeze input/dataset/model/index state and identify build/toolchain/host/kernel/affinity and other workload. Record repository commit/working tree state.
3. Inspect and record host resource/process state immediately before/after measurement (load, memory/swap, pressure, CPU affinity, competing heavy processes). Minimize runs; use paired baseline/candidate measurement under comparable conditions when proving a difference.
4. Preserve raw logs and summary receipts/hashes under task-specific external cache, not repository source/artifacts. Record failures and noisy/outlier conditions rather than hiding them.
5. Report measured values vs estimates clearly. A single run or noisy-host comparison is evidence, not a guaranteed speedup; do not claim optimization without a meaningful baseline/candidate delta. If an expensive qualified benchmark already recorded wall time/manifest, do not rerun solely for vanity; record the gap.
6. Check resource cleanup/lifetime directly where relevant (e.g., retained memory after drop/idle, runtime eviction, temp/staging cleanup, FD/native handle release).

## 5. Failure/limitation reporting

Final verification reports distinguish:

- **Passed** with exact command/scope/evidence;
- **Failed** with preserved output/root cause and fix/retest status;
- **Not run / not applicable** with rationale (e.g., no GPU hardware, native path unchanged);
- **Environment-blocked** with required recovery/toolchain;
- **Known limitation** carried as documented debt/decision.

Do not equate code compilation or unit-test PASS with native/real-model qualification, packaged artifact success, production readiness, or performance improvement unless those were actually evaluated.
