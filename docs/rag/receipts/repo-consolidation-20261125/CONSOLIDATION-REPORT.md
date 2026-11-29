# Repository consolidation report — 2026-11-25

## Verdict

**Technical consolidation is complete.** All Git, remote, worktree, archive, source-equivalence and runtime assertions passed. Sol High approved the execution plan (`PROCEED`), but the requested final independent review could not finish because the Sol account hit its usage limit; no final Sol verdict was produced. See `receipts/sol-final-review.txt`.

- Final commit `F`: `24f31615d0486e6d3cd621172e8c66fbcaabe675`
- Local `main` = origin `refs/heads/main` = main worktree HEAD = detached dogfood HEAD = `F`.
- GitHub default branch: `main`.
- Qualified runtime tag: `rust-v0.3.0-rc.3` @ `6cd4bdeddef4e8490ca390113edfc7250c56979c`.
- No force-push, upstream sync, runtime/index/model change, or RAG implementation merge.

## Before

- Worktrees: 3
  - `/home/masis/src/zvec-grep` — `work/source-discovery-autonomous-20261122`, dirty.
  - `/home/masis/src/zvec-grep-core-20261124` — `work/zg-recovered`.
  - `/home/masis/src/zvec-grep-r4-evidence-20261119` — R4 evidence.
- Local branches: 50+ active/historical refs.
- `main` = `origin/main` = `2d7d2ac`.
- GitHub default branch: `work/zg-recovered`.
- `main` was a direct ancestor of recovered (`c200a51`), divergence 0/211.
- Source-discovery dirty state: 5,758 untracked entries, about 997 MiB, plus tracked modifications.

## After

- Worktrees: exactly 2
  - `/home/masis/src/zvec-grep` — `main`.
  - `/home/masis/src/zvec-grep-core-20261124` — detached at `main`.
- Local branches: only `main`.
- Remote historical `work/*` branches retained as research archive.
- Retired remote active branches:
  - `work/zg-recovered`
  - `work/core-acceptance-20261124`
  - `work/source-discovery-autonomous-20261122`
  - `work/r4-evidence-representation-20261119`
- `work/rag-requal-20261115` was pushed to its live remote tip before its local ref was retired.

## Source equivalence

- `main` was fast-forwarded; no merge commit was created.
- The complete `6cd4bde..F` diff contains only the seven allowed documentation paths, including the corrected root README banner.
- Runtime `zg --build-info` still reports the qualified commit `6cd4bde`, version rc3, zvec 0.8.0 and index format 3.
- Installed binary/native hashes and daemon PID/status are unchanged.

## Research disposition

### Source discovery

- Remote tip `d6e5609` and local safe checkpoint `0dc8baf` are preserved by annotated tags on origin.
- Checkpoint contains only the exact 74-file allowlist; Node tests passed 25/25 and 80/80.
- All original untracked files are preserved in a verified 140 MiB external tar plus a per-file SHA-256 manifest and binary tracked-diff patch.
- Raw/build/model artifacts were not published.
- Product adoption remains INCONCLUSIVE; no implementation entered `main`.

### R4 evidence

- Tip `e7d0a89` is preserved by an annotated origin tag.
- Ignored worktree state, including model/index, is preserved in a verified 46 MiB external tar before worktree removal.
- R4 adapter/harness/evaluator work remains research-only; no answer-quality winner was promoted.

## Archive identities

| Tag | Peeled commit |
|---|---|
| `rust-v0.3.0-rc.3` | `6cd4bdeddef4e8490ca390113edfc7250c56979c` |
| `archive/zg-recovered-c200a51` | `c200a51e160dd5c1ea8f21b22443bdbb433d23b9` |
| `archive/core-acceptance-rc3-6cd4bde` | `6cd4bdeddef4e8490ca390113edfc7250c56979c` |
| `archive/source-discovery-remote-d6e5609` | `d6e5609196b0c8bc215503e98b81f0cd04ba64ac` |
| `archive/source-discovery-checkpoint-0dc8baf` | `0dc8baf6546335e9650973725ecbc9e8e96455a6` |
| `archive/r4-evidence-e7d0a89` | `e7d0a89c27e199489ea4ad786c619211bad5ac2d` |

## Independent review

- Sol plan review: `PROCEED` after three revision rounds.
- Sol final review: attempted, but terminated by the provider usage-limit error before a verdict. The partial review confirmed ancestry, allowlist equality, staged-tree identity and absence of new merge commits.
- Final objective verification is retained in `receipts/final-git-state.txt` and `receipts/final-runtime-state.txt`.

## Safety receipts

- Staged research checkpoint tree: `70574ac7f4b6cc0758ee5270fa8d9f05fe80a087`.
- Staged credential scan: zero hits.
- Research-history credential scan: one deterministic test fixture per ref (`direct-status-secret`), no real credential.
- Dirty archive SHA-256: `f0190100da406c08d079753dcdae1f964597d56856f344e7e1ed57963e133b16`.
- R4 ignored-state archive SHA-256 is in `archive/r4-evidence-ignored.tar.zst.sha256`.
- Every branch push was fast-forward or a new ref. No force-push was used.

## Unresolved / disclosed

- Python benchmark tests were not run because `pytest` is unavailable in the system Python.
- The main worktree index was not rebuilt or otherwise modified during consolidation; read-only status reports ready. Normal future use may refresh it against the canonical `main` tree.
- Historical remote research branches remain available as archive refs and are not maintained development branches.
- No new RAG, retrieval-quality, performance, or agent-benefit claim is made.

## Receipt index

- `receipts/git-inventory-before.txt`
- `receipts/git-fetch-origin.log`
- `receipts/source-discovery-staged-secret-scan.txt`
- `receipts/source-discovery-node-tests.log`
- `receipts/source-discovery-install-tests.log`
- `receipts/push-tags.log`, `push-branches.log`, `push-main.log`
- `receipts/github-default-after.json`
- `receipts/worktrees-after-removal.txt`
- `receipts/local-branches-before-cleanup.txt`, `local-branches-after-cleanup.txt`
- `receipts/remote-branches-after.txt`, `tags-after.txt`
- `receipts/final-git-state.txt`, `final-runtime-state.txt`
