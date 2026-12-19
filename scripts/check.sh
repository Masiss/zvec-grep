#!/usr/bin/env bash
set -euo pipefail

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
workspace_dir="$(cd -- "${script_dir}/.." && pwd)"
cd "${workspace_dir}"

cargo fmt --all --check
for package in zg-engine zg-engine-macros zg-daemon-protocol zg-cli zg-host-native zg-llama-native zg-observability zg-testkit zg-transport-mcp zg-daemon zg zg-zvec-fp16; do
  cargo check --locked --package "${package}" --all-targets
done
# Match CI: report pre-existing engine pedantic warnings without blocking.
cargo clippy --locked --workspace --all-targets
# Process-wide native maintenance leases are nextest-isolated in CI; serialize
# local cargo test threads so deterministic integration tests preserve that isolation.
cargo test --locked --workspace -- --test-threads=1
cargo metadata --locked --no-deps --format-version 1 >/dev/null
env -u ORT_DYLIB_PATH node --test scripts/npm-*.test.mjs npm/meta/install.test.cjs
