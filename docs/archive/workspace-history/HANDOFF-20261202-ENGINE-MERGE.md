# Handoff — engine merge audit, performance work and open decisions (2026-12-02)

Written at the end of a long session. Read this together with `ENGINE-PERF-20261202.md` (measurements)
and `UPSTREAM-AUDIT-20261201.md` (merge register, §B ports, §C measurements, §D pending).

## 1. Objective and status

Objective of the session: port the accepted upstream fixes into the fork, fix the defects found while
measuring them, and audit whether the merge introduced or left a bottleneck in indexing.

Status: **PARTIAL**.

- Upstream ports on the branch: done (`#380`, `#381`, `#396`, `#451`, `#456`, plus test-isolation commits).
- Local defects found and fixed: binary content retried on every pass (`99be2e18`), skipped content not
  persisted (`f4fded2e`), crashed/damaged index unusable forever (`ed973f6f`), damaged non-fragment table
  trusted (`481721d2`).
- Measurements: done, consolidated in `ENGINE-PERF-20261202.md`.
- Not done: per-stage CPU/RSS instrumentation, `#409` (zvec 0.8.1 WAL recovery), staged publish for
  incremental updates, status single-flight coalescing, liveness above ~200 events/s.

## 2. Repository state

| Item | Value |
|---|---|
| Branch under work | `work/upstream-jsonc-safe-20261202` |
| Branch HEAD | `481721d2` |
| Branch worktree | `/home/masis/src/zvec-grep-upstream-audit-20261201` (clean) |
| `main` HEAD | `3a46a242` (docs) |
| `main` worktree | `/home/masis/src/zvec-grep` — **dirty with the owner's RAG docs; do not revert** |
| Remote | branch **not pushed** (`git ls-remote origin 'refs/heads/work/*'` has no such ref) |
| Other worktrees present | `zvec-grep-owner-nom-20261201` (`work/behavior-card-20261201`), `zvec-grep-rust-rag-20261126` (`work/recover-rag-evidence-20261126`) — pre-existing, leave alone |

Branch commits on top of `main`, newest first:

| Commit | Content |
|---|---|
| `481721d2` | `verify_storage` reads `files.list()` + `directories.load()` before fragment verification |
| `ed973f6f` | rebuild a stored index that can no longer be opened (`is_unusable_index`, probe before clean scan) |
| `f4fded2e` | persisted `FileIndexStatus::Skipped { reason }`, codec row, `mark_file_skipped`, diff/pending semantics |
| `99be2e18` | binary content becomes a skip (`DecodeFailure::{Binary, MalformedBom}`) — superseded by `f4fded2e` |
| `ae1a9119` | `#380` port plus duplicate-key rejection at both parse entry points |
| `007c760a` | daemon test for failed post-index watcher flush (`#456`) |
| `6e5a2212`, `dd6dcf4f`, `664d09a5`, `b2a2af9e`, `744b9f19`, `39729bdc`, `2bb66279`, `c522550e` | test isolation / fixture bounds |
| `39d7cd10` | `#381` (also merged on `main` as `a1bc173a`) |
| `debd96eb` | `#380` JSONC base |
| `5d8ae93d` | `#456` drain buffered watcher changes before returning from indexing |
| `dc7ca336` | `#451` serialize workspace status inspections |
| `cd956ce3` | `#396` filter access events before queueing |

## 3. Measurements (details and receipts)

`ENGINE-PERF-20261202.md` holds: index wall time main vs branch on two corpora, `/usr/bin/time -v` CPU and
peak RSS, per-stage `Index diagnostics` profile, `#451` status burst matrix, `#456` liveness matrix, and
the ranked optimisation levers. Raw receipts are in the branch worktree under `.tmp/receipts/`
(`F`…`K`); the K receipt carries every command's numbers.

Headline numbers (do not reinterpret without re-measuring):

- Indexing: no merge regression — rust 496 files/6,560 entities 18–24 s both sides; csharp 822
  files/15,045 entities ~50 s both sides.
- Resources: main 48.59 s / 190% CPU / 757 MB peak RSS; branch 47.93 s / 191% / 756 MB.
- Pipeline is embedding-bound (`index_embedding` dominant), then `index_commit` 27–30% of wall, then
  `index_prepare` 16%, `index_optimize` 9–12% with a single-threaded fragment tail.
- `#451`: 32 concurrent status requests 5.1–6.0 s with the change vs 0.68–0.72 s without; single request
  +~10%.
- `#456`: manual index completes in 4.25 s / 3.62 s / 4.04 s at no load / ~100 events/s / ~200 events/s.

## 4. Exact next authorized actions, in order

1. **Instrumentation (source change, needs tests).** Extend the stage timing the indexing pipeline already
   emits (`Index diagnostics`) with thread CPU time per stage and peak RSS; split `index_prepare` into
   read/decode/chunk/extract and `index_commit` into native write/manifest publish/readback. Then re-measure
   the two corpora under `~/.cache/zvec-grep/upstream-measure-20261202/bench` and only then choose a lever:
   embedding concurrency vs commit batching vs fragment-tail parallelism.
2. **`#409` port.** `zvec-rust` is pinned `=0.8.0`; `0.8.1` already exists in the local cargo registry, so
   the bump is offline-feasible. Upstream `99237e58` is 11 files / 303 insertions; it adds
   `recover_collection` for the `FailedPrecondition "Collection requires WAL recovery;"` state. This is a
   **different** state from the measured corruption class (partial scalar index), which is why it is
   complementary, not a substitute.
3. **Staged publish for incremental updates (limitation (a)).** Reuse the `publish_build_with` pattern
   (move current index → backup, staged → index, `atomic_write` manifest) for the incremental path. Cost is
   a full index copy per update; measure before enabling, and consider reflink/checkpoint if too expensive.
4. **Status single-flight coalescing** after `#451`: N waiters share one inspection, expected burst
   ~5.5 s → ~0.2 s.
5. **`#456` above 200 events/s**, and with the workspace under real editing (not synthetic touches).

## 5. Environment traps (already paid for)

- Unset `ZVEC_GREP_OBSERVABILITY_HOME`, `ZVEC_GREP_OBSERVABILITY_MODE`, `ZVEC_GREP_OBSERVABILITY_CAPTURE`,
  `ZVEC_PI_OBSERVABILITY` for every test/CLI run, or tests fail `ZG.OBSERVABILITY.CONFIG` and the CLI fails
  `CONFIG_MISMATCH` against the running daemon.
- `zg --server` binds a **fixed** `127.0.0.1:7999`; the operator's daemon owns that port. For benchmarks use
  `zg --server run --listen 127.0.0.1:799x &` (gives a pid), poll `--server status --check-ready`, and
  `kill -9 $pid`. `--server on` leaves a daemon bound between runs and poisons the next attempt.
- The model cache is per `HOME`; an isolated `HOME`/`ZVEC_GREP_HOME` needs
  `cp -a ~/.zvec-grep/models <home>/.zvec-grep/`.
- Benchmark artifacts: `~/.cache/zvec-grep/upstream-measure-20261202` (2.9 GB) — corpora copies, two target
  dirs, logs. Keep until the numbers are no longer needed; it is outside the repository.
- Daemons on 7995–7998 were killed at handoff; only the operator's daemon on 7999 remains.

## 6. Owner decisions still open

- Ranking line: needs a fresh held-out set selected by headroom; do not reopen without an owner decision.
- Model family ports (`#373/#457/#413/#468/#350/#348/#411`): require an explicit re-baseline because
  embedding identity invalidates content-addressed reuse and the frozen baseline.
- Graph family (`#291/#309/#365/#273/#440/#435/#427/#404/#399`): requires a product decision plus index
  schema work (~5k lines).
- `#360` MCP output schema: public-contract decision.
- Whether `work/upstream-jsonc-safe-20261202` should be merged into `main` (nothing is pushed yet), and
  whether the `main` worktree's dirty RAG docs are ready for that merge.

## 7. Definition of done for this line

The merge line is done when: the branch is pushed and merged into `main` by owner decision; the engine
contract tests pass on the merged tree; the instrumentation from §4.1 exists and the chosen lever has
before/after numbers on both corpora; and `#409` is either ported with a WAL-recovery test or explicitly
deferred in writing with the reason.

## 8. Post-merge update (2026-12-03)

The audited engine branch was merged locally into `main` by merge commit
`345759df` (`merge: integrate audited engine fixes`). The RAG worktree state was
saved to `stash@{0}` as `preserve main RAG work before engine merge 2026-12-03`,
then reapplied after the fast-forward. Its dirty and untracked files remain
present. The audit worktree's unrelated dirty model/indexing changes were not
merged. No push, install, or deployment was performed.

The merge contains only the committed engine branch range through
`481721d2`; the HNSW FP32 construction trial and current structural-graph POC
were excluded. Owner direction on 2026-12-03: close HNSW algorithm/kernel
optimization, do not promote the structural-graph implementation, place
structural representation in Pipeline v2 design, and leave semantic embeddings
unchanged pending structural-retrieval evidence.

The sole test conflict was in `rust/crates/zg/tests/upgrade_installed.rs`.
Both independent tests were retained. Verification on the clean merge
candidate passed:

- `cargo test --workspace --locked --offline` (loopback permitted for local
  auth/server tests): exit 0, no failures.
- `cargo fmt --all -- --check`: pass.
- `cargo build -p zg --release --locked --offline`: pass using the cached
  x86_64 zvec 0.8.0 library via `ZVEC_LIB_DIR`; no download or install.
- Release CLI `--version` and `--help`: pass (`0.3.0-rc.3`).
- Strict all-target clippy remains non-clean due to 29 lints in unchanged
  `indexed_search` files (27 library, 2 test). With only those existing lint
  classes allowed, workspace/all-target clippy passes; merge-changed files
  introduce no remaining clippy diagnostics.

The differential review is saved at
`.tmp/receipts/ENGINE-MERGE-DIFFERENTIAL-REVIEW-20261203.md`.

This unblocks RAG development from the merged `main`. It does not complete
production qualification. The `#409` follow-up below is now ported. The earlier
instrumentation/optimization lever-selection work is closed by the owner's new
direction. Regenerate release notes/manifest for the resulting main commit
before tagging. The existing `0.3.0-rc.2` package describes a different
baseline.

## 9. Upstream #409 WAL recovery port (2026-12-03)

Upstream commit `99237e58` was cherry-picked as `0cede526` and adapted to the
current storage API in `ce7f3abc`. Dependencies `zvec-rust`, `zvec-rust-build`,
and `zvec-rust-sys` are pinned to `0.8.1`.

The read-only collection open recognizes only the native
`FailedPrecondition` with the `Collection requires WAL recovery;` prefix. The
storage open drops partial readers, releases its shared storage lock, acquires
the exclusive storage lock, opens/flushes/closes every existing collection,
then reacquires shared access and reopens the tables read-only. It holds the
outer workspace lock throughout. Missing collections are not created during
recovery. The path is tested with an interrupted writer process and verifies
exclusive-lock refusal before succeeding after the competing reader exits.

The main worktree's dirty RAG/resource overlay was applied on top of the
candidate for testing, but was not staged or committed with #409. It remains
dirty in `main`; the backup stash is retained as
`preserve main RAG work before engine merge 2026-12-03`.

Verification on the candidate with the RAG overlay present:

- WAL recovery tests: **3 passed, 0 failed** (search with cached/automatic
  refresh modes, status inspection, and exclusive-lock/read-session behavior).
- `cargo test --workspace --locked --offline -- --test-threads=1`: **pass**;
  engine library 789 passed / 0 failed / 28 ignored, and every workspace test
  binary completed with no failures.
- `cargo fmt --all -- --check`: **pass**.
- `cargo build -p zg --release --locked --offline`: **pass** against the cached
  upstream x86_64 zvec 0.8.1 prebuilt. Release `zg --version` and `--help`
  smoke: **pass**, version `0.3.0-rc.3`.
- Strict clippy still reports existing `indexed_search` warnings and warnings
  in the dirty, uncommitted `zvec_resources.rs` overlay. Workspace clippy
  passes when only those pre-existing/dirty-overlay lint classes are allowed;
  the #409 implementation adds no clippy diagnostics.

Focused recovery/locking review: `.tmp/receipts/WAL-RECOVERY-UPSTREAM-PORT-REVIEW-20261203.md`.

The #409 WAL case is now addressed by the merge candidate. Production
qualification, release-manifest refresh, and the other §4 follow-ups remain
separate decisions; no push, tag, install, or deployment was performed.
