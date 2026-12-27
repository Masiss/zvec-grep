# F20D7B5 source-audit remediation receipt

Date: 2026-12-27
Base `main`: `a90460fec94b55b00ebee70b6673d924dcadc6a4`
F01 commit: `d12a6469` (`fix(search): saturate adaptive recall target`)
F02 commit: `777599de` (`fix(indexing): preserve freshness digest identity`)

The independent report, finding inventory, probe sources/results, and source
file lists are retained in this directory. `sha256sum -c SHA256SUMS` passed
after the copy. The archive preserves the audit as received; this receipt
records the remediation separately. `report.md` SHA-256 is
`56027f21a2d27c317e506e15b4e199a36728ced9600e3e795128d848a0c00c03`.

## Finding disposition

### F01 — recall target overflow — fixed

`collect_adaptive_recall` now uses `saturating_mul` for the caller-provided
limit. Ordinary values keep the same target. An overflowing value saturates
instead of panicking or wrapping below the requested target; the existing
`RECALL_MAX_DEPTH` still bounds storage searches.

The product regression creates distinct FTS candidates through the real recall
function and records the requested storage depth. Before the fix, the debug
test failed with `attempt to multiply with overflow`. After the fix it passed
in debug and release, collecting 2,000 candidates and reaching depth 2,000.

### F02 — freshness digest identity collision — fixed

The digest now uses a versioned binary encoding with a length-prefixed native
path representation, fixed-width size bytes, and an explicit mtime presence
tag. Unix paths use raw `OsStr` bytes; Windows paths use their UTF-16 code
units; other targets use `as_encoded_bytes`. The sidecar version is now 2.
Reading a version 1 sidecar returns unavailable, and
`IndexingService::workspace_needs_refresh` sends unavailable probes through
the existing full status-scan fallback.

Before the fix, three product tests failed: `None` and `Some(0)` had equal
digests, the non-UTF-8 path and replacement-character path had equal digests,
and version 1 sidecars were still accepted. After the fix all seven
`freshness_probe::tests` passed. The invalid-byte path regression ran on Linux;
the Windows encoding branch was not executed on this host.

The direct sibling paths were reviewed: `snapshot_matches` already compares
the full mtime `Option`, the tree digest has one canonical encoder, and no
other recall target multiplication uses `RECALL_TARGET_FACTOR`. Other path
display calls found in these subsystems are for ranking/logging, not the
freshness sidecar identity.

## Verification receipts

Focused test commands used the cached native SDK and ORT runtime below, with
`CARGO_NET_OFFLINE=true`; no runtime was installed or changed.

| Check | Result |
|---|---|
| F01 pre-fix debug product regression | Expected failure: 0 passed, 1 failed; overflow panic in recall target multiplication |
| F02 pre-fix freshness tests | 4 passed, 3 failed; both digest collisions and v1 sidecar acceptance reproduced |
| F01 post-fix debug product regression | 1 passed |
| F01 post-fix release product regression | 1 passed; recall reached the existing 2,000-depth bound |
| F02 post-fix freshness tests | 7 passed |
| Indexed-search test group | 27 passed, 1 ignored, 0 failed; the existing synthetic RSS probe remained ignored |
| `cargo fmt --all --check` | Passed |
| `cargo clippy -p zg-engine --lib --tests` | Exit 0; emitted repository warnings. Existing warnings in `digest_of(Vec<...>)` and the pre-existing `rank_view` cast remain; no warning points to the new F01/F02 logic or regression assertions. |

Focused test commands (with the runtime environment identities below) were:

```text
cargo test -p zg-engine --lib pipelines::indexed_search::pipeline::tests::extremely_large_limit_reaches_the_supported_recall_depth -- --exact --nocapture
cargo test --release -p zg-engine --lib pipelines::indexed_search::pipeline::tests::extremely_large_limit_reaches_the_supported_recall_depth -- --exact --nocapture
cargo test -p zg-engine --lib pipelines::indexing::freshness_probe::tests -- --nocapture
cargo test -p zg-engine --lib pipelines::indexed_search::pipeline::tests -- --test-threads=1
```

Clippy output was captured during verification at the task-local ignored path
`.tmp/clippy-engine-maintenance-20261227.log`; it is not part of the product
change. The source audit's standalone primitive output is preserved in
`probes/primitive-probe-results.md`.

### Runtime identities

- Rust/Cargo: `1.98.0`.
- Native SDK: `/home/masis/.cache/zvec-grep/perf-research-20261220/target/release/libzvec_c_api.so`, SHA-256 `e83c1438d75ba64bae4bb53755411d95a34caab1c0eba51515403db160a70152`.
- ONNX Runtime: `/home/masis/.cache/zvec-grep/perf-research-20261220/target/release/libonnxruntime.so.1`, SHA-256 `3c8181b339025dd18899916357e74290029722e1d5a5778b4071a733f813420d`.
- llama.cpp external runtime manifest SHA-256: `c21ad7af887420e61a414d9989608287ffcaed2467e8f7242f7dd7a7033ddbc3`.
- Cargo target: `.tmp/engine-maintenance-target-20261227` (task-local, disposable).

## Unresolved observations

- The semantic-index tool's native WAL append failure remains an event of
  unknown cause. No artifact identity or reproducible case was available to
  attribute it to this candidate, so it is not classified as a candidate
  defect.

## SIGSEGV follow-up on current `main`

The prior failure receipt is
`/home/masis/.cache/zvec-grep/stage3-core-20261227/index-corruption-0124-sdk.log`
(SHA-256 `3f0959ff59862a48dc079f7b35a55f43d89ee0af21d2da2e2b5e54ec36bb5604`).
It records `exit_code=-11` for
`damaged_files_table_is_detected_before_it_is_used` after native storage
reported the truncated `files/0/scalar.0.ipc`. That run used the research
worktree SDK at
`/home/masis/src/zvec-grep-perf-open-20261220/.tmp/build/round71-native-0124-sdk/libzvec_c_api.so`,
SHA-256 `49c382f09a81b04300569d7f1d33c9b4e98bccdc47a9ac19325cebdd4e24d7fd`.

At `bfb8c8254e1078cb1a3e8a5c965e562ead1813be`, the same single test passed
1/1 with the verified candidate SDK
`/home/masis/.cache/zvec-grep/perf-research-20261220/target/release/libzvec_c_api.so`,
SHA-256 `e83c1438d75ba64bae4bb53755411d95a34caab1c0eba51515403db160a70152`.
`ldd`, with the test's `LD_LIBRARY_PATH`, resolved `libzvec_c_api.so` to that
exact path. Native storage still logged the expected invalid zero-byte IPC
file while the recovery assertion passed; no SIGSEGV occurred.

This failure does not reproduce under the current source and verified SDK.
The old and current SDK hashes differ, so the old receipt is not comparable to
the requested artifact. The available evidence does not establish that the
SDK difference caused the old crash; one prior failure receipt and one
current passing run cannot identify its exact root cause. No implementation
change was made for this observation, and no further retries were run.
