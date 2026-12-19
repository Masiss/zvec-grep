# Subsystem: Models and Artifacts

Sources of truth: [`PRODUCT.md`](../../../PRODUCT.md), [`ARCHITECTURE.md`](../../../ARCHITECTURE.md), [`ENGINEERING.md`](../../../ENGINEERING.md). Current implementation: `zg-engine` models catalog/artifacts/runtime modules, with native bridges in `zg-llama-native`, `zvec-rust`, and external Model2Vec/ORT/llama.cpp integrations.

## Purpose

Own the lifecycle of embedding and optional generation models: catalog identity, artifact acquisition/verification, runtime instance reuse, execution, and teardown, so retrieval/indexing never manages model files or native handles directly.

## Responsibilities

- Define/validate the model catalog: model reference/name, runtime family (Model2Vec, Transformers/ONNX Runtime, llama.cpp/GGUF), dimensions, artifact metadata/verification, and optional platform/runtime requirements.
- Resolve explicit model selection/defaults according to configuration and preserve embedding identity in index compatibility checks.
- Manage model artifacts in user cache: download/copy when authorized and needed, verify integrity/expected identity, lock per entry, install atomically, reuse offline once verified, and clean partial failures.
- Instantiate backends lazily; cache/reuse runtime instances with bounded capacity/lifetime; enforce compute-thread/concurrency controls and cancellation.
- Provide batched embedding execution and optional generation calls through engine-owned handles, converting native/runtime errors into typed engine failures.
- Enforce local-vs-remote authorization and credential boundaries for remote-capable embedding providers before network/model work.

## Non-responsibilities

- Does not decide retrieval ranking, chunk boundaries, index row/layout structure, or workspace scan rules.
- Does not download artifacts implicitly during unrelated lexical/status operations; model use must be required by the operation/policy.
- Does not expose native library paths, raw FFI handles, or backend-specific config through public engine/transport APIs.
- Does not silently switch runtime/model architecture when a requested backend/hardware capability is unavailable.

## Dependencies and ownership

- Depends on engine authorization/config/observability, filesystem/network facilities under explicit policy, and native/model bridge crates/modules.
- Owned runtime manager: live backend instances/leases, compute limits, idle cleanup, in-flight embedding batches.
- Owned artifact manager: cache paths/locks, verification state, download/extraction.
- Callers (indexing/query/RAG) request model operations via engine services; they do not load libraries or construct model paths themselves. Native crates must not depend on engine policy.

## Data flow and algorithms

1. **Selection:** resolve model reference/default and required capability (embedding dimensions, runtime family) from configuration/request. Validate against catalog; unknown model is an actionable error.
2. **Artifact ensure:** compute cache entry identity from catalog reference/revision; acquire per-entry lock; if valid verified artifact exists, reuse without network. Otherwise acquire/download under authorization, verify expected hashes/metadata, extract/place atomically, fsync/rename as required, and mark verified. Failure removes/unlinks incomplete partial files without invalidating existing verified entries.
3. **Runtime acquire:** check reusable idle instance matching model/options/device; otherwise load backend (ORT session, llama.cpp context, Model2Vec model) against verified artifact, applying compute-thread/device policy. Loading failures clean up partially constructed native resources.
4. **Execute:** batch inputs to configured bounded size; call backend on appropriate blocking/worker context; check cancellation between batches; validate output dimensions/finite values as defined; returns vectors/generated output.
5. **Release:** return lease/reference to manager; idle instances expire under bounded TTL/capacity or explicit shutdown; runtime memory/native resources drop deterministically.

## Invariants

- Model identity/embedding configuration used to build an index is verifiable at read/refresh time; incompatible changes are explicit errors/rebuild requirements, not mixed vectors.
- Only verified complete artifacts are used; cache paths are user-scoped/shared safely, never workspace-content-dependent.
- Runtime/model initialization is lazy and bounded; lexical/non-model paths do not trigger downloads or loads.
- Credentials/authorization are checked before network requests; secrets never appear in artifact URLs/logs/errors/persisted cache metadata.
- Model backends are not assumed thread-safe beyond their wrapper contract; sharing/concurrency is restricted by engine runtime ownership.
- CPU fallback/device selection follows explicit options/runtime capability; no silent behavior that violates a caller's requested device or evidence contract.

## Failure semantics

- Unknown/unsupported model or runtime family → typed invalid/unavailable model error; list actionable remediation where safe.
- Missing/corrupt/hash-mismatched artifact → verification failure; quarantine/remove partial, never use unverified bytes. Offline mode with uncached artifact reports unavailable.
- Authorization denied/revoked/missing credentials → typed authorization/capability error before download/inference.
- Runtime load/OOM/dimension/finite-output failure → typed runtime/model error; release partial resources; do not corrupt index publication (indexing preserves previous generation).
- Cancellation → abort batches/waits cooperatively, release runtime lease; artifact downloads may resume safely on next attempt without corrupting cache.
- Platform/library missing (e.g., CUDA runtime) → clear capability error; no crash across FFI boundary.

## Verification requirements

- Catalog resolution/default/identity tests; dimension/finite-output validation; unknown model/config errors.
- Artifact cache tests with temporary cache: verification success/failure, atomic install, cleanup of partial files, concurrent lock contention, offline reuse, corruption detection.
- Runtime lifecycle tests: lazy init, reuse, idle eviction/shutdown, concurrent batch safety, cancellation, error cleanup; native/GPU paths through qualified environment when changed.
- Real-model smoke tests (Model2Vec CPU, ORT/Transformers, llama.cpp; CUDA when applicable) using existing qualified workflow and recorded evidence; unit tests use deterministic fake/backend fixtures only where they do not replace required real-boundary qualification.
- Security tests for redaction, authorization gating, and untrusted artifact metadata/paths.
