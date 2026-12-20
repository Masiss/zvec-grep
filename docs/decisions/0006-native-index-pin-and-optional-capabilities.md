# ADR 0006: Pinned native stack, preserved native design constraints, optional capabilities

- Status: Accepted (2026-12-19; refined after owner review; default vector backend superseded by ADR 0010 on 2026-12-20)
- Scope: native zvec/model SDK boundary and optional capabilities

## Context

ZVEC-GREP depends on patched native zvec storage and model runtimes. The patch stack encodes correctness/recovery/bulk/FTS/HNSW/Flat fixes and performance constraints accumulated with evidence. Upstream/research SDK versions differ; changing SDK or promoting optional capabilities without qualification risks correctness/recovery regressions.

## Decision

- Use the pinned zvec stack (`native/zvec-pin.txt`:`8f6d600db769dcabf92f7af11a8242453b7ae5bf`, current crate pins `zvec-rust/zvec-rust-build =0.8.1` with vendored binding) and ordered `native/patches/` stack. Build/qualify through documented native/CI container/cache baseline; preserve symbol/ABI/GLIBC checks. The patch stack itself and `native/README.md` are source of truth for profile details.
- Preserve native implementation rationale/constraints as project knowledge: WAL/maintenance/integrity guards, fresh-staging/bulk ingest/rollover preparation/failure ordering, FTS sorted-run/spill/grouped metadata/reuse/buffer constraints, scalar/IDMap/Arrow bulk/tombstone commit ordering, HNSW bulk/prune/lock/query correctness, Flat direct-merge correctness. Do not reintroduce per-row commits/allocations, duplicate FTS representation/copy paths, or unbounded bulk memory during refactors.
- Optimization/maintenance lock split is intentional: fragment optimize outside store-state lock; scalar collection and directory/entity/file finalization under implemented lock scope; durable `optimize.pending`/generation guards. The M3-B outside-lock scalar maintenance path is blocked on patched zvec 0.8.1 and must not be re-enabled without separate qualification/decision.
- HNSW remains default; Flat/graph remain optional/experimental. No Flat/graph promotion, experimental parser/native optimization campaign, or SDK replacement follows from structural work. **Superseded in part by ADR 0010 (owner decision 2026-12-20): Flat is the default for new vector collections; HNSW remains optional/readable; graph remains optional/experimental; no automatic migration/rebuild.**
- Native FFI wrappers keep handles/thread-safety/lifetime inside owning crates; public engine/transport contracts never expose raw handles/paths. Native qualification is separate from ordinary tests.

## Alternatives considered

- Upgrade/rebase zvec or promote Flat/graph during refactor: rejected—needs separate evidence/qualification and risks persisted/recovery contracts.
- Re-enable blocked outside-lock scalar maintenance optimistically: rejected—known native blocker.
- Unpinned host SDK builds or rewrite native bindings to simplify: rejected—non-reproducible behavior/ABI and huge risk.

## Consequences / verification

Native spec in `docs/specifications/native.md` links project evidence under `docs/native-*`, `docs/premerge-recovery-20261204/`, `docs/release/M3B-*`, and `native/README.md`. Verification uses pinned build/provenance checks, native/C API/storage tests, real-model and GPU qualification when paths change, and documentation preservation of rationale/removed-work constraints.
