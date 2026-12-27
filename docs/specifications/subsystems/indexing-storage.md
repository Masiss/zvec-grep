# Subsystem: Indexing and Storage

Sources of truth: [`PRODUCT.md`](../../../PRODUCT.md), [`ARCHITECTURE.md`](../../../ARCHITECTURE.md), [`ENGINEERING.md`](../../../ENGINEERING.md). Current implementation: `zg-engine` indexing pipeline/service, workspace manifest/lock/build-record code, storage/store/fragments/read-session modules, `zvec-rust` native binding.

## Purpose

Build, update, maintain, read, and recover a persistent workspace index while preserving source coverage, deterministic retrieval data, safe cross-process/thread admission, and the distinct guarantees of full rebuild versus incremental mutation.

## Responsibilities

- Resolve workspace/layout/effective config and verify manifest/index/GC/storage compatibility and scan model requirements before recovery or mutation.
- Acquire engine writer admission: workspace write-intent/workspace/read-cache locks and `WriterSession`/`WriterRegistration` ownership; serialize mutation per workspace across processes and surfaces.
- **Full/fresh build and rebuild:** preflight rebuild space, create durable build record, stage index/manifest under `temp/`, stream fresh builds/micro-batches, perform P2 rebuild reader admission while preserving the published generation, and publish via directory swaps + atomic manifest replacement.
- **Incremental refresh:** hold exclusive writer intent and mutation admission for the pass, drain normal read sessions, mutate existing active collections in place in bounded batches/bulk operations, reuse verified unchanged/vector data, flush/close, then update manifest state. Eligible `Off`/`Background` indexed context queries may borrow the active writer; `Wait` uses a published reader after refresh.
- **Maintenance:** settle deferred finalization/maintenance under exclusive workspace admission without scan/model work, with durable markers/generation guards and native lock-scope rules.
- Open normal read sessions/leases against validated published generations; support resident read-handle caching with generation/idle/retirement rules and drain active-writer borrowers before retirement.
- Implement crash/recovery/cleanup for build records/manifests/backup/staging, native WAL recovery, and optional reconciliation sidecar without deleting valid prior state.
- Provide storage abstractions so higher layers do not depend on native handles/layout details.

## Non-responsibilities

- Does not decide extraction/chunk metadata/content (extraction owns), model artifact/default/runtime policy (models own), ranking/fusion/context selection (retrieval owns), or UI/scheduling/schema formatting (interfaces own).
- Does not implement atomic copy-on-write snapshots or rollback for incremental mutation; does not apply full-rebuild guarantees to incremental/maintenance paths.
- Does not silently substitute models, rebuild without explicit policy, migrate incompatible data in place, or normalize corrupt state by guessing.

## Dependencies and ownership

- Depends downward on file-selection/format/domain contracts, extraction, models (embedding batches/leases), storage adapters, `zvec-rust`, native FP16 helpers.
- Owned authoritative resources (relations from `ARCHITECTURE.md` section 5):
  - workspace identity/layout values are read-only inputs; checks do not grant mutation authority;
  - workspace write-intent/workspace/read-cache lock guards and `WriterSession`/registration coordinate mutation and publication;
  - `WriterSession` carries storage/model leases/workspace snapshot/home lock and may be borrowed by indexed-search refresh through `WriterLease` until drained/retired; this shared session ownership is intentional, not duplicated writer state;
  - `ReadSessionCache`/`ReadSessionLease` own cached/open native read handles per query/generation and retire before incompatible writers;
  - durable generations/manifests/build records/backup/staged dirs, `optimize.pending`, and optional sidecar are distinct persisted state owned by this subsystem;
  - store-state locks/native handle safety remain inside storage/native wrappers, separate from workspace admission.
- Higher orchestration/services call indexing through the engine; extraction/models do not call back into indexing orchestration or hold writer locks.

## Data flow and algorithms

### Ordered admission/validation
1. Normalize/resolve root/layout/options; validate model paths/options and scan rules before mutation.
2. Acquire writer intent/workspace/read-cache admission (`Rebuild` vs normal exclusive) waiting with cancellation/timeout policy.
3. Load/inspect manifest and version before any recovery or storage mutation; select rebuild/initial vs incremental path. Unsupported versions return rebuild/upgrade errors; explicit rebuild may read settings only.
4. Perform path-specific recovery/planning/fast-path checks; verified no-op preflight may return without publishing when storage/manifest match, otherwise run the pass. Read-only preflight failures fall through safely to the normal path.

### Full build/rebuild path
1. If rebuilding existing active storage, preflight free space (floor one active-index copy; target `2 × active + 4 GiB` warning band) and build fresh staging.
2. Write durable `BuildRecord` (`indexVersion`, `generation`, `previousManifest` hash, `hadIndex`, `publishing=false`) and create staged index/manifest under `temp/`; fsync/sync directory. A stale completion cannot discard a newer attempt/published index (checks generation/committed state).
3. Fresh build streams rows through micro-batch bulk writer; rebuild writes to staged storage. For rebuild P2, release the workspace/read-cache *reservation barrier* after preparing the durable build record/staged directory while keeping exclusive writer intent, so readers admitted to the verified old published generation can continue while new writers/rebuilds remain excluded. Verify record/manifest/readable-index checks; any doubt fails closed.
4. Before publication re-acquire exclusive workspace/read-cache barrier so active readers/cached handles drain. Mark record `publishing` and write/sync staged manifest; verify previous manifest hash still matches. Move active→backup (if present), staged→active, then atomic-replace `manifest.json`. Only this manifest commit publishes the generation.
5. Cleanup backup/staging/record after commit; cleanup failure leaves record so next writer can finish recovery. Error/cancel before publication discards this attempt's staging only when generation/ownership is proven and preserves prior published index (or no index for fresh build).

### Incremental path
1. Hold exclusive writer intent and mutation admission for the whole pass; normal workspace readers/read-cache leases are drained. Indexed context queries using `Off` or `Background` may borrow the registered writer session instead of taking normal reader admission. `Wait` never borrows. Borrowing preserves storage-handle lifetime but does not provide a query-wide immutable logical snapshot.
2. Open active storage incrementally; extract/prepare/embed with verified M2 vector/content-addressed reuse for unchanged fragments; apply inserts/updates/deletes through bounded native batches/bulk commit ordering.
3. Close/flush storage and retire writer session before updating manifest/result. Success publishes updated manifest/freshness/sidecar; failure/cancel before manifest update leaves prior manifest but may leave partial native/WAL rows. No full-generation backup/rollback exists on this path.

### Maintenance path
1. Acquire exclusive workspace admission. Open active storage read-write without scanner/model/embedding work; settle writes/finalization and at most one global maintenance action per invoke.
2. Fragment optimization may drop store-state lock while workspace writer exclusion remains; scalar/directory/entity/file finalization follow implemented store-state lock scopes. `optimize.pending` retry marker is cleared only on successful generation-unchanged finalization; daemon quiet/active-job gates remain policy controls.

### Targeted native maintenance

For a WAL-enabled targeted snapshot optimize, if the active writer is absent from the nonempty forced-segment set and its physical row count is below a positive output target, flush the writer and preserve it rather than sealing it into a new unselected segment. Keep the existing seal path for WAL-disabled, selected-writer, merge, seal-only, build-only, empty, or at/above-target cases. This must preserve tombstone/query visibility and WAL recovery; it does not broaden the selected compaction set.

### Recovery
- Build/publication recovery: backup without valid record fails closed; `publishing` record whose manifest remains previous-manifest restores backup (or removes active when `hadIndex=false`); manifest changed unexpectedly fails closed; invalid record may be discarded for explicit rebuild only when no backup exists. Cleanup removes unreferenced staged index/manifest/record/temp.
- Native WAL recovery: interrupted incremental/maintenance writes are recovered/replayed via wrapped storage under workspace admission before serving reads/writes; storage wrappers enforce native handle/state-lock safety. The incremental product decision requires recoverability and convergence, not rollback to the prior generation. Recovery may expose a structurally usable partial mutation under the request's freshness contract; if safety/integrity cannot be established, return a typed error or documented recovery/freshness status and do not claim success. A later successful refresh converges the logical index to workspace state.
- Read/session recovery/cache: normal readers run recovery checks under workspace shared admission, then lease/open a read session matched to published generation. Eligible indexed queries may instead lease the registered active writer. Writer retirement drains those borrowers before close/publication; normal read-cache handles are drained before incompatible mutation. Lock files are persistent OS advisory lock targets; process exit releases locks—no age-based lock-file deletion.
- Sidecar: optional additive reconciliation state; missing/corrupt/oversized/symlink/incompatible sidecar is non-fatal and ignored/rebuilt as designed; never prerequisite for canonical data.

## Invariants

- **Path-specific visibility:** full/rebuild publication becomes visible only at manifest commit; P2 normal readers see only the verified old published generation during staging. Incremental/maintenance exclude normal reader sessions, but eligible context queries may use a writer-borrowed `updating` view. Do not claim universal atomic generation, rollback or query snapshot semantics for incremental reads.
- **Single writer policy owner:** at most one workspace mutation admission across processes/surfaces. Daemon scheduler/direct CLI/MCP all go through engine locks; one writer owner does not merge unrelated locks/leases/handles.
- **Version before mutation:** manifest/index/GC/storage compatibility checked before recovery/mutation; incompatible/ambiguous state fails closed unless explicit rebuild path safely discards non-published staging.
- **Coverage/evidence:** every selected file is indexed/updated, reused, skipped, or reported failed; deterministic ordering/IDs/ranges; deletions/renames remove stale rows on convergent refresh.
- **Durability/order:** fresh/rebuild fsync/sync staged state, publication record, and atomic manifest replacement; incremental flushes native state before manifest update. Stale completions/generation changes guard cleanup/markers.
- **Bounded resources:** streaming fresh build, bounded commit micro-batches, scratch buffer reuse, verified reuse instead of re-embedding, bounded caches/read leases, no full-corpus retention in normal paths.
- **Native safety:** FFI handles not assumed thread-safe outside wrapper; optimize/finalization lock rules preserved; unpatched SDK or blocked M3-B path not substituted silently.
- **Index backend compatibility:** new fragment collections default to Flat (`IndexParams::flat`); HNSW remains optional and existing HNSW collections are opened from their persisted schema without automatic migration or rebuild; graph remains optional/experimental (ADR 0010).

## Failure semantics

- Busy workspace → typed busy/lock/cancellation wait result; no concurrent mutation or bypass of writer admission.
- Unsupported/corrupt manifest/index/layout → rebuild-required/incompatible/storage error before mutation; missing manifest with index triggers recovery/rebuild policy; corrupt backup-record ambiguity fails closed.
- Full/build failure/cancel before publish → prior published index preserved where present; staged cleanup only for proven owned generation; startup crash publication recovered as above.
- Incremental failure/cancel → return error; active native state may be partially changed; recovery/WAL and next refresh converge; do not report success or falsely promise rollback.
- Maintenance failure → pending marker remains for retry; stale generation cannot clear newer marker; native optimize errors surface typed.
- Sidecar failure → optional/non-fatal; canonical data remains usable. Native/storage errors propagate without publishing partial manifest.

## Design constraints and preserved simplifications

- Preserve streaming micro-batch fresh builds and bounded bulk ingestion; do not replace with whole-corpus in-memory row collection or per-row native commits.
- Preserve verified M2 reconciliation/vector reuse and FP16 scratch reuse; do not re-embed unchanged content or allocate per-row conversion buffers without measured reason.
- Keep incremental active in-place mutation (no unnecessary staged copy-on-write generation) and keep full/rebuild staging/record/publication guards; do not generalize one path's guarantee or remove generation/manifest checks to simplify.
- Keep `WriterSession` sharing/borrowing, reader-session cache/leases, and separate lock scopes unless analysis proves a specific state/lock/cache redundant; these solve open/close cost, cross-process admission, and reader drainage.
- Keep whole-tree freshness plans used as pre-pass digests and optional settled-sidecar bracketing rather than adding redundant tree walks.
- Preserve native bulk/reuse/finalize design rationale documented in [`native.md`](../native.md) and project knowledge: `docs/native-fresh-build-allocations-20261210.md`, `docs/native-write-path-io-audit-20261213.md`, `docs/index-allocation-lifecycle-handoff-20261107.md`, `docs/premerge-recovery-20261204/GC-MAINTENANCE-SPEC.md`, `docs/native-fts-representation-reuse-20261217.md`, `docs/native-hnsw-final-handoff-20261217.md`, and `docs/rag/adr/` where applicable.

## Verification requirements

- Unit/state-machine tests: format/GC compatibility, build record/generation guards, recovery/cleanup cases, rebuild P2 admission conditions, writer/read-cache barriers, maintenance marker/generation checks, sidecar validation, dry/skip/coverage rules.
- Real temp-workspace integration: fresh build, rebuild (success/failure/cancel/journal states), incremental insert/update/delete/rename, failed incremental partial state + WAL recovery + convergent refresh, concurrent readers/writers/cross-process lock contention, daemon job vs direct CLI contention.
- Fault-injection/crash tests: staged publish at each boundary, manifest mismatch, backup-without-record, committed record + cleanup failure, stale completion, optimize marker failure/retry, corrupt/missing/symlink sidecar, native WAL reopen.
- Reader visibility tests: normal reader sessions excluded during incremental/maintenance, writer-borrowed context calls labeled updating, old generation remains usable during verified rebuild staging, drain before swap, no partial directory/manifest exposure, generation cache invalidation.
- Native/storage wrapper/qualification tests for handle thread/lifetime, state/fragment lock behavior, bulk failure ordering/tombstones, and patched-stack behaviors when native code changes.
- Resource evidence: cold/incremental build throughput, peak/retained memory, native commit/batch counts, reuse counters, cache handles/eviction when paths change; follow `../../specifications/verification.md` and preserve raw receipts.
