# ZVEC-GREP Roadmap and Current Status

Status date: 2026-12-20. Branch: `main` (Architecture Reset merged).
Authority: [`PRODUCT.md`](PRODUCT.md), [`ARCHITECTURE.md`](ARCHITECTURE.md), and [`ENGINEERING.md`](ENGINEERING.md) define the product and architecture. This file tracks active/recent execution against them; it is not a normative contract.

## Current checkpoint

- Architecture Reset merged into `main`: `architecture-reset-20261219` fast-forwarded `main` from `05ca52797a905092e8f186b86e5477a66624ba94` to checkpoint `3e2fb92f9a287392cb84dda1b021c73bb315f05a`; all commit history was preserved and the working tree was clean at merge.
- Repository reset baseline: `1d9b0b93` (qualified architecture/repository reset from pre-reset `main` at `05ca5279`).
- Implementation alignment checkpoint: `44cb67fb67abfade47f83b760c4f488a532f67ee`; MCP is decoupled from CLI through engine-owned shared path/rg-option/FTS-only/presentation helpers, and the remaining `deslop-please` findings are classified in [`docs/specifications/alignment-plan.md`](docs/specifications/alignment-plan.md). Final qualification receipt `scripts/check.sh` (`alignment-check-sh-clean.log`) verified SHA-256 `49e8b1e69fd6e9b97b28d393182848cca96691757eb69483e4454cd1133c445d`.
- Post-merge E2E baseline (HIS_EMR, fresh rebuild, one profiling pass): [`docs/post-reset-e2e-baseline-20261219.md`](docs/post-reset-e2e-baseline-20261219.md). It records a measured baseline with a known correctness limitation: 10 code-outline `validate: duplicate entity id` failures (13,901/13,911 files covered, 287,717 entities, 10 pending) inherited from pre-reset `05ca5279`, plus query/context/incremental/WAL-recovery evidence and the older-parser/SDK comparison caveat.
- Canonical specification baseline: established at `15d630f9`, then corrected after owner review (dependency kinds, resource ownership, path-specific persistence/recovery, preserved implementation design constraints, and three-group knowledge provenance). No runtime semantics, index format, ranking, embedding defaults, native patches, or release state changed.
- Evidence: architecture discovery [`docs/refactor/architecture-discovery-20261219.md`](docs/refactor/architecture-discovery-20261219.md), reset report [`docs/architecture-reset-20261219.md`](docs/architecture-reset-20261219.md), project knowledge under `docs/rag/`, `docs/release/`, `docs/refactor/`, `research/`, dated reports, and qualification receipts. Upstream documentation/provenance remains separate under the locations mapped in [`docs/README.md`](docs/README.md).

## Completed engineering work: structural refinement (Architecture Reset)

Goal: resolve the meaningful ownership/coupling/complexity findings while preserving public contracts, persisted formats, retrieval semantics, resource behavior, and native behavior. Status: completed at the implementation alignment checkpoint and merged into `main` at `3e2fb92f`; no further refactor is open from this milestone.

Completed scope (detail, evidence, and status in [`docs/specifications/alignment-plan.md`](docs/specifications/alignment-plan.md)):

1. **Dependency direction and boundaries.** Remove `zg-transport-mcp → zg-cli`; return engine API/config/models/pipeline dependencies to a one-way graph; break genuine module cycles by moving logic to its owner.
2. **Indexing and shared writer-session ownership.** Make one engine-owned writer lease/session own publication/staging/commit coordination for indexing and indexed-search refresh; eliminate duplicated ownership. Preserve one-writer-per-workspace semantics and recovery.
3. **Extraction and retrieval ownership.** Simplify extraction dispatch/model dependencies and keep ranking/context boundaries inside the retrieval pipeline; place structural metadata with extraction/model owners; remove dead or duplicated routing code.
4. **Model catalog/artifacts.** Ensure artifact/runtime/cache policy has one owner without leaking native paths or cache details into API/CLI.
5. **CLI, installer, MCP, daemon, workspace state.** Resolve module/orchestration cycles and excessive field/state exposure where ownership improves; keep transport-specific concerns at transport boundaries.
6. **Verification.** Targeted regressions during implementation, comprehensive `scripts/check.sh` and required native/qualification checks, then rerun `deslop-please`. Classify intentionally retained findings in the alignment plan.

Non-goals for this refinement: algorithm research, Flat-RAM/native SDK development, parser decomposition experiments, public schema changes, index/ranking/embedding default changes, release/publish/install/runtime changes.

## Completed reset phases (reference)

- **R0:** five stashes/experimental parser branches classified and preserved; no unqualified merge.
- **R1:** Rust workspace/crates at repository root; TypeScript retired to `docs/archive/typescript-legacy/`; paths/tooling/workflows updated.
- **R2–R3:** public exports narrowed; unused deps/dead paths/wrappers removed; formatting unified; protocol/native boundaries documented.
- **R4:** native pin, 86-file ordered patch stack, SDK build and native qualification evidence recorded; remaining native perf ideas remain research backlog.
- **R5–R6:** canonical docs/verification/CI aligned; workspace and native qualification checks completed.

See [`docs/architecture-reset-20261219.md`](docs/architecture-reset-20261219.md) for reset evidence and rollback details.

## Deferred work (requires separate authorization)

- Retrieval/native optimization campaigns and new benchmark claims; existing experiments are project knowledge/evidence, not pending product work.
- Parser decomposition or alternative semantic frontends beyond integrated production `code-outline`.
- Flat RAM/graph capability promotion; they remain optional/experimental at baseline status.
- Public API/schema/index-format changes and release/publish/package rollout.
- Upstream/legacy migration beyond preserved compatibility evidence.
- Clean all-files-success E2E baseline and repair of the pre-existing code-outline `duplicate entity id` failures (10 JS/MJS files on HIS_EMR); owner decision required before a clean baseline can be declared. No fix or optimization was performed in the measurement task.

## Completion criteria for the current phase

A phase is complete only when affected source, tests, and specifications agree; comprehensive verification and required native/model qualification have evidence; unresolved findings are documented with rationale; and final reporting distinguishes verified work from remaining gaps.

## Completed verification (2026-12-20)

- **Code-outline fix:** code-outline duplicate-range fix at `7fc3b8ce`; clean full HIS_EMR E2E baseline, query profiles and incremental checks recorded in `docs/code-outline-fix-e2e-baseline-20261220.md`; research handoff in `docs/performance-research-handoff-20261220.md`.
