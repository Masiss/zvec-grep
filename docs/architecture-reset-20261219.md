# ZVEC-GREP architecture and repository reset — 2026-12-19

Status: complete; implementation alignment checkpoint `3e2fb92f9a287392cb84dda1b021c73bb315f05a` merged fast-forward into `main` from pre-reset baseline `05ca52797a905092e8f186b86e5477a66624ba94` on 2026-12-19/20, preserving commit history. All R0–R6 and alignment work remains local (not pushed). Discovery input:
[`refactor/architecture-discovery-20261219.md`](refactor/architecture-discovery-20261219.md). Post-merge measurement and its caveat: [`post-reset-e2e-baseline-20261219.md`](post-reset-e2e-baseline-20261219.md).

## R0 — outstanding-work reconciliation

- Baseline `main` and rollback refs were preserved; no unbacked evidence was
  deleted. The integration worktree is the only added worktree.
- Five `main` stashes remain available: pre-integration preservation (`stash@{0}`,
  `stash@{1}`), RAG/engine-merge recovery snapshots (`stash@{2}`, `stash@{3}`) and
  the 2026-10-14 local-fix snapshot (`stash@{4}`). Their semantic comparison
  against `main` showed superseded/local snapshots, unqualified changes or
  research decomposition rather than missing production integration; they stay
  untouched as recovery evidence.
- Parser-decomposition branches (`exp/parse-20261214`,
  `experiment/code-parser-20261215`) and other historical `work/*` branches stay
  as research history and were not promoted into production, matching the
  approved code-outline boundary.
- Discovery and pre-reset planning records are preserved in `docs/refactor/`;
  retired root handoffs/performance/audit records moved to
  `docs/archive/workspace-history/`.

## R1 — repository restructuring

Commits before this report's verification commit:

- `0bac5c77` moved the Cargo workspace/production crates to the repository root.
- `b0471fce` removed the active TypeScript tree and TypeScript-only workflows,
  archived its implementation under `docs/archive/typescript-legacy/`, and
  updated root path consumers in scripts, workflows, packaging and native
  release tooling.
- Root npm tooling remains only as JS packaging/install tooling for the Rust
  binary (not a TypeScript product implementation).

## R2 — architecture boundaries

- Narrowed `zg-cli` public re-exports to the actual consumers used by the
  binary/transport, keeping test-only helpers crate-private.
- Narrowed `zg-transport-mcp` root exports: input/schema/toolset internals are
  module-private; only server and operation/status provider contracts remain
  public. Consent continuation imports inputs directly instead of routing via
  root re-exports.
- Removed root/public-crate leakage of test-only or unused helpers; kept the
  typed `ZvecGrep` API and private engine services intact. No redundant DTO
  crate, command bus or adapter registry was introduced; daemon wire DTOs stay
  in `zg-daemon-protocol` and MCP adapters stay in `zg-transport-mcp`.
- Reconciled CI package checks to cover all workspace members (`zg-observability`,
  `zg-llama-native`, `zg-engine-macros`) and fixed remaining root-relative
  workflow paths (`workspaces`, ONNX audit path).

## R3 — implementation simplification

Commit `db8e8ed0` (plus formatting commit `5eade9ec`):

- Removed unused direct `clap` dependency from `zg` and updated `Cargo.lock`.
- Removed dormant dead-code placeholders: `Language`/`Visibility` string
  helpers, `RerankScore` contract, legacy seal/optimize dead-code wrappers,
  `_keep_*` marker functions and dead-code allowances in production code.
- Gated test-only compatibility helpers (`encode_batch`, legacy whole-collection
  optimize paths) with `#[cfg(test)]` instead of production dead-code allowances.
- Removed redundant CLI output wrappers (`write_info_result`,
  `write_context_result`), converted remaining legacy wrappers to test-only
  paths where their sole consumers are renderer tests, and cleaned redundant
  internal exports/imports.
- Cleaned observability wildcard imports and explicit dependency boundaries;
  fixed the extra log-format compatibility fields via explicit serde renames
  without changing manifest/config acceptance.
- Applied workspace-wide rustfmt (57 files) as an isolated semantic-neutral
  commit because the baseline merge failed `cargo fmt --check`.

## R4 — native infrastructure

- Pin remains `8f6d600db769dcabf92f7af11a8242453b7ae5bf`; ordered patch stack is
  unchanged (86 patches 0001–0090 with retired gaps 0019–0022; concatenated
  ordered patch contents SHA-256
  `c58ba95714ba1757ddc656c9ab73144f897692cd00e9241a9a6bda373b3fef90`;
  `sha256sum` over the named patch files SHA-256
  `c69ad8e21e69b602b773917c9a63b3d77767456053772ae2fc62bad2d88d0da3`).
- `native/README.md` now records the real patch series, Ubuntu 20.04 gcc-10 /
  static OpenSSL toolchain, container build path, cache/stamp workflow,
  verification contract and unqualified target caveats.
- `native/build.sh` now removes untracked patch-added files before reapplying
  the ordered stack so a failed or interrupted SDK build can be retried without
  manual cleanup (the stamp hash still covers the script itself).
- Final SDK: built in Ubuntu 20.04 with GCC/G++ 10 and static OpenSSL using the
  release `native/build.sh` path; `native/build.sh --check` matched stamp
  `linux-x86_64-0b9f64227b70098fb83fb41cab119da190f772df0020ae786d1ed2fe7819cea5`;
  `native/verify.sh` passed;
  `libzvec_c_api.so` sha256 `1e80a44bff3476b4324de5c8f7dd68bf427c671236ef67d73d98fd6296aca6e3`;
  max symbol version `GLIBC_2.30` (target <=2.31); NEEDED libraries are only
  libc/libm/libdl/librt/libpthread/ld-linux (static OpenSSL/libstdc++).
- Native C API suite: 92/92 passed in fallback mode and 92/92 in bulk-HNSW
  mode (non-root execution so permission-failure cases are exercised).
- Added native gtest cases (targeted): `HnswContextUpdateTest.*` 2/2,
  `FlatStreamerTest.FlatIterator*` 2/2 and `IndexInterface.FlatDirectMerge*`
  2/2 passed with `ZVEC_SKIP_TESTS=OFF`; the `index_interface_test` target
  needed the static libcrypto archive appended via `CMAKE_CXX_STANDARD_LIBRARIES`
  because that pre-existing upstream test target omits `OpenSSL::Crypto` from
  its link libraries (product patch stack unchanged).

## R5 — knowledge and engineering consolidation

- Root canonical docs reconciled with the root workspace: `PLAN.md`,
  `ARCHITECTURE.md`, `CONTRIBUTING.md`, `README.md`, `crates/AGENTS.md` and
  `research/m4-native/AGENTS.md`; `docs/README.md` provides the documentation
  map. Historical files stay preserved under `docs/archive/`.
- `scripts/check.sh`, `CONTRIBUTING.md` and `package.json` now match CI's
  non-blocking clippy policy (pre-existing engine pedantic debt is reported,
  not turned into a false pass gate) and run the full npm/script test set.
- `crates/AGENTS.md` no longer points at stale pre-reset worktrees/branch
  instructions or the old 0.8.0 SDK description; canonical verification uses
  the root workspace docs.

## R6 — qualification

- Full qualification uncovered and fixed test-only/path drift left by the
  workspace move and earlier product changes:
  - repository-relative paths in `crates/zg-engine/build.rs`, the evidence
    example, and eight `rag_candidate` tests (`../../../` -> `../../`);
  - `ServerShape` token templates in `crates/zg-cli/src/install.rs` emitted
    `${{TOKEN}}` / `${{env:TOKEN}}`; templates now emit `${TOKEN}` /
    `${env:TOKEN}` as documented and expected;
  - stale assertions for the `code` tokenizer (not `jieba`), manifest index
    version 5 (not 3), and deduplicated nested `store.js` outline;
  - nine denied clippy lints in engine test fixtures (`unwrap`/`unimplemented`)
    replaced with `expect`/`unreachable`.
- `scripts/check.sh` now matches CI's locked package checks and non-blocking
  clippy policy, and serializes local cargo test threads (`--test-threads=1`)
  because CI nextest isolates process-wide maintenance leases per test; no test
  is filtered or skipped. `CONTRIBUTING.md` and `package.json` mirror the
  serial local command.
- Workspace gate (`scripts/check.sh` with clean observability environment):
  exit 0 — fmt, 12 locked package checks, non-blocking workspace clippy (exit
  0), cargo tests 58 test binaries / 1656 passed / 0 failed / 34 ignored,
  metadata, and npm/install script tests 158 total / 156 passed / 2 failed 0
  (2 skipped platform-specific).
- Additional checks: `RUSTDOCFLAGS="-D warnings" cargo doc --locked -p zg-engine
  --no-deps` exit 0; CI ORT script tests 6 + 4 passed. Raw logs are in
  `/home/masis/.cache/zvec-grep/architecture-reset-20261219/receipts/`.
- Clean-checkout build/smoke from `git archive afb086fd` (clean tree without
  `.git`, shared dependency target): `cargo build --locked -p zg` exit 0 in
  56.57s; CLI `--rg needle . --color never` found the fixture (`needle.txt`) and
  `--version` printed `0.4.0-rc.4`, both exit 0 under a clean environment.
  The first smoke invocation inherited the agent shell's observability
  variables and failed closed; the sanitized rerun and receipt are preserved
  under the task receipt directory.
- Native SDK and tests: see R4 (SDK stamp/symbols/NEEDED/GLIBC, 92/92 C API
  fallback + bulk, targeted gtest 6/6).
- Environment note: the agent shell exported `ZVEC_GREP_OBSERVABILITY_*`
  without `ZVEC_GREP_OBSERVABILITY=1`; auth tests fail closed in that state.
  The gate was rerun after unsetting those shell variables (CI does not set
  them), and the failed attempt log is preserved in the external receipts.
- No performance benchmark was run: this reset changes repository/package
  layout, dead/test-only code, docs, checks and narrow test/install fixes; it
  does not claim retrieval throughput changes.

## Post-merge closure (2026-12-20)

- `architecture-reset-20261219` fast-forwarded `main` from `05ca52797a905092e8f186b86e5477a66624ba94` to `3e2fb92f9a287392cb84dda1b021c73bb315f05a`; branch/stash/worktree/research assets were not deleted; no push, merge commit, release, install or runtime restart occurred.
- Verified final alignment qualification receipt `alignment-check-sh-clean.log` SHA-256 `49e8b1e69fd6e9b97b28d393182848cca96691757eb69483e4454cd1133c445d` (working tree clean at merge; binding code checkpoint `44cb67fb`).
- Post-merge single HIS_EMR E2E baseline: `docs/post-reset-e2e-baseline-20261219.md`; raw evidence `/home/masis/.cache/zvec-grep/architecture-reset-baseline-20261219/`. It records 62.31 s index wall, 1.86 GB max RSS, 2.385 GiB physical writes, 13,901/13,911 files covered and 10 `duplicate entity id` failures (pre-existing code-outline integration at `05ca5279`, not fixed here; clean baseline requires owner decision).

## Residuals / deferred tracks

- Pre-existing engine clippy pedantic warnings remain non-blocking per CI
  policy and are not part of this reset.
- Native algorithm optimization candidates (further HNSW build/query tuning,
  FTS/Arrow copy removal, deeper scalar storage work) remain backlog/research;
  no new optimization or benchmark campaign was opened.
- ARM64/macOS/Windows native package wiring remains unqualified beyond the
  existing Linux x86_64 evidence; the native README records the exact caveat.
- Historical stashes and experimental branches are retained untouched for
  separate owner review.
