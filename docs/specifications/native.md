# Subsystem: Native Integration and Model SDKs

Sources of truth: [`PRODUCT.md`](../../PRODUCT.md), [`ARCHITECTURE.md`](../../ARCHITECTURE.md), [`ENGINEERING.md`](../../ENGINEERING.md). Operational files: `native/`, `scripts/`, native bridge crates.

## Purpose

Safely bind the local Rust engine to native index storage and model runtime libraries while keeping native ABI/build/provenance concerns behind owned wrappers and qualified toolchains.

## Responsibilities

- Own native index binding/protocol mapping and handle lifecycle (`zvec-rust`), FP16 vector representation (`zg-zvec-fp16`), optional llama.cpp loading/execution (`zg-llama-native`), and host-native process/file primitives (`zg-host-native`).
- Maintain the pinned zvec SDK source/patch stack, deterministic build/staging, native symbol/ABI checks, and provenance/stamp metadata under `native/`.
- Stage/verify native runtime libraries (ONNX Runtime, llama.cpp/CUDA variants) used by model backends and packaging, with platform-specific selection documented in engine/model and packaging scripts.
- Expose typed safe wrappers to engine storage/models; map native errors and lifecycle events to engine error/resource semantics.
- Provide native qualification/build paths for Linux/other supported targets without forcing host-specific SDK rebuilds on ordinary Rust compilation where prebuilt/staged runtime selection is valid.

## Non-responsibilities

- Does not choose retrieval ranking, model defaults/catalog policy, indexing scheduling, workspace publication semantics, or scan rules; engine/services own those.
- Does not expose raw native handles/library paths in engine public API or transport contracts.
- Does not promote experimental Flat/graph capabilities or conduct SDK optimization campaigns; those remain separate decisions/research.
- Does not replace ordinary workspace tests with native qualification or claim unsupported platform/toolchain/GPU coverage from a build alone.

## Dependencies and ownership

- Native crates are leaf infrastructure: they do not depend on `zg-engine` or surfaces. Engine storage/model services depend on them; daemon uses host-native/engine.
- Native types/FFI declarations stay in their owning crate/module. Vendored `crates/zvec-rust` is excluded from workspace members; `native/` owns SDK pin/patch/build scripts.
- Engine owns the safe policy boundary (which model/storage operation, when to load/close); native wrappers own ABI/lifetime/thread-safety mechanics.

## Data flow and algorithms

### SDK patch/build flow
1. Reconstruct/reset the pinned upstream tree in external cache (`native/zvec-pin.txt`: `8f6d600db769dcabf92f7af11a8242453b7ae5bf`).
2. Apply ordered patches from `native/patches/` (currently 86 patches from 0001–0090 with retired numbers); build `zvec_c_api` with tests disabled and pinned toolchain profile.
3. Atomically install the shared library/stamp for `ZVEC_LIB_DIR` selection; `native/build.sh --check` and `native/verify.sh` validate required symbols and platform/GLIBC constraints. Release CI uses the documented Ubuntu 20.04/gcc-10/static-OpenSSL container path (`native/ci-sdk.sh`) and cache keys tied to pin/patches/scripts.

### Runtime/FFI flow
1. Engine model/storage manager resolves an artifact/library path and acquires a typed handle through the owning native wrapper.
2. Wrapper validates configuration/ABI, constructs native objects with safe initialization, and maps outputs/errors.
3. Engine batches/cancels work at the service level; wrapper enforces handle/thread/lock contracts and releases native resources deterministically on drop/close/shutdown.

## Invariants

- The pinned zvec stack and patch provenance are reproducible; default Cargo dependency/version pin (`zvec-rust = "=0.8.1"` / `zvec-rust-build = "=0.8.1"` plus vendored binding crate) must not silently switch to an unpatched/different SDK when the native profile is required.
- Unsafe FFI blocks are minimal, safety-documented, validate pointers/lengths/UTF-8/defaults, and never unwind across FFI. Native handles are not assumed `Send`/`Sync` unless the wrapper guarantees it.
- Native resources (handles, libraries, model contexts, temp files, child processes) have explicit close/drop/shutdown semantics; cancellation/error paths release them.
- Native writes cannot become visible as a published generation before the engine publication barrier. Partial native failures preserve recoverable prior state.
- Model/native runtime artifacts are verified before load; missing runtime/device capability produces typed errors, never silent unsafe fallback or false qualification.

## Failure semantics

- Build/patch failure, missing symbol/ABI mismatch, or staging/integrity failure → fail build/load with preserved log/receipt; clean incomplete staged output, do not reuse unverified artifact.
- Native storage error/corruption/WAL issue → typed storage/recovery error at engine boundary; recovery follows storage publication rules, prior published generation remains intact.
- FFI validation failure/null/oversized input → typed error before entering unsafe code; no UB/panic across boundary.
- Model library load/device/OOM failure → typed runtime/model error; partially initialized native context is destroyed; daemon stays alive and subsequent valid requests work.
- Cancellation/shutdown → stop new native work, close handles/join workers within bounded time; forced termination preserves recoverable on-disk state.

## Verification requirements

- Build/provenance tests: clean pinned rebuild, patch order/application, stamp/symbol checks, GLIBC/ABI/linkage verification, container/toolchain reproducibility.
- FFI/Rust boundary tests: null/invalid/edge inputs, error mapping, handle close/drop/shutdown, concurrent access allowed by wrapper contract, leak/orphan process checks where feasible.
- Storage/native integration: WAL/crash/cancel/recovery, atomic publication with native errors, maintenance/finalization invariant tests through qualified SDK.
- Model runtime qualification: Model2Vec CPU, ORT/Transformers, llama.cpp (and CUDA paths when affected) through existing qualified workflows/hardware; packaging linkage/audits.
- Performance/resource evidence follows [`verification.md`](verification.md): frozen input, recorded host/build state, paired baseline/candidate where claiming improvement, raw receipts preserved.
