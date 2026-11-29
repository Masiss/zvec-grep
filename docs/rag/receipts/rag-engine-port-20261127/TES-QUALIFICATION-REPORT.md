# Targeted Evidence Selection — qualification report

## Verdict

**PASS for the preregistered offline/engine research gates.** No merge, push or
deploy is authorized by this receipt. The flag remains default-off.

## Implementation

- Added `fragment_recovery/targeted.rs`.
- Added opt-in `ZVEC_RAG_TARGETED_EVIDENCE=1` in `context.rs`.
- TES is an exclusive single-policy route when enabled; it does not compose with
  A1/C1/facet in this checkpoint.
- Maximum two reserve actions, 2,048 incremental bytes per action and 4,096
  total. Final pack remains <=24,576 bytes and <=64 items.
- Uses existing `ContextItem.metadata`, source-local baseline gaps, query
  filename/identifier/facet anchors and existing pool fragments only.
- No index, model, corpus, ranker, storage format or production default change.

## Frozen input and binary

- Branch/worktree: `work/recover-rag-evidence-20261126` in
  `/home/masis/src/zvec-grep-rust-rag-20261126`, checkpoint
  `3178c8fcba40697054ed564c31a6c1be200dda3c`.
- Benchmark: `rag-heldout-v2.1-20261127/benchmark.json`
  SHA-256 `a8c643d9f36f6cba8b13b47a5dd4e42b7cdb52eef4cea5d677636ce997e56b39`.
- V2.1 changes scoring only: all 32 cases/sources/gold/assertions are identical
  to v2.0; semantic assertions are primary and strict byte-exact is diagnostic.
- Research bundle `zg` SHA-256
  `f1efa21abb9f68633c0883af058ed790434703ea4e5c4c5da89cd3699eb04153`.
- Build-info reports base `dc81a58`, `dirty=true`; this is a research bundle,
  not a release promotion.

## Quality: 32 cases

C0 packs are byte-identical to frozen v2 C0 in 32/32 cases.

| Split | Arm | Strict all-gold | Semantic all-gold | Macro precision | Mean tokens | Mean bytes |
|---|---|---:|---:|---:|---:|---:|
| Rust | C0 | 4/16 | 11/16 | .079517 | 7,919.25 | 24,192.81 |
| Rust | TES | 4/16 | **16/16** | **.087753** | **7,915.13** | **24,176.75** |
| C#/SQL | C0 | 10/16 | 14/16 | .017814 | 6,519.44 | 24,098.88 |
| C#/SQL | TES | **12/16** | **16/16** | **.022327** | **6,499.00** | **23,950.69** |

- Recovered semantic evidence in H2R07, H2R08, H2R12, H2R14, H2R16, H2C06 and
  H2C15.
- Strict gains: H2C06 and H2C15.
- No strict all-gold loss, semantic loss or per-case precision regression.
- Zero integrity/coordinate/cap errors.
- CLI selected-item surface matches pack item count in 32/32 cases for both arms.

## Latency: 768 invocations

One warm-up plus 11 measured samples per case per arm; alternating arm order.

| Split | C0 p95 | TES p95 | Ratio | Failures |
|---|---:|---:|---:|---:|
| Rust | 1.5493s | 1.6109s | **1.0398x** | 0 |
| C#/SQL | 4.3365s | 4.5738s | **1.0547x** | 0 |

Both ratios meet the <=1.10 target. This is a single-host campaign, not a
production SLA.

## Tests and static checks

- Focused TES tests: **9 passed / 0 failed**.
- Full `zg-engine --lib`, serial with isolated `/tmp` TMPDIR:
  **837 passed / 0 failed / 28 ignored**.
- `cargo fmt --all -- --check`: PASS.
- `cargo clippy -p zg-engine --all-targets -- -D warnings`: remains blocked by
  **88 pre-existing diagnostics** in unrelated code/tests. No diagnostic points
  to `fragment_recovery/targeted.rs`; TES-added bool/cast/closure diagnostics
  were removed.
- Initial suite failures were environmental: TMPDIR under `/home/masis` caused
  ancestor validation to reach the real `.zvec-grep` symlink; one parallel run
  also hit an existing config lock race. Serial isolated-TMPDIR run passes.

## Clean checkpoint verification

Checkpoint `3178c8fcba40697054ed564c31a6c1be200dda3c` contains the code, tests
and documentation in one project commit. A clean release built from that commit
reports `dirty=false`. The clean smoke ran 39 packs: 32/32 C0 packs are identical
to frozen v2 and all seven TES target packs are byte-identical to the research
receipt. All 39 invocations returned rc 0.

## Remaining work

Owner review only. Do not merge to `main`, push, promote or deploy without
separate authorization.

## Artifacts

- `tes-qualification/RESULTS.json`, `GATES.json`
- `tes-qualification/latency/RESULTS.json`, `LATENCY-GATES.json`
- `tes-qualification/engine-suite-serial.log`, `clippy-final.log`
- `tes-qualification/latency-host-{before,after}.txt`
- `TES-PREREGISTRATION.md`
