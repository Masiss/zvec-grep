# Receipt 0142 — reuse queued commit row/byte accounting

Status: **retained as a low-risk source-level work elimination; end-to-end latency benefit not demonstrated**.

## Source evidence

In `crates/zg-engine/src/pipelines/indexing/commit_sink/sink.rs`, streaming `submit()` computes `pending_commit_row_count(&commit)` and `pending_commit_payload_bytes(&commit)` once, uses them for admission/budget checks, then accumulates the exact totals in `queue_rows` and `queue_bytes`. `flush()` then takes the immutable `Vec<PendingFileCommit>` and traverses it again with both helpers before resetting those counters. Row counting repeats path-component walks; payload accounting loops every entity, entry, graph node/edge/reference and re-reads string/vector lengths. The queue is single-owner (`&mut self`); commits are not mutated between admission and flush. These scans are therefore duplicate accounting, not required persistence work.

The exact 0141 candidate profile for the same production-default generated workload recorded **4,307 files, 98,945 native rows, 135 bulk flushes**, and 90,340 IDMap rows. Per commit, payload bytes are measured at admission and again at flush; the second pass can use the counters already accumulated. The proposed change moves `queue_files/rows/bytes` out with `mem::take` and retains debug assertions against recomputed totals (so debug tests still verify the accounting invariant, while release builds omit the scans).

## Baseline binary

The current release `zg` binary was copied to `.tmp/build/round71-zg-baseline-20261226/zg` before editing Rust. SHA-256: `2508507d7b6ef3c1f2c5e033252cebfcb52b352ea1341dbbb4bcfad1c795cfca`. `--build-info` reports build commit `7a4705981324aaea0424738249b60a817c512c46`, dirty due to then-uncommitted 0124 docs/native patch. The only Rust changes from that build commit to current HEAD were test-module wiring for targeted native writer coverage; production Rust sources, including `commit_sink/sink.rs`, match. Baseline and candidate will both load the same round71 native SDK, with daemon maps checked per run.

## Candidate code change

At flush, transfer the queued counters into the in-flight batch instead of recalculating them from every commit. Debug-only assertions compare those values with the current helper results. No storage writes, commit ordering, batch boundaries, or memory-budget admission policy changes are intended. The source diff and exact tests/measurement results are recorded below.

The authorized mission includes measured native write-path convergence; this is a bounded component comparison, not a change to the M4 policy or production defaults. Existing historical receipts are not altered.


## Verification and counterbalanced measurements

- Production-model workload: the generator's `4300` argument produced **4,307 indexed files** (10,892,764 source bytes), **98,945 native rows**, and **135 bulk flushes** (134 `queue_full`, one `pass_end`). Candidate and baseline had identical flush shape and row/file totals in both pairs.
- Native artifact: both binaries loaded the exact round71 SDK SHA-256 `49c382f09a81b04300569d7f1d33c9b4e98bccdc47a9ac19325cebdd4e24d7fd`; the runner checked each daemon's mapped library. Baseline release binary SHA-256: `2508507d7b6ef3c1f2c5e033252cebfcb52b352ea1341dbbb4bcfad1c795cfca`. Measured candidate SHA-256: `fc438c0c3ddc21e846bfa83dc56cd46fbd1038b534fb99e2f0c93ddc30cb765f`.
- Pair 1 (candidate then baseline): candidate-minus-baseline initial MCP wall **+345.4 ms**, daemon CPU **+64 ticks**, native staging preflight **+3.14 ms**. Pair 2 (baseline then candidate): wall **−195.1 ms**, CPU **−33 ticks**, preflight **−0.67 ms**. The deltas reverse with order; the unaffected native preflight control also varies. Mean wall delta is **+75.2 ms** over only two pairs. **No causal E2E latency improvement is established.** This workload is dominated by production embedding and native I/O; the scan elimination is a smaller Rust-side component.
- Both sides in both pairs completed the initial index with 4,307 added / zero failed. After daemon restart, each added one new file, retained 4,307 unchanged, and reported zero failed. This is a restart/incremental diagnostic, not a substitute for the broader pending clean 0122 E2E qualification.
- Exact-SDK full serial `zg-engine` test binary: **914 passed, 0 failed, 33 ignored** (65.66 s), with loader trace showing the round71 SDK. An earlier `cargo test` wrapper attempt loaded the stale `.tmp/build/cargo-target/debug/libzvec_c_api.so` instead and failed two native writer tests; that run is invalid for candidate verdict and is preserved as a loader-mismatch diagnostic.
- `cargo fmt --all --check`, `git diff --check`, `cargo build -p zg --release`, and `cargo clippy -p zg-engine --all-targets` passed. Clippy reports 249 existing warnings (137 duplicated); none point at the changed flush-accounting lines. The final post-rustfmt release rebuild SHA-256 is `bce022df6af92ff0db9469e50ebce3e705922456bd521ab74550c64fea739dfe`; the measurements used the preserved pre-rustfmt candidate artifact above. The only intervening source edit was rustfmt line wrapping in the debug assertions; no benchmark claim is made from the final rebuild.

## Decision

Keep the change because release builds eliminate two redundant per-commit traversals at each flush while preserving the admission-time accounting values, queue boundaries, ordering, and memory-budget decisions. Debug/test builds recompute inside assertions to validate the invariant. The paired workload is too noisy and component-diluted to justify an end-to-end speed claim; do not report the +75 ms two-pair average as a regression or improvement. No change to 0121 or 0122, and no change to production model/defaults.
