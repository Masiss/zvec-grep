# Subsystem: Indexing and Storage

Sources of truth: [`PRODUCT.md`](../../../PRODUCT.md), [`ARCHITECTURE.md`](../../../ARCHITECTURE.md), [`ENGINEERING.md`](../../../ENGINEERING.md). Current implementation: `zg-engine` indexing pipeline/service, storage/session modules, `zvec-rust` native binding, and the persisted workspace layout.

## Purpose

Build, update, publish, read, and recover the persistent workspace index while preserving exact source coverage, deterministic retrieval data, reader isolation, and single-writer safety.

## Responsibilities

- Plan index work: determine no-op, incremental refresh, rebuild, or incompatibility failure from persisted generation/manifest/scan identity and file state.
- Own the workspace writer lease/session for all mutation and shared writer coordination (explicit indexing, freshness-triggered refresh, daemon jobs, CLI/MCP requests).
- Scan selected files under effective scan/ignore/type rules; read/extract through the extraction subsystem; hash and classify files; carry forward unchanged rows.
- Manage staged rows/vectors/metadata/deletions and bounded commit micro-batches; coordinate embedding requests through the models subsystem when semantic vectors are needed.
- Publish a complete generation atomically after staging, writing/deleting sidecar metadata and manifest state; ensure readers observe only complete published generations.
- Open read sessions/snapshots for retrieval/symbol queries, validate format/embedding identity, and expose freshness/status metadata.
- Recover abandoned staging/temp/lock state and report partial per-file failures and cancellation outcomes.
- Provide storage operations to the native index wrapper without leaking native handles/layout details into higher layers.

## Non-responsibilities

- Does not decide what chunks/outlines exist (extraction owns that), how scores are ranked (retrieval owns that), or how model artifacts are downloaded/loaded (models owns that).
- Does not implement CLI/MCP/daemon scheduling/rendering; those call indexing/query services through the engine.
- Does not silently substitute a different embedding model, rebuild without explicit policy, or interpret unsupported index formats as the current schema.

## Dependencies and ownership

- Depends on: file selection/format rules, extraction, models (embedding batches), domain/evidence types, storage/vector wrappers, `zvec-rust`, `zg-zvec-fp16` where appropriate.
- Owned state: published index/manifest/sidecar, staging/temp/checkpoint files, writer lock/lease, read session handles.
- Callers own operation intent/cancellation; indexes own coordinated mutation. A refresh requested by query/search uses the same writer-session owner, not a duplicate write path.

## Data flow and algorithms

1. **Resolve plan.** Load manifest/generation metadata and scan/config identity. Compare source file evidence (path, content hash, relevant metadata) against persisted rows. If format/embedding configuration is incompatible, stop with typed rebuild/error.
2. **Acquire writer.** Enter workspace writer lease/session; if busy, honor wait/queue/cancel policy. Never write while another process owns mutation.
3. **Extract staged inputs.** Scan deterministically; for each accepted file apply extraction and bounded chunking; record skip/failure reasons; reuse unchanged indexed data.
4. **Embed lazily.** If semantic rows are needed, request embeddings in bounded batches from the model runtime manager, reusing cached vectors where valid; cancellation aborts safely.
5. **Stage/commit.** Apply inserts/updates/deletes/tombstones to staging/native index state in bounded micro-batches; maintain recovery/checkpoint metadata; enforce backpressure and payload/row limits.
6. **Finalize/publish.** Flush native/durable writes, reconcile sidecar (auxiliary), write/swap manifest/publication marker atomically, record generation/freshness result. Readers switch to the published generation.
7. **Recover.** On error/cancel/crash, preserve previous published generation; clean unreferenced staging on next safe opportunity; stale lock detection must prove non-ownership before removal.

## Invariants

- **Atomic visibility:** no reader observes a partial write as a committed generation. Publication ordering (data flush → manifest/pointer switch) is fixed.
- **Single writer per workspace:** at most one mutation session per workspace across processes/transports; readers are snapshot-isolated and do not block on slow writes beyond safe metadata access.
- **Lossless coverage:** each accepted file is indexed/updated, unchanged, or reported skipped/failed with a reason; deletions/renames remove stale rows.
- **Identity/versioning:** manifest/index/sidecar identify format version and embedding identity sufficient to reject incompatible reuse.
- **No hidden model requirement:** non-semantic indexing/search works without embedding artifacts; semantic requirements are explicit.
- **Bounded resources:** file reads, content/chunk/vector batches, candidate row commits, and staging memory are bounded; no all-workspace materialization on normal incremental paths.
- **Crash-safe previous state:** recovery never deletes the last complete published generation before a replacement is safely published.

## Failure semantics

- Busy workspace → typed busy/lock error or queue/wait per request policy; never concurrent mutation.
- Unsupported/corrupt index/sidecar/manifest → typed unsupported/stale state; do not guess or overwrite silently. Schema/version mismatch requires documented rebuild/migration.
- Per-file read/extraction/embedding failure → partial result with file-level reason; other eligible files proceed when contract allows; publication records remaining state honestly.
- Cancellation/shutdown → abort staging/commits, release lease, preserve previous generation, leave recoverable cleanup state.
- Native/storage I/O error → propagate typed error; close/release handles safely and preserve publication boundary.

## Verification requirements

- Unit tests for scan planning, fingerprint/change detection, deletion/rename convergence, format/version compatibility, bounded batching, and writer-lock state machine.
- Real temporary-workspace integration tests for fresh build, incremental update, rebuild, concurrent readers during publish, concurrent writer contention, and cross-process locking.
- Fault-injection/crash tests for staging failure, commit failure, publication boundary failure, stale locks, missing/partial sidecar, and recovery cleanup.
- Native/storage wrapper tests for handle/thread/lifetime rules and ABI behavior through qualified native environment when native code changes.
- Performance/resource checks for cold build, incremental refresh, commit batch counts/peak memory when relevant paths change; preserve raw evidence.
