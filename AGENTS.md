# Repository Guidelines

## Project Structure

The Rust workspace lives in `crates/`. Start with `zg` for the executable,
`zg-cli` for argument parsing and terminal output, and `zg-engine` for indexing
and search. The daemon and MCP transport live in `zg-daemon` and
`zg-transport-mcp`. Check nested `AGENTS.md` files before editing a crate.

Find engine integration tests in `crates/zg-engine/tests/` and sample inputs
in its `fixtures/` directory. Packaging lives in `npm/` and `scripts/`.
See [CONTRIBUTING.md](CONTRIBUTING.md) for native builds and GPU validation.

## Build, Test, and Development Commands

Run commands from the repository root with the toolchain pinned in
`rust-toolchain.toml`.

- `cargo build -p zg` builds the debug executable.
- `cargo run -p zg -- --rg needle .` runs a local lexical search using the embedded search engine.
- `bash scripts/check.sh` runs the standard Rust checks and tests.
- `npm run test:package` builds and smoke-tests the local npm package.

## Coding Style and Architecture

Use Rust 2024, four-space indentation, Unix line endings, and field initialization
shorthand. Use `snake_case` for modules and functions and `UpperCamelCase` for
types. Run `cargo fmt --all --check` and `cargo clippy --workspace --all-targets`.
Keep touched code free of new warnings.

Before changing ranking, persistence, or subsystem boundaries, read
[ARCHITECTURE.md](ARCHITECTURE.md) and the relevant specification in
`docs/specifications/`. Expose engine operations through typed `ZvecGrep`
methods backed by private services. Return `EngineError` for failures.

## Testing Guidelines

Add a regression test for each bug fix. Name integration test files by
behavior, such as `index_corruption_recovery.rs`. Run that suite with
`cargo test -p zg-engine --test index_corruption_recovery -- --test-threads=1`.

Run the full Rust harness with `cargo test --workspace -- --test-threads=1`.
Use one thread locally because native maintenance leases are process-wide.
CI uses nextest to isolate tests.

## Commits and Pull Requests

Follow the Conventional Commits style in recent history. Use an imperative
summary and an optional scope, as in `fix(native): preload lazy indexers before segment locks`.

In the pull request, explain the behavior change, link related issues, and
list verification commands and results. Include before-and-after measurements
for performance changes and flag any untested platforms.

## Scope, Authority, and Risk

- The current user request defines scope and autonomy. Preserve unrelated user changes and other worktrees; do not reset, overwrite, or clean them.
- Source and tests establish implemented behavior. `PRODUCT.md`, `DESIGN.md`, `ARCHITECTURE.md`, `ENGINEERING.md`, and `PERFORMANCE.md` govern their named concerns; subsystem specs and ADRs hold detailed contracts. `PLAN.md` is status/navigation, while dated research remains evidence with its original scope. Read only relevant context and traces; prefer summaries over raw output. Update canonical docs for meaningful changes and link receipts instead of duplicating history.
- Keep research experiments distinct from production behavior. State the hypothesis and counterexample before tuning; stop repeated variants when marginal expected value is low. Capture exact source/runtime/workload identity before making performance claims; historical PASS is not verification of new code.
- Read the owning spec before changing persistence, reader/writer consistency, native ABI/patches, public API, index format, durability, or compatibility. Ask the owner before a breaking public contract, backend migration, installed runtime/index/model change, merge, push, or deployment.
- Match verification to risk: use targeted tests in the development loop, then full relevant suites at integration gates; add equivalence checks for semantics-preserving changes, quality evaluation for retrieval-policy changes, and recovery/compatibility checks for lifecycle or schema changes. Reuse compatible build artifacts and the existing runner.
- When optimizing, target recovery of about 80% of realistically avoidable cost; continue only when expected marginal return justifies it.
- Inspect Git status and worktrees before branch operations. Do not modify another worktree or perform destructive cleanup. Keep parallel development isolated and only use it when the task authorizes it.
