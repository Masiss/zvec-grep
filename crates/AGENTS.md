# Rust workspace guidance

Read [`../AGENTS.md`](../AGENTS.md) first. This file adds Rust-specific
invariants only; it does not grant authority, expand the current task, or
override the root repository policy.

## Scope

- This guidance applies to `rust/` and its crates.
- The canonical development branch is `main`, based on the locally promoted
  `rust-v0.3.0-rc.3` (`6cd4bde`) and the RC3 handoff. The main worktree is
  `/home/masis/src/zvec-grep`; the dogfood worktree
  `/home/masis/src/zvec-grep-core-20261124` is detached at canonical `main`.
  Read `rust/docs/continuation-20261125-rc3-promotion.md` first for current
  runtime, index, rollback and next-session state. Historical release tags and
  upstream comparison refs stay unchanged.
- Read `rust/docs/branch-recovery-status.md` for active recovery state. Documents
  under `rust/docs/archive/v1/` describe the retired 0.7.2-era fork; their PASS,
  installed-state and next-action statements do not qualify this 0.8.0 runtime.
- Do not change production defaults, storage format, zvec pin, dependency lock,
  benchmark authorization, or release policy without explicit authorization.

## Navigating or refactoring Rust

- Start from [the architecture entry points](ARCHITECTURE.md#where-to-start).
  For changes to locks, task lifecycle, or persistence, read the owning code,
  callers, and the relevant failure test before inferring behavior from a match.
- For file moves or extractions, follow the [active refactor plan](../PLAN.md):
  ~300 lines is a readability target, not a hard cap. Keep changes to behavior
  and native performance separate from code moves.

## Build and test

Use an absolute `TMPDIR` with no `..` component; a relative or `..` path breaks
MCP path fixtures for environmental reasons:

```bash
export TMPDIR=/home/masis/src/zvec-grep/.tmp
# or another absolute scratch directory inside the active worktree
```

Focused/full verification commands:

```bash
cargo test -p zg-engine --lib
cargo test -p zg-engine
cargo test -p zg-daemon
cargo test -p zg-cli
cargo test -p zg-transport-mcp
cargo test -p zg-daemon-protocol
cargo test -p zg-zvec-fp16
cargo test -p zg-host-native
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo build -p zg --release
```

- Prefer focused tests first, then the relevant suites. Report exact commands,
  counts, and failures; do not claim verification that did not run.
- Do not weaken a test to obtain PASS. Treat a known `#[ignore]` reason as
  evidence, not as permission to remove the gate.
- The executable package is `zg`; `zg-cli` is its supporting library and building
  that library alone does not verify the CLI executable.
- The release CLI needs the native `libzvec_c_api.so` next to the binary or under
  its `$ORIGIN/../lib` runpath. zvec 0.8.0 embeds the default Jieba dictionary;
  external dictionary files are an optional compatibility override, not a
  runtime prerequisite. `zg --build-info` reports frozen provenance. Do not symlink an installed local `zg` directly
  to a disposable `target/` directory; `cargo clean` will break it.

## Native and storage invariants

- zvec 0.8.0 rejects readers/writers during native `optimize()`; the M3-B
  handle-based outside-lock scalar maintenance path is **blocked**. Do not
  re-enable it or treat 0.7.2 Gate H/I as evidence for 0.8.0.
- Preserve the safe finalization design: fragment optimize outside the store
  state lock; directory/entity/file optimize under the lock; durable
  `optimize.pending` and writer-generation debt.
- Check `CURRENT_INDEX_VERSION` and `GC_LAYOUT_VERSION` in
  [`workspace/mod.rs`](crates/zg-engine/src/workspace/mod.rs) and the corresponding
  manifest checks before changing compatibility behavior. Do not add in-place
  migration or imply downgrade compatibility without an owner decision and tests.
- The M2 `reconciliation/` sidecar is additive and optional. Missing, corrupt,
  torn, oversized, incompatible, symlinked, or non-regular sidecars must remain
  non-fatal. Never make sidecar repair a prerequisite for canonical queries.
- Before changing deferred maintenance, read the daemon's
  [`workspace_runtime/lifecycle.rs`](crates/zg-daemon/src/workspace_runtime/lifecycle.rs)
  and the engine maintenance path. Preserve the quiet-marker and active-job
  gates; changes to deferral policy require owner authorization, storage-growth
  bounds, and benchmark evidence.

## Benchmarks and evidence

- Do not run a new benchmark, reuse an operation ID, raise a resource limit, or
  change a benchmark policy without explicit authorization.
- Preserve historical receipts and policy v1 fields. New harness code must use a
  versioned reader for old receipts; never rewrite evidence in place.
- Harness plans and development tracks live in `rust/docs/`, not repository-root
  `docs/` (that tree is upstream product documentation) and not in a per-crate
  `MEMORY.md`.
- M4-specific policy and evidence stay under `research/m4-native/`; follow its
  nested `AGENTS.md` there.

## Documentation placement

- Implementation/refactor plans: `rust/docs/`.
- Track index: `rust/docs/development-tracks.md`.
- M4 policy/evidence: `research/m4-native/docs/` and
  `research/m4-native/results/`.
- Historical RC gates/evidence: `docs/release/`. New recovery verification:
  `rust/docs/branch-recovery-status.md`; do not overwrite historical receipts.
- Current continuation and operational state:
  `rust/docs/continuation-20261125-rc3-promotion.md`.
- Do not create new root-level handoff or plan files for this workstream.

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
