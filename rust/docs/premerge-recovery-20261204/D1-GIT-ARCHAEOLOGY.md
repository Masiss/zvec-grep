# D1 — Git and merge archaeology (pre-merge recovery audit, 2026-12-04)

Scope: reconstruct what the repository actually did between the November recovery
and `main` at `e783d594`, which artifacts survive, and what the 2026-12-03 upstream
merge did and did not change. Every claim below is tied to a ref, commit or file.

Audit branch: `audit/premerge-recovery-20261204` (worktree
`/home/masis/src/zvec-grep-audit-20261204`), based on `main` `e783d594`.

## 1. State preserved before any investigation

Nothing was reset, cleaned, rebased or pruned. Preservation artifacts live outside
the repository under `/home/masis/src/.tmp/premerge-audit-20261204/preserve/`:

| Artifact | Content | SHA-256 |
|---|---|---|
| `refs-snapshot.txt` | every local branch, remote branch, tag, stash, worktree, remote | — |
| `reflog.txt` | HEAD, `main` and per-branch reflogs | — |
| `all-refs-20261204.bundle` | 142 refs incl. `refs/stash`, archive tags, all branches | `e5754f3c16aa19863d671cfda207e39da256e8c84a81b0bc2323308ef3eeacb1` |
| `unreachable-tips.txt` | 118 commits unreachable from refs | — |
| `fsck-unreachable.txt` | full `git fsck --unreachable` output | — |
| `worktrees/<name>.{status,diff,untracked.z,untracked.tgz}` | uncommitted diff + untracked files of 8 dirty worktrees | — |

Recovery references created (non-destructive, prevent GC of historical work):
`refs/audit/preserve-20261204/<sha>` for all 118 unreachable commits and
`refs/audit/preserve-20261204/stash-{0,1,2}` for the three stashes.

Dirty worktrees at audit start (all preserved, none modified):

| Worktree | HEAD | Why it matters |
|---|---|---|
| `zvec-grep-pipeline-profile-20261204` | `e783d594` | profiling instrumentation + ASCII WordPiece tokenizer experiment; source of the 2026-12-04 numbers |
| `zvec-grep-upstream-audit-20261201` | `481721d2` | audit instrumentation patch (not on `main`) |
| `zvec-grep-rust-rag-20261126` | `e783d594` | G2 RAG work, stage trace |
| `zvec-grep-codegraph-*` (3) | `481721d2` | structural-graph POC, not promoted |
| `zvec-grep-wal-recovery*` (2) | `a98885de` / `b58103a7` | WAL recovery port + docs |

The main worktree was **not** on `main`: it was on `work/hold-unrequested-rag-20261203`
`1b4bfb79` (two commits ahead of `main`), clean. It was left untouched.

## 2. Actual timeline

Dates are commit dates (+0700). Branch names are not treated as evidence; the graph is.

| Date | Revision | Event |
|---|---|---|
| 2026-10-13 | `f95fc49e` | last common ancestor of the archived V1 line and today's `main` |
| 2026-10-31 | `c2347d53` | V2 `0.3.0-rc.2` packaged; tag `archive/zg-v2-release-20261104`; ancestor of `main` |
| 2026-11-04 | `13a3555e` | V1 source snapshot archived (`archive/zg-v1-before-recovery-20261104`); **not** an ancestor of `main` |
| 2026-11-05 | `4807eaaa` | recovery verification ("verified code"); canonical branch `work/zg-recovered` |
| 2026-11-10 | `3bf6c185` | Index v3 candidate baseline (`894b71ee` + docs) |
| 2026-11-10 | `d64e54ea`…`a9f643a0` | **foundation G1–G4** on `work/foundation-opt-20261110` (never merged) |
| 2026-11-10 | `cc567c47`…`47cb38b4` | **E1 bounded/deferred maintenance** on `work/e1-bounded-maintenance-20261110` (never merged) |
| 2026-11-11 | `42407a0e`…`dfc2da58` | no-op fast path on `work/noop-fastpath-20261110`; re-landed on `main` as `6536b00f`, `6aa73858`, `ca04bb0e`, `24af3e66`, `63e6b2d2` |
| 2026-11-11/12 | `0b1c6674`, `e93b5dba`, `d1e98b75`, `57447047` | E2 content-addressed embedding reuse + identity guards (on `main`) |
| 2026-11-14 | `b565472e`, `7b0aab8d` | E8/P1 Vulkan acceleration (query-only contract) |
| 2026-11-15 | `58582d2` | E8-P2 integration merge into `work/zg-recovered`; pre-merge rollback tag `rollback/pre-e8p2-merge-20261115` = `6d5b5233` |
| 2026-11-25 | `c200a51e`, `6cd4bde` | RC3 promotion; tag `archive/zg-recovered-c200a51`; `main` becomes canonical |
| 2026-11-26 | `52ba7426` | merge of RAG evidence-recovery research (docs) |
| 2026-11-27 → 12-02 | `481721d2` + audit docs | upstream audit: ports `#380/#381/#396/#451/#456`, defect fixes, measurements |
| 2026-12-03 16:26 | `345759df` | **engine merge**: parents `b463708e` (local) and `481721d2` (audited branch) |
| 2026-12-03 16:47 | `0cede526` | zvec-rust/build/sys `0.8.0 → 0.8.1`, upstream `#409` WAL recovery |
| 2026-12-03 17:13 | `ce7f3abc` | storage reconciliation of the WAL path with the engine API |
| 2026-12-03 20:05 | `e783d594` | main-vs-upstream benchmark doc; **`main` = `origin/main` = this commit** |
| 2026-12-03 20:08 | `2e7d0f90`, `1b4bfb79` | cgroup-aware zvec pool config + RAG docs committed on `main` |
| 2026-12-03 20:20 | reset | `main` reset to `origin/main`; those two commits survive only on `work/hold-unrequested-rag-20261203` |

### 2.1 The "merge" is narrower than it looks

`345759df` has two parents; merge base `b8c5b6eb` (2026-12-01). The audited branch is
a straight descendant of the same `main` line — it is not an upstream history merge.
The only true upstream content in it is a set of cherry-picked ports (`#380`, `#381`,
`#396`, `#451`, `#456`) plus local defect fixes. `0cede526` then cherry-picked upstream
`99237e58` (`#409`) and bumped the native binding to 0.8.1.

### 2.2 Merge resolution was formatting-only

`git diff 481721d2 345759df` (what the merge kept from the local parent over the
audited parent) changes 8 files, all rustfmt/lint or docs:

- `pipelines/indexing/service.rs`, `storage/zvec.rs`, `tests/index_corruption_recovery.rs`,
  `tests/upgrade_installed.rs` — formatting/blank-line only;
- `jsonc.rs` — one-line formatting;
- 3 markdown audit documents added.

No local implementation was dropped and no upstream fix was reverted by the merge.
The only semantic post-merge change is the 0.8.1 WAL recovery port (`0cede526`,
`ce7f3abc`).

### 2.3 What the merge changed in the engine (source-level)

`git diff b463708e e783d594 -- rust/crates/zg-engine` (44 files, +1,714/−149) is
entirely:

- `FileIndexStatus::Skipped` + `mark_file_skipped` (binary/empty content settles);
- `stored_index_unusable` probe and `verify_storage` reading `files`/`directories`;
- WAL recovery on read-only open (`recover_collection`), `open_tables`, `recover_wal`;
- encoding/binary-skip classification;
- tests for the above.

It does **not** touch the write-to-optimize path: `replace_file` still sets
`needs_optimize = true; dirty = DIRTY_ALL` (identical at `b463708e` and `e783d594`).

## 3. Pre-merge recovery points that are usable today

| Ref | SHA | What it preserves |
|---|---|---|
| `archive/zg-v1-before-recovery-20261104` | `4b8d9a26` | pre-consolidation V1 source and native patches |
| `archive/zg-v2-release-20261104` | `6a1fc4c6` | released fork baseline `c2347d53` |
| `rollback/pre-e8p2-merge-20261115` | `6d5b5233` | tree immediately before the E8-P2 integration |
| `archive/zg-recovered-c200a51` | `56c9970e` | maintained recovered tip before canonical `main` promotion |
| `rollback/pre-upstream-381-20261202` | `b8c5b6eb` | `main` before the Dec 1–2 audit ports |
| `rollback/pre-upstream-audit-20261201-main` | `7e2f8a5b` | `main` before the audit branch was started |
| `rollback/pre-upstream-candidate-20261201-main` | `7af88135` | ditto (candidate line) |
| `rollback/pre-upstream-reconcile-20261201-main` | `6cf0ff60` | ditto (reconcile line) |
| `b463708e` | `b463708e` | **immediate pre-merge `main`** |
| `refs/audit/preserve-20261204/*` | 118 + 3 | unreachable commits and stashes |

`work/zg-recovered` itself no longer exists as a branch; the tag above is the
recovery point.

## 4. Never merged (verified by ancestry and by content)

| Work | Ref / commits | Status |
|---|---|---|
| Foundation G1–G4 (copy removal, typed projections, narrow fetch, manifest hash index) | `origin/work/foundation-opt-20261110` (`05cf15a7`, `26df0035`, `c7e21c1d`, `e97f4e12`) | not in `main`; no equivalent patch in `main` (verified file-by-file) |
| G5 streaming fingerprints | `origin/backup/with-g5` (`10968cac`) | rejected by benchmark, kept only on that branch |
| E1 durable debt / bounded deferral | `origin/work/e1-bounded-maintenance-20261110` (`cc567c47`…`47cb38b4`) | not in `main`; explicitly excluded at E8-P2 ("E1 deferred maintenance … not introduced") |
| Model2Vec no-truncation experiment | `work/upstream-audit-qualified-20261202` (`abdbb1d4` reverts it) | deliberately deferred pending index qualification; `main` never had it |
| HNSW FP32 construction trial | worktree `zvec-grep-hnsw-fp32-construction-20261203` | owner closed this line |
| structural graph / codegraph POC | worktrees `zvec-grep-codegraph-*` | not promoted; design input only |
| E7 scalability hooks | removed at E8-P2 | intentional, documented |

## 5. Native dependency map

| Revision | `zvec-rust` pin | Native `libzvec_c_api.so` actually used |
|---|---|---|
| `b463708e` (pre-merge) | `=0.8.0` | `5093c7d7…`, 41,462,640 B (`~/.local/lib`, Oct 21 build) |
| `481721d2` (audited branch) | `=0.8.0` | same 0.8.0 library |
| `e783d594` (`main`) | `=0.8.1` | `f9d83ee1…`, 40,560,496 B (0.8.1 prebuilt) |

The 0.8.1 binding adds `recover_collection`; the audit measured both pins against
the same corpora in §D3 to separate Rust-side from native-side effects.

## 6. What the archaeology implies

1. The pre-merge tree had **not** lost the E2/no-op/E8 work: it is in `main` and in
   `b463708e`.
2. The deferred-maintenance and G1–G4 work was never on `main`; it cannot have been
   "lost by the merge". It was left on experimental branches by earlier decisions.
3. The merge resolution is formatting-only. Any performance change after
   `345759df` must be attributed to the 0.8.1 port or to environment, not to a
   semantic merge rewrite.
4. Two local commits (`2e7d0f90` cgroup-aware native config, `1b4bfb79` docs) sit
   **outside** `main` on `work/hold-unrequested-rag-20261203` because of the
   2026-12-03 reset. They are part of the honest inventory, not of `main`.
