# zvec-grep 0.4.0-rc.4 — release notes

## Qualification status

**PARTIAL — local evidence only. Not a distributable artifact.**

This candidate was built and smoke-tested on the development host (Arch Linux,
glibc 2.44) against the pinned patched native SDK. The packaged
`libzvec_c_api.so` requires **GLIBC_2.44**, which exceeds the 2.39 baseline
enforced by `rust/scripts/check-glibc.py` and declared by 0.3.0-rc.3, so
`native/verify.sh` and the packaging glibc gate fail closed. The Rust `zg`
binary itself declares GLIBC_2.39 and the bundled ONNX Runtime 2.27; only the
locally built native SDK is out of policy. A distributable Linux x64 GNU
candidate must be built by CI on Ubuntu 24.04.

Scope: Linux x64 GNU CPU only. macOS, Windows, ARM64 and CUDA are not
qualified by this candidate.

## Source

- Branch: `release/0.4.0-rc.4`
- Base: `main` @ `4e2cb51f`
- Candidate commit: `710dd3f4` (version bump), plus
  `da6bf729` (`fix(cuda)`: locate the build-script log in Cargo's 1.100
  build-dir layout) which is required for the release source job to pass.
- 235 commits since `rust-v0.3.0-rc.3`.

## Changes since 0.3.0-rc.3

### Storage and native maintenance

- Read-only native maintenance plan; plan-based maintenance with seal, build,
  evacuate and consolidate actions, flush-all, and one global action at a time.
- Sequential one-collection GC with a persisted rotation, configurable GC
  thresholds and idle sweep coverage; idle deferred maintenance settled from the
  daemon.
- Segment size cap for newly created collections, including the release build of
  the default maintenance config and legacy override compatibility.
- zvec-rust 0.8.1 with WAL recovery; fixture/API reconciliation with the engine.
- Native fixes: ordered compaction inputs, in-place index builds, vendored
  CompactTask `drop_only` constructor and timeline header.
- Index integrity: every table verified before a stored index is trusted; an
  index that can no longer be opened is rebuilt; skipped binary content is
  persisted instead of failing the file.

### Retrieval

- Fragment ranking by relevance with bounded selection, RRF relevance mode,
  rank-order clipping, and fragment identity preserved from fusion to delivery.
- Absolute ranges exposed in fragment flow plus a task harness; isolated
  recovery switches for RAG evidence.

### Observability and operations

- Runtime, retrieval and session tracing finalized.
- Watcher access events filtered before queueing; daemon drains buffered watcher
  changes before returning from indexing.
- Installer: duplicate config keys rejected before ownership edits, directory
  dotenv candidates ignored, JSONC accepted in editor MCP configurations.

### CI

- Ubuntu 24.04 for release source checks and an isolated Cargo home in the
  source job's package tests.
- The CUDA fallback locator now resolves the build-script log in both Cargo
  layouts: `<unit>/output` (Cargo ≤ 1.99) and `<unit>/run/stdout`
  (Cargo ≥ 1.100). The release source job previously failed on runners whose
  default toolchain is ≥ 1.100 because it only looked for `output`.

## Upgrade and rollback

Unchanged from 0.3.0-rc.3: index format 3, version 2 indexes are refused without
mutation and require `zg --index --rebuild`; there is no in-place migration or
downgrade. The embedding-reuse sidecar remains independently version 2.

## Verification

See `docs/rag/receipts/rc4-qualification-20261207/FINAL-REPORT.md`. Formatting,
npm packaging tests, the release build, packaging and an installed CLI smoke
passed; the workspace test suite did not execute because the local linker
crashed (SIGBUS), and `clippy -D warnings` reports pre-existing debt under
`zg-engine`.
