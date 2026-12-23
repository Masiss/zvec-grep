# B1 rank-view candidate — implementation status (2026-12-23)

## Scope

This is a task-scoped candidate for the B1 query-materialization bottleneck only. It changes no public API, persisted schema, ranking formula, native SDK, or canonical workspace/index. Worktree: `/home/masis/src/zvec-grep-perf-open-20261220`, branch `research/bottleneck-core-optimization-20261223`, HEAD `a892f0f8fa242de62b16f2ae20c0d6fd9e749660` (candidate changes uncommitted).

## Candidate mechanism

The entity-flow path now loads fully validated rank data in entity batches of at most 32, retaining IDs, file/path, source range, metadata, and fragment ownership rather than all content payloads. It uses the existing scoring policy over rank views and then hydrates only ranked top-K entities. Missing entity/file/fragment behavior and ownership validation remain covered. Fragment-flow path remains on the full-hit loader.

## Correctness evidence

- Focused rank-view parity/hydration test: PASS (1).
- Complete indexed-search unit subset: PASS (61 passed, 2 ignored).
- Storage compact-loader parity and missing-file/entity/fragment/interrupted-state checks: PASS (1 + 1 + 10).
- `cargo fmt --all -- --check` and `git diff --check`: PASS.
- Raw outputs and corrected compile/test failures are preserved in `receipts/b1-synthetic-rank-view-v1/validation/`.

## Synthetic performance gate — PASS; production qualification remains open

The predeclared matched synthetic full-vs-compact pair passed: max RSS 1,015,544→452,048 KiB (−55.49%); measured load/rank/hydration interval 1,218.013→1,221.410 ms (+0.279%, within the ≤10% slowdown limit); exact result SHA-256 match. End PSS fell 55.25%; swap was zero. The full→compact order was fixed and is not counterbalanced, so cache warming and single-pair uncertainty remain. The 1 MiB/entity fixture is deliberately memory-amplifying and does not establish a production workload benefit.

Both full and compact runs exited 0. All 128 synthetic index file hashes and stable path/type/size/mode/mtime/ctime metadata snapshots matched before and after each condition. The canonical Ricons/HIS_EMR index was neither copied nor accessed. Full raw evidence is under `receipts/b1-synthetic-rank-view-v1/summary.md`.

Preparation provenance: attempt 1 failed before writing entity rows because `FileRecord` requires a non-empty `FileSnapshot.content_hash`; the task-local partial index was removed after preserving logs. The generator now uses an explicitly synthetic deterministic marker, not a real source-content hash. Attempt 2 was correctly blocked at preflight (`MemAvailable=3.3 GiB < 4 GiB`); a later fresh preflight passed and attempt 3 created the fixture. All attempts and gates are recorded.

The candidate **passes only the synthetic mechanism gate**. Production/end-to-end benefit and repeatability remain unqualified. Keep it on the research branch and uncommitted pending a representative current-path check; do not infer a general speedup from this one pair.
