# Subsystem: Models and Artifacts

Sources of truth: [`PRODUCT.md`](../../../PRODUCT.md), [`ARCHITECTURE.md`](../../../ARCHITECTURE.md), [`ENGINEERING.md`](../../../ENGINEERING.md). Current implementation: `zg-engine` models catalog/artifacts/runtime modules, with native bridges in `zg-llama-native`, `zvec-rust`, external Model2Vec/ORT/llama.cpp integrations.

## Purpose

Own model catalog identity, artifact verification/cache, embedding runtime reuse/leases and teardown so indexing/retrieval never manage model files/native runtime handles directly. The current core has no answer-generation operation; model backend availability does not imply generation capability.

## Responsibilities

- Define/validate model catalog entries: reference/name, runtime family (Model2Vec, Transformers/ONNX Runtime, llama.cpp/GGUF), dimensions, artifact metadata/verification, optional platform/device requirements.
- Resolve explicit model selection/defaults from configuration/request and preserve model/embedding identity in index compatibility.
- Manage per-user artifact cache: download/copy only when explicitly needed/authorized, verify integrity/identity, lock per entry, atomically install, reuse offline once verified, clean partial failures.
- Own `ModelRuntimeManager` per engine/`ZvecGrep` instance: lazily create backends keyed by model config/credential fingerprint/endpoint/cache/device/concurrency limit, count leases, reuse active runtimes, bound idle timeout/capacity, apply embedding batch/compute concurrency admission, release on idle/shutdown.
- Execute batched document/query embeddings through engine-owned handles, mapping native/runtime errors to typed engine failures and cooperating with cancellation/progress.
- Enforce local-vs-remote authorization/credential boundaries before network use.

## Non-responsibilities

- Does not choose ranking/retrieval routes, chunk boundaries, workspace scan policy, or writer admission/publication.
- Does not download/load models for irrelevant lexical/status/no-op requests; model use is lazy and explicit/policy-driven.
- Does not expose artifact paths/native library paths/raw handles through public engine/transport contracts.
- Does not silently switch model/runtime/device when a requested capability fails.

## Dependencies and ownership

- Depends on engine authorization/config/observability, filesystem/network under policy, and native backend bridges (`zg-llama-native`, model libraries).
- **Owned runtime state:** cached `ModelRuntimeEntry` with counted `ModelRuntimeLease`s, active-embedding/batch admission semaphores, idle timestamps/manager maintenance thread; leases may be held by `WriterSession` or query calls. Idle eviction never drops an active lease; active-lease count/embedding counters are inspectable internally.
- **Owned artifact state:** verified files/cache + per-entry download/install locks; durable/user-level and separate from workspace `.zvec-grep` and index writer/reader locks.
- Callers request model operations via engine services; they do not construct model paths/native handles or hold artifact locks. Native bridge crates do not depend on engine policy.

## Data flow and algorithms

1. **Select:** resolve model reference/default and required capability/dimensions from config/request; validate catalog entry; unknown/incompatible model returns actionable error.
2. **Ensure artifact:** compute artifact identity/cache path; acquire per-entry lock; reuse verified artifact if valid. Otherwise download/acquire under authorization, verify expected identity/hash, extract/stage and atomically install; failure removes only unreferenced partial files without invalidating valid entries.
3. **Acquire runtime lease:** build runtime key from model reference/config, credential fingerprint, endpoint, cache dir, device, and local concurrency. Reuse matching idle/active runtime via counted lease; otherwise load verified artifact on appropriate worker context and cache according to capacity policy. Loading failure destroys partial native resources.
4. **Execute:** batch content/query inputs under model concurrency/batch admission; run backend on blocking/worker context; check cancellation between batches; validate dimensions/finite outputs; return vectors and keep the lease until the caller finishes.
5. **Release/maintenance:** drop lease updates count/idle timestamp; background/idle cleanup evicts unused entries past timeout or over capacity, closing backends/native handles; `ZvecGrep::close`/shutdown clears leases/caches and joins maintenance.

## Invariants

- Model/embedding identity (reference/config/dimensions/runtime family as applicable) is verifiable against index requirements; incompatible index/model use fails explicitly/requires rebuild rather than mixing vectors.
- Only verified complete artifacts are used; cache instance locking prevents duplicate concurrent installs/corruption; credentials fingerprinted, never logged/embedded in cache/query metadata.
- Runtime reuse respects key compatibility and counted leases; shared runtimes keep active batch/embedding concurrency bounded; mismatched endpoints/devices/limits do not share one backend silently.
- Runtime initialization is lazy/bounded: direct lexical/non-model paths do not initialize/download/load; idle/capacity policies are bounded; close/shutdown releases native resources deterministically.
- CPU/GPU/device selection and fallback follow explicit config/runtime capability; no silent behavior violating requested backend/device or authorization.
- Model/index operations use separate lock domains; model runtime leases and artifact locks are not workspace writer/read-cache locks.

## Failure semantics

- Unknown/unsupported model/catalog entry → typed invalid/unavailable model error; configuration remains unchanged.
- Missing/corrupt/hash-mismatched artifact or offline uncached request → verification/unavailable error; partial install cleaned, valid cached entries preserved.
- Authorization denied/revoked/missing credentials → typed authorization/capability error before download/embedding network call.
- Runtime load/OOM/dimension/non-finite output/native error → typed model/runtime error, partial resources released. For indexing, outcome follows indexing path: rebuild failure preserves prior published index; incremental failure may leave partial native rows/WAL recovered/converged later; query returns error without fabricating results.
- Cancellation/shutdown → stop batches/waits cooperatively, drop leases/close idle runtimes, preserve verified artifacts; incomplete downloads/partial native loads cleaned/recoverable.
- Missing platform/DLL/CUDA runtime → clear capability error without unwinding across FFI.

## Design constraints and preserved simplifications

- Keep runtime manager per engine instance with counted leases/capacity/idle lifespan; do not move to per-request loading/downloading or duplicate caches in daemon/CLI/MCP. Avoid merging runtime cache with workspace index admission—they protect different resources.
- Preserve credential fingerprint/keyed compatibility and artifact verify-before-use; never cache/reuse runtimes across mismatched credential/endpoint/device/limit configuration.
- Preserve lazy initialization and concurrency admission (model/backend-specific limits); avoid speculative model loads or batch-size expansion without qualification.
- Preserve FP16/scratch/batch reuse owned by storage/model boundaries rather than adding copies/conversion layers; runtime lease and embedding counters guide lifecycle.
- Project knowledge references: `docs/e4-embedding-selection-20261113.md`, `docs/e8-embedding-acceleration-20261114.md`, `docs/e8p1-vulkan-hardening-20261114.md`, `docs/e8p2-integration-20261115.md`, native/model benchmark evidence under `docs/release/`/`research/m4-native/` where relevant.

## Verification requirements

- Unit tests: catalog/default resolution, key compatibility (credential fingerprint/endpoint/device/limit), dimension/finite validation, unknown/invalid model errors.
- Artifact cache tests with temp/cache dirs: download/verify/hash mismatch/atomic install/partial cleanup/concurrent lock contention/offline reuse.
- Runtime lifecycle tests: lazy init, lease counting, share/reuse, idle timeout/capacity eviction with active leases, active embedding concurrency, close/shutdown, cancellation, error cleanup.
- Indexing/query integration: rebuild vs incremental model failure semantics, index/embedding identity mismatch and missing capability on semantic routes; ensure direct lexical/FTS-only query and no-op paths do not initialize models. Generation and agent orchestration are external responsibilities.
- Real-model qualification for Model2Vec CPU, ORT/Transformers, llama.cpp and CUDA when affected via existing qualified workflow; record model/cache/runtime evidence, don't substitute fake unit tests for required real-boundary checks.
- Security tests: redaction, authorization gating before download/network, malicious artifact metadata/path handling.
