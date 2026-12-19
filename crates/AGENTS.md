# Rust workspace guidance

Read [`../AGENTS.md`](../AGENTS.md) first. This file adds Rust-specific
invariants only; it does not grant authority, expand the current task, or
override the root repository policy.

## Scope

- This guidance applies to the repository root Rust workspace and its crates.
  The workspace and production crates live at the repository root (`Cargo.toml`,
  `crates/`); `crates/zvec-rust` remains excluded from workspace members.
- Canonical project knowledge is in the root `README.md`, `ARCHITECTURE.md`,
  `CONTRIBUTING.md`, `PLAN.md` and this guidance. Historical handoffs, plans,
  architecture discovery and research evidence live under `docs/refactor/`,
  `docs/archive/` and `docs/`; their branch/worktree/installed-state statements
  are historical evidence, not current instructions.
- Do not change production defaults, storage format, zvec pin, dependency lock,
  benchmark authorization, or release policy without explicit authorization.

## Navigating or refactoring Rust

- Start from [the architecture entry points](../ARCHITECTURE.md#where-to-start).
  For changes to locks, task lifecycle, or persistence, read the owning code,
  callers, and the relevant failure test before inferring behavior from a match.
- Follow the current [reset plan](../PLAN.md) and [architecture map](../ARCHITECTURE.md).
  Keep behavior, validation and native performance changes separate from pure
  file moves; prefer deletion and simplification over new abstractions.

## Build and test

Use an absolute `TMPDIR` with no `..` component; a relative or `..` path breaks
MCP path fixtures for environmental reasons. Use a task-specific absolute
scratch directory outside the repository (or `mktemp -d`).

Focused/full verification commands (from the repository root):

```bash
cargo test -p zg-engine --lib
cargo test -p zg-engine
cargo test -p zg-daemon
cargo test -p zg-cli
cargo test -p zg-transport-mcp
cargo test -p zg-daemon-protocol
cargo test -p zg-zvec-fp16
cargo test -p zg-host-native
cargo fmt --all --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc -p zg-engine --no-deps
cargo test --workspace
cargo build -p zg --release
```

Native SDK builds use `native/build.sh` and `ZVEC_LIB_DIR` (see
[`native/README.md`](../native/README.md)); do not silently fall back to the
unpatched crates.io SDK when verifying maintenance or staging paths.

- Prefer focused tests first, then the relevant suites. Report exact commands,
  counts, and failures; do not claim verification that did not run.
- Do not weaken a test to obtain PASS. Treat a known `#[ignore]` reason as
  evidence, not as permission to remove the gate.
- The executable package is `zg`; `zg-cli` is its supporting library and building
  that library alone does not verify the CLI executable.
- The release CLI needs the native `libzvec_c_api.so` next to the binary or under
  its `$ORIGIN/../lib` runpath. zvec 0.8.1 embeds the default Jieba dictionary;
  external dictionary files are an optional compatibility override, not a
  runtime prerequisite. `zg --build-info` reports frozen provenance. Do not symlink an installed local `zg` directly
  to a disposable `target/` directory; `cargo clean` will break it.

## Native and storage invariants

- The patched zvec 0.8.1 rejects readers/writers during native `optimize()`; the M3-B
  handle-based outside-lock scalar maintenance path is **blocked**. Do not
  re-enable it or treat 0.7.2 Gate H/I as evidence for this SDK.
- Preserve the safe finalization design: fragment optimize outside the store
  state lock; directory/entity/file optimize under the lock; durable
  `optimize.pending` and writer-generation debt.
- Check `CURRENT_INDEX_VERSION` and `GC_LAYOUT_VERSION` in
  [`workspace/mod.rs`](zg-engine/src/workspace/mod.rs) and the corresponding
  manifest checks before changing compatibility behavior. Do not add in-place
  migration or imply downgrade compatibility without an owner decision and tests.
- The M2 `reconciliation/` sidecar is additive and optional. Missing, corrupt,
  torn, oversized, incompatible, symlinked, or non-regular sidecars must remain
  non-fatal. Never make sidecar repair a prerequisite for canonical queries.
- Before changing deferred maintenance, read the daemon's
  [`workspace_runtime/lifecycle.rs`](zg-daemon/src/workspace_runtime/lifecycle.rs)
  and the engine maintenance path. Preserve the quiet-marker and active-job
  gates; changes to deferral policy require owner authorization, storage-growth
  bounds, and benchmark evidence.

## Benchmarks and evidence

- Do not run a new benchmark, reuse an operation ID, raise a resource limit, or
  change a benchmark policy without explicit authorization.
- Preserve historical receipts and policy v1 fields. New harness code must use a
  versioned reader for old receipts; never rewrite evidence in place.
- Harness plans and development tracks live in `docs/`, not repository-root
  `docs/rag/` and `docs/release/` (research/release records) and not in a per-crate
  `MEMORY.md`.
- M4-specific policy and evidence stay under `research/m4-native/`; follow its
  nested `AGENTS.md` there.

## Documentation placement

- Canonical implementation/architecture/reset guidance: root `PLAN.md`,
  `ARCHITECTURE.md`, `CONTRIBUTING.md` and `README.md`.
- Architecture discovery and task reports: `docs/refactor/`; current research
  and engineering evidence: `docs/`; m4-specific policy/evidence stays under
  `research/m4-native/`.
- Historical handoffs, performance records, upstream audits, pre-reset plans
  and retired implementations: `docs/archive/` (`workspace-history/`,
  `v1/`, `typescript-legacy/`). Preserve them as evidence; do not overwrite
  historical receipts or rely on archived paths as current instructions.
- Do not create new root-level handoff files; update the canonical docs above
  and record current verification in the active task report.

## Reporting

When finishing a Rust change, report:

- what changed (crates/files);
- exact tests, clippy/fmt, and release build results;
- any ignored tests and why;
- what remains blocked or unverified;
- whether an RC, benchmark policy, default, or storage format was touched.

If a fixable test/build defect is within the authorized work, repair it and
rerun the relevant checks rather than reassigning it. If a safety or
authorization gate rejects an operation, preserve the refusal and do not retry
it automatically.
