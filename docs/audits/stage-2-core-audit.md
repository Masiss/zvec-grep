# Stage 2 Core Audit — Independent Review Entry Point

Status: **independent source audit recorded** in [`stage-2-independent-core-audit-20261226.md`](stage-2-independent-core-audit-20261226.md). The report is not a release qualification or merge approval; it records unresolved product-contract and native-cache gates. This document remains a bounded scope/evidence map, not a clean bill of health or authorization to change contracts.

## 1. Authority and starting snapshot

Read the five canonical overviews first: [`PRODUCT.md`](../../PRODUCT.md), [`DESIGN.md`](../../DESIGN.md), [`ARCHITECTURE.md`](../../ARCHITECTURE.md), [`ENGINEERING.md`](../../ENGINEERING.md), [`PERFORMANCE.md`](../../PERFORMANCE.md), and [`docs/specifications/`](../specifications/README.md). [`docs/README.md`](../README.md) defines provenance and conflict resolution. Current source/tests define implemented behavior; product and subsystem specs define intended contracts; project receipts preserve evidence and failed/rejected approaches.

Before this documentation commit, the source/research checkpoint was `a4431dd0` on `research/bottleneck-core-optimization-20261223`; re-pin the actual audit baseline rather than assuming that SHA remains HEAD. Useful history anchors include the architecture reset/alignment (`3e2fb92f`), code-outline correctness fix (`7fc3b8ce`), Flat-default decision/implementation (`3d91203e`), and native write changes (`d011860d`, `86329b86`, `830ecaea`, `bbd7375a`, `636052e9`, `e36df977`) followed by convergence evidence (`28ede32d`, `a4431dd0`). Review the surrounding commits and parent source, not only this list.

At entry, record `git rev-parse HEAD`, branch, `git status --short --branch`, and all worktrees. The current candidate includes the native build/cache commits; audit them at the pinned HEAD. Preserve the separate dirty `main` worktree and do not stage, revert, push, or merge implicitly. Record the exact native pin/patch stack, Rust/native toolchain, executable hash, loaded native-library path/hash, model/config and test command for every claim.

## 2. Scope

Review core correctness and contract integrity across the Rust workspace, native SDK/FFI, persistence and recovery, daemon/MCP/CLI boundaries, model/authorization, ignored tests, compatibility and performance-resource tradeoffs. The intended output is a source-backed finding set and evidence gaps, not an optimization patch series. Do not reopen the native write optimization campaign by default; any proposed implementation change needs an independently reproduced defect or a user-authorized question.

Initial review should be read-only. Tests are appropriate when they do not mutate a live user workspace, delete or rebuild unowned artifacts, require an unapproved network/model download, or collide with an active measurement. Before expensive tests/builds, inspect disk, memory, processes and the current worktree. Use a separate worktree for any later fix; preserve existing receipts and dirty files.

## 3. Finding classes

Use these labels distinctly; a missing test is not a defect, and a documented tradeoff is not automatically debt.

- **Known defect** — a reproducible behavior contradicts a current product or subsystem contract.
- **Suspected risk** — a concrete mechanism/precondition could violate a contract, but reproduction/evidence is incomplete.
- **Missing evidence** — the behavior may be correct, but required platform, artifact, workload, lifecycle or production qualification has not been established.
- **Intentional tradeoff** — a consciously preserved cost/behavior protects another contract or follows an owner decision; record the cost and scope.
- **Historical / superseded** — preserve provenance, but do not present old status or measurement as current behavior without revalidation.

No Stage 2 findings are asserted here. The campaign’s open evidence limits are real but are not findings of product incorrectness.

## 4. Review sequence and source map

| Domain | Start here | Questions and evidence to inspect |
|---|---|---|
| Product and public API | `PRODUCT.md`, `docs/specifications/contracts.md`, `crates/zg-engine/src/api/` | Are CLI/MCP/engine operations consistent? Are typed errors, route options, result provenance and compatibility guarantees preserved? |
| Read-side retrieval | `crates/zg-engine/src/pipelines/path_search/`, `pipelines/indexed_search/`, `api/context/`; `retrieval-context-rag.md` | Direct `--rg` remains separate from indexed retrieval; verify lexical/FTS/vector/fusion, ranking, context bounds, source ranges, freshness and fallbacks. |
| Write-side and persistence | `pipelines/indexing/`, `storage/`, `workspace/`; `indexing-storage.md` | Trace clean build vs incremental mutation, single-writer admission, commit/finalize, publication, WAL recovery, tombstones, reopen and subsequent writes. Verify collection/store lifetimes and every durability/error edge. |
| Native SDK and FFI | `native/`, `crates/zvec-rust/`, `crates/zg-engine/src/storage/`; `native.md` | Confirm pin/patch order, build fingerprint/ABI, exact loaded library, native ownership, lock order, close semantics, cross-toolchain compatibility and packaging. Do not assume host and container artifacts are interchangeable. |
| Models and authorization | `models/`, `authorization/`, `workspace-config-authorization.md` | Verify artifact integrity, runtime selection/leases, cache behavior, local/remote boundaries, grants/revokes, scope, redaction and failure cleanup. |
| Daemon, MCP and CLI | `crates/zg-daemon/`, `zg-transport-mcp/`, `zg-cli/`, `zg/`; `interfaces-daemon.md` | Check protocol/version behavior, parity, cancellation, queue/shutdown lifetimes, status/error mapping, stdout/stderr and install/upgrade compatibility. |
| Ignored and historical tests | `rg -n '#\[ignore|ignored' crates`; test output and receipts | Inventory all ignored tests, why each is ignored, whether equivalent coverage exists, whether an ignored test is stale, and what exact evidence would safely re-enable it. Do not count ignored as passed. |
| Performance and resource tradeoffs | [`PERFORMANCE.md`](../../PERFORMANCE.md), campaign receipts | Separate component from whole-workload effects; inspect source manifests, nesting, memory/disk/segment growth, background work, contamination and artifact identity. No global cost floor or production qualification is established. |
| Security/privacy | authorization, config, daemon origin/token checks, install and logging paths; relevant subsystem specs | Trace trust boundaries, path/scope validation, secret handling, remote calls, filesystem permissions and failure behavior. Mark hypotheses separately from reproduced vulnerabilities. |
| Architecture and change impact | [`ARCHITECTURE.md`](../../ARCHITECTURE.md), crate/module tests | Trace callers and resource owners; distinguish crate dependency from architectural dependency; review compatibility and blast radius before recommending moves. |

## 5. Existing evidence and its limits

- Architecture ownership/reset and the code-outline duplicate-entity fix have historical source, tests and E2E evidence in [`docs/architecture-reset-20261219.md`](../architecture-reset-20261219.md), [`docs/specifications/alignment-plan.md`](../specifications/alignment-plan.md), and [`docs/code-outline-fix-e2e-baseline-20261220.md`](../code-outline-fix-e2e-baseline-20261220.md). The 2026-12-20 E2E used an HNSW profile before the current Flat default and is not a current global candidate qualification.
- The 0121–0125 and queue-accounting native write work is summarized in [`PERFORMANCE.md`](../../PERFORMANCE.md), [`STATE.md`](../../.research/bottleneck-core-optimization/STATE.md), and the linked receipts. Current verdict: component-level convergence; global E2E pending; no global cost floor; not production-qualified.
- An exact candidate SDK serial `zg-engine` suite recorded 914 passed, 0 failed, 33 ignored. This is strong scoped evidence, not full-workspace, package, all-platform, all-model, long-running or production evidence.
- The historical test suite contains ignored tests. Audit their intent and evidence individually; do not remove `#[ignore]` or bulk-enable expensive/native/model tests without examining isolation, resource and environment requirements.
- Earlier SDK identity mismatches, contaminated measurements and corrected runners are preserved in the receipts. Reuse their findings; do not replay them without a specific unresolved question.

## 6. Verification and reporting contract

For every finding, provide:

1. Stable ID, class, severity and confidence.
2. Exact source path/symbol and current commit; relevant callers/data/control flow and violated invariant.
3. User impact and concrete preconditions; distinguish reachable behavior from theoretical possibility.
4. Existing tests/evidence, gaps and whether a minimal reproduction was run. Include full command, environment, exact loaded artifact identity and exit status.
5. Proposed remediation or explicit reason no change is recommended; compatibility, migration, resource and rollback implications.
6. Follow-up test/qualification needed and whether it is in audit scope or requires owner authorization.

Report the final inventory by class, including “none found” only for domains actually reviewed. Preserve contrary evidence and failed attempts. Do not claim security, correctness, performance, release or production qualification from a partial review. The audit ends when the agreed domains are reviewed or each remaining domain has a concrete evidence/tooling/authority blocker—not when a checklist is merely opened.
