# Architecture reset plan and status

Baseline: `main` at `05ca52797a905092e8f186b86e5477a66624ba94`. The owner
approved the Rust-native architecture reset described in
[`docs/refactor/architecture-discovery-20261219.md`](docs/refactor/architecture-discovery-20261219.md).
The old staged file-refactor plan is preserved at
[`docs/refactor/refactor-plan-20261213.md`](docs/refactor/refactor-plan-20261213.md).

## Phase outcomes

| Phase | Outcome |
| --- | --- |
| R0 reconciliation | Five main stashes and experimental parser branches were classified; their content is preserved and not integrated without separate evidence. Baseline and rollback refs remain untouched. |
| R1 repository | Rust workspace and production crates moved to the repository root; TypeScript implementation retired to `docs/archive/typescript-legacy`; root path consumers, scripts, workflows and packaging updated. Historical root handoffs moved under `docs/archive/workspace-history`. |
| R2 boundaries | Public exports narrowed to real consumers (CLI rendering/types, transport inputs/instructions, daemon protocol), internal imports made explicit and protocol/transport boundaries documented. No new DTO layer or crate split introduced. |
| R3 simplification | Removed unused `clap` dependency from `zg`, dormant domain reranking/visibility/metadata code, legacy dead-code markers, redundant CLI render wrappers, test-only compatibility path gating, and wildcard imports in observability. Formatting normalized across the workspace. |
| R4 native | Pin, 86-file ordered patch stack, SDK build, ABI/glibc verification and container/CI build path consolidated; final native SDK and qualification evidence recorded in the reset report. Remaining optimization ideas stay research backlog. |
| R5 knowledge | Canonical root docs reconciled with the root workspace; historical evidence archived without rewriting provenance; verification commands and CI clippy policy aligned. |
| R6 qualification | Workspace checks, tests, native SDK verification, CLI/MCP/daemon/storage regression coverage and packaging script tests run on the reset branch; see the reset report. |

## Durable contracts

- Direct lexical retrieval and indexed retrieval remain separate execution
  paths; `ZvecGrep` typed methods and private services remain the engine
  boundary.
- Ranking, embedding defaults, index format, persisted manifests, native SDK
  patches and recovery/cancellation semantics are unchanged by this reset.
- Optional `graph`, Flat/HNSW native capabilities and code-outline extraction
  stay at their baseline feature status.
- No new framework, command bus, DTO registry or speculative optimizer is
  introduced. Further algorithm optimization, parser decomposition experiments
  and historical migrations remain separate decision tracks.
