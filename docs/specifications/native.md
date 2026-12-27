# Subsystem: Native Integration and Model SDKs

Sources of truth: [`PRODUCT.md`](../../PRODUCT.md), [`ARCHITECTURE.md`](../../ARCHITECTURE.md), [`ENGINEERING.md`](../../ENGINEERING.md). Operational files: `native/`, `scripts/`, native bridge crates. Current native profile is documented in [`native/README.md`](../../native/README.md).

## Purpose

Bind the local Rust engine safely to native index storage and model runtime libraries while keeping pinned ABI/build/provenance/qualification concerns behind owned wrappers.

## Responsibilities

- Own native index binding/protocol mapping/handles (`zvec-rust`), compact FP16 vector representation/conversion (`zg-zvec-fp16`), optional llama.cpp loading/execution bridge (`zg-llama-native`), and host-native process/filesystem primitives (`zg-host-native`).
- Maintain pinned zvec SDK source/patch stack, deterministic build/staging, required native symbol/ABI/GLIBC checks, and provenance/stamps under `native/`.
- Stage/verify model runtime libraries (ONNX Runtime, llama.cpp/CUDA variants) selected by engine/model packaging policy.
- Expose safe opaque wrappers to engine storage/models; map native failures/lifetime to engine errors/resources.
- Provide documented build/qualification paths without forcing host SDK rebuilds where prebuilt/staged runtime selection is valid.

## Non-responsibilities

- Does not choose ranking/retrieval, model defaults/catalog policy, indexing scheduling, workspace writer/read admission, publication, or scan rules.
- Does not expose raw native handles/library paths in public engine/transport contracts.
- Does not promote graph capabilities or reopen native optimization campaigns; Flat is the default new-collection backend per ADR 0010, while HNSW remains optional/readable. No refactor authority to alter patch behavior.
- Does not claim platform/GPU/native qualification from a compile/unit-test pass.

## Dependencies and ownership

- Native crates are leaf infrastructure and must not depend on `zg-engine` or surfaces. Engine storage/models depend on them; daemon uses host-native/engine primitives.
- Vendored `crates/zvec-rust` is excluded from workspace members and is upstream dependency code; upstream docs inside it are dependency provenance, not product authority. `native/` owns our pin/patch/build profile.
- Engine owns policy (when/what to open/load/close); wrappers own ABI/handle/thread-safety/lifetime mechanics.
- Native handle ownership follows `INDEXING-STORAGE` rules: writer/read sessions own opened storage handles; model leases own backend handles; optimize/finalize locks belong inside wrappers/storage policy, not a single global native lock.
- `Collection`'s `Send`/`Sync` boundary relies on the pinned C API's documented internal thread safety. `Drop` always releases the native handle but only warns on close failure; durability-sensitive callers use the explicit fallible close path.
- SDK identity is the exact source pin, ordered patch fingerprint, build profile stamp and library digest. A crate version alone does not identify the patched ABI.

## Data flow and algorithms

### Patch/build flow
1. Reconstruct/reset pinned upstream source (`native/zvec-pin.txt`: `8f6d600db769dcabf92f7af11a8242453b7ae5bf`; current crate pins `zvec-rust = "=0.8.1"` / `zvec-rust-build = "=0.8.1"`).
2. Apply the ordered patch stack in `native/patches/`; build only `zvec_c_api`
   with tests disabled on the documented pinned toolchain profile. The patch
   stack is fingerprinted, so different stacks use separate SDK/CMake profiles
   while sharing persistent compiler-cache entries.
3. Serialize mutations per complete build fingerprint and output path. Atomically
   install the shared library/stamp; `native/build.sh --check` / `--check-profile`
   and `native/verify.sh` validate the source/profile stamp, SDK digest, required
   symbols and GLIBC baseline. CI and local Docker use the Ubuntu 20.04/GCC
   10/CMake 3.31.6/static-OpenSSL release profile (`native/ci-sdk.sh`, workflows);
   host and container artifacts are reused only under a verified profile
   contract.

### Runtime/FFI flow
1. Engine/query/storage wrapper resolves verified artifact/library path and acquires typed handle/lease.
2. Wrapper validates configuration/ABI, safely initializes native object, and maps outputs/errors.
3. Engine service batches/cancels at operation level; wrapper enforces handle/thread/lock contracts and closes/drops resources deterministically on error/cancel/shutdown/eviction.

## Invariants

- Pinned zvec stack/patch provenance is reproducible; no silent fallback to unpatched crates.io SDK on the native profile (configured default builds may resolve published 0.8.1 and lack patched symbols; profile is selected explicitly with `ZVEC_LIB_DIR`/build path per `native/README.md`).
- Patch disposition is grouped as correctness/durability, compatibility, performance or unqualified research. Correctness and compatibility patches carry runtime contracts; performance patches carry only their cited component evidence; unqualified candidates do not become general claims.
- Unsafe blocks are minimal, safety-documented, validate null/pointer/length/UTF-8/range preconditions, and never unwind across FFI. Native handles are not assumed `Send`/`Sync` beyond wrapper guarantees.
- Each native resource (handle/library/context/temp file/child process) has explicit close/drop/release on normal/error/cancel/shutdown paths.
- Native storage writes follow engine publication/recovery boundaries: build/rebuild staging/manifest commit for full path; incremental native flush/WAL recovery semantics without invented rollback; maintenance pending/generation guards.
- Model/native artifacts are verified before use; missing runtime/device/credential capability returns typed errors; no false GPU/ABI qualification.

- **Targeted writer preservation:** under the targeted-snapshot predicate in the indexing/storage contract, flush a WAL-enabled, below-target active writer that is not selected instead of sealing it into a segment the targeted optimize cannot visit. Preserve the existing seal behavior outside that predicate; flush errors remain errors, and process-crash recovery/query tombstones must be verified on the patched stack.

## Failure semantics

- Build/patch/integrity/symbol/ABI failure → fail build/load with retained log/receipt; remove incomplete staged outputs; never use unverified artifact.
- Native storage/WAL/state error → typed storage/recovery error; full rebuild preserves prior published generation where hooks are reached; incremental relies on native WAL recovery + convergent refresh; ambiguous build record/backup fails closed per `INDEXING-STORAGE`.
- Null/invalid FFI input or unsafe-boundary check failure → typed error before entering unsafe code; no UB/panic across FFI.
- Model load/device/OOM/native failure → typed model/runtime error; partial resources destroyed; daemon remains alive; subsequent valid request can retry.
- Cancellation/shutdown → stop new native work, close handles/join owned workers within bounds; forced termination leaves recoverable on-disk state.

## Design constraints and preserved simplifications

- Patch categories are intentional engineering knowledge, not arbitrary diffs; preserve them and their patch-local tests/failure guards when refactoring around native boundaries:
  - maintenance-plan/WAL/integrity/recovery guards and test-skip profile switch;
  - fresh-staging owned upsert/bulk ingest/batched rollover/preparation and failure publication ordering;
  - FTS sorted runs/spill/memory buffers/grouped posting metadata/reuse/ASCII tokenizer and dictionary fixes (avoid duplicate FTS representation/copy paths);
  - scalar/IDMap/Arrow bulk batching/preflight/atomic commit/tombstone ordering;
  - HNSW bulk build/prune/reuse/chunking/bounded lock/query fixes;
  - Flat provider iterator/direct-merge correctness.
  Evidence/context: `native/README.md`, `native/patches/` themselves are the source of truth, `docs/premerge-recovery-20261204/GC-MAINTENANCE-SPEC.md`, `docs/native-fresh-build-allocations-20261210.md`, `docs/native-write-path-io-audit-20261213.md`, `docs/native-fts-representation-reuse-20261217.md`, `docs/native-hnsw-final-handoff-20261217.md`, `docs/release/M3B-HANDLE-MAINTENANCE-FEASIBILITY.md`.
- Preserve safe maintenance split: fragment optimize outside store state lock; scalar collection + directory/entity/file finalization under implemented lock scope; durable `optimize.pending`/generation debt. The M3-B handle-based outside-lock scalar maintenance path is **blocked** on patched zvec 0.8.1 and must not be re-enabled without new native qualification/decision.
- Do not reintroduce removed/unjustified work: duplicate FTS representation/copy pipelines, per-row native commits/allocation in bulk paths, whole-buffer copies already handled by scratch/reuse/batching, or graph promotion/automatic HNSW migration during structural refactors; preserve Flat-default/HNSW-readable compatibility per ADR 0010.
- Keep native types/handles inside owning crates; do not duplicate DTOs or expose raw handles to avoid a crate dependency.

## Verification requirements

- Build/provenance: clean pinned rebuild, ordered patch application, stamp/symbol checks, GLIBC/ABI/linkage verification through documented container/CI environment.
- FFI/wrapper: boundary invalid-input tests, error mapping, close/drop/shutdown, concurrent access allowed by wrapper contract, leak/orphan cleanup where tested.
- Storage/native integration: build/rebuild/internal crash recovery, optimize marker/finalization/generation guards, fragment/scalar lock behavior, bulk failure/tombstone/WAL tests through real storage.
- Model/runtime: Model2Vec CPU, ORT/Transformers, llama.cpp and CUDA paths when affected, through existing qualified hardware/workflows; packaging/linkage audits.
- Performance/resource evidence follows [`verification.md`](verification.md); raw receipts retained, no claim without comparable baseline/candidate and recorded host/build state.
