# ADR 0006: Pinned zvec stack, HNSW default, optional capabilities

- Status: Accepted (2026-12-19)
- Scope: native index storage and optional execution capabilities

## Context

ZVEC-GREP relies on native zvec storage/index behavior with required local patches and model/native bridges. Upstream and research versions differ; changing the SDK or promoting experimental capabilities without qualification risks correctness/recovery regressions.

## Decision

- Use the pinned zvec revision (`8f6d600db769dcabf92f7af11a8242453b7ae5bf`) with the ordered patch stack under `native/patches/`, built/qualified through documented native/CI infrastructure. Patch provenance/pin/toolchain baseline are retained in `native/`.
- HNSW remains the default index integration. Flat execution and graph capability remain optional/experimental at baseline status; they do not enter default startup/resource paths. No algorithm/SDK promotion or optimization campaign is authorized by architecture/refactoring work.
- Native FFI/storage wrappers own handles/thread-safety/lifetime and keep native details out of engine public/transport contracts. Native qualification is separate from ordinary Rust tests; release/package linkage follows documented baseline toolchains.
- Engine-side work preserves index format/recovery/publication semantics unless a separately approved format/migration decision changes them.

## Alternatives considered

- Upgrade/rebase zvec or replace Flat/HNSW during structural work: rejected, requires separate evidence/qualification and risks contracts.
- Promote Flat/graph based on static analysis: rejected, optional status is intentional.
- Unpinned host SDK builds: rejected, non-reproducible behavior/ABI baseline.

## Consequences / verification

Native changes require pinned build/provenance checks, native/C API/storage qualification, and relevant Rust/native tests; GPU/model paths use qualified hardware workflows. Structural work leaves native files untouched unless directly required and qualified.
