# ADR 0007: Engine-owned model artifacts, bounded runtimes, explicit authorization

- Status: Accepted (2026-12-19)
- Scope: embedding/generation model lifecycle

## Context

Model use spans catalog/default selection, artifact verification/cache, native runtimes, embedding batches, and remote authorization. Spreading these across index/query/CLI layers risks duplicate downloads/runtimes, stale model/index mismatches, secret leaks, and hidden network/startup cost.

## Decision

- Engine model modules own catalog identity, artifact verification/cache, runtime acquisition/reuse/eviction, batching, and model error mapping. Retrieval/indexing supply typed model options and consume engine embedding operations; CLI/MCP/daemon do not manage artifact paths/runtimes.
- Model runtimes/artifacts initialize lazily only when a selected operation requires them, are reused under bounded eviction/compute limits, and are verified before use (atomic cache install, offline reuse once verified). Requested model/embedding identity is part of index compatibility.
- Remote-capable model/embedding operations require explicit authorization/credential checks before network use; secrets are redacted. Missing/unsupported model/runtime capability produces typed errors; automatic silent model substitution/insecure fallback is disallowed.
- Existing embedding defaults/index/vector FP16 representation are preserved unless changed by explicit product decision.

## Alternatives considered

- Per-request model loading/download or caller-managed paths: rejected, resource cost, duplicate state, and security/supply-chain risk.
- Silent fallback to another model/CPU/lexical route: rejected, changes semantics and misleads evidence.
- Moving runtime/artifact policy into CLI/MCP: rejected, loses cross-surface parity.

## Consequences / verification

Catalog/artifact/authorization/runtime tests cover missing/invalid models, cache verification/locking/offline behavior, reuse/eviction/shutdown/cancellation, secret redaction, and index compatibility. Real model smoke/GPU qualification remains a separate qualified check when affected.
