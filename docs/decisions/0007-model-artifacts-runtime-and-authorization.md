# ADR 0007: Engine-instance model runtime leases, verified artifacts, explicit authorization

- Status: Accepted (2026-12-19; refined after owner review)
- Scope: embedding/generation model lifecycle

## Context

Model use spans catalog/default selection, artifact verification/cache, native runtime loading, embedding batches, and remote authorization. Spreading these across index/query/CLI layers risks duplicate downloads/runtimes, stale model/index mismatches, secret leaks, hidden startup/network cost, or conflating model lifetimes with workspace writer locks.

## Decision

- Engine model modules own catalog identity, verified artifact cache, and `ModelRuntimeManager` per engine/`ZvecGrep` instance. Runtime entries are lazily created, keyed by model reference/config, credential fingerprint, endpoint, cache dir, device, and local concurrency limit; counted `ModelRuntimeLease`s share reuse and prevent idle eviction of active users; idle timeout/capacity/concurrency admission are bounded. Writer sessions/queries may hold leases; artifact locks and runtime cache remain distinct from workspace admission.
- Only verified complete artifacts are used: per-entry lock, identity/hash validation, atomic install, offline reuse once verified, cleanup of partial installs. Requested embedding/model identity participates in index compatibility; incompatible changes follow explicit rebuild/error paths.
- Remote-capable operations require explicit authorization/credentials before network/model use; secrets are fingerprinted/redacted, never logged or embedded in index/query/cache metadata.
- Lazy initialization means direct lexical/non-model paths do not download/load models. No silent model/runtime substitution on capability failure; callers handle typed errors or explicit partial results.
- Existing embedding defaults and FP16 compact storage remain preserved unless an explicit product decision changes them.

## Alternatives considered

- Per-request model loading/download or caller-managed paths/locks: rejected—resource cost, duplicate state, security/supply-chain risk.
- Merge model runtime cache/leases with workspace writer admission or share runtimes across mismatched credential/device/limit keys: rejected—different lifetimes and correctness/privacy issues.
- Silent fallback to another model/CPU/lexical route: rejected—changes semantics/misleads evidence.
- Move model lifecycle policy into CLI/MCP: rejected—loses cross-surface parity.

## Consequences / verification

Specification in `docs/specifications/subsystems/models-artifacts.md`; project knowledge references include E4/E8 embedding evidence and native/model qualification reports. Tests cover catalog/key compatibility, artifact verification/cache/offline/locking, lease counting/eviction/active-embedding limits/cancellation, redaction/authorization, index mismatch, and path-specific indexing failure semantics (`ADR 0004`). Real-model/GPU qualification uses existing qualified workflows when affected.
