# REVIEW — `.tmp/` reclamation, 2026-11-29 (independent verification)

Verification pass only: nothing deleted, restored, moved, committed, built or tested. Every figure
below was re-derived from the filesystem, git, or file hashes; none is copied from `INDEX.md`.

| # | check | result | evidence |
|---|---|---|---|
| 1 | Post-state / freed bytes | PASS | `ls -A .tmp` = 46 entries; `du -sb .tmp` = **801,021,094 B**, exactly the recorded post-state. 2,437,177,123 − 801,021,094 = **1,636,156,029** ✔. Pre-state is asserted, not logged (no timestamped `df`/`du` kept). |
| 2 | `df` 11 GB → 12 GB | PASS | now 12,465,074,176 B = 11.6 GiB ("12G"); 11.6 − 1.52 GiB = 10.1 GiB, which `df -h` prints as "11G". Ceil-rounding reproduces both quoted values; concurrent-lane writes today mean ±0.1 GB is uninformative. |
| 3 | Record completeness: 60 deletes vs table | **FAIL** | 11 table rows describe ~62 dispositions. Only 4 rows carry byte+file counts. Individual names/bytes are lost for the ~28 `m4-*/p2-*/diagnostic-*/observer-*` dirs ("≈31,000,000 B, ≈10,000 files, Not recorded") and for the `cc*`/`proc-macro-srv*`/0-byte group. `.tmp` retains only the post-state, so **the 60 deleted top-level names are not reconstructible** from the record. |
| 4 | `INDEX.md` self-row | **FAIL** | Lists itself as `INDEX.md — 692 B — 4fa79f04…`. Actual: 23,243 B, sha256 `3f5a558a464bfb9d29ad66a104da54b8d62492a9655c59a015d21b562b60336f`. Stale row from an earlier draft; every other listed hash is correct. |
| 5 | Mirror hashes (check 3) | PASS | 100 files under the three `mirror-*` dirs; **100/100 match** the listed size+sha256, 0 missing, 0 unlisted. Two files (`raw-artifact-verify.txt`, `raw-artifact-final-verify.txt`, 23,185 B) are byte-identical duplicates — disclosed, not hidden. |
| 6 | Mirror provenance / redundancy | NOTE | All **79** indexing receipts also exist byte-identically in `~/.cache/zvec-grep/repo-cleanup-20261128/tmp-dot-receipts/indexing-perf-20261127/` (absent 0, differing 0), so today's 388 KB mirror is redundant and the record never cites that 92 MB prior mirror (`SHA256SUMS.txt`, 6,429 lines). Indexing sources are identifiable by path convention; the 16 semantic files are no longer at their recorded location, so their source is identified only by the row prose. |
| 7 | m4-native (243 MB) claim | PASS | `git cat-file -t e7d0a89c` = **commit**, reachable via tag `refs/tags/archive/r4-evidence-e7d0a89` (not dangling). `git ls-tree -r` = **3512** paths; `git diff --numstat e7d0a89c HEAD -- research/m4-native` = **0** (identical to current main HEAD, not just the old tag). 3 sampled paths match blob↔worktree sha256 exactly. In the surviving `.tmp/relation-chain-prototype` clone, `git ls-tree … | git cat-file --batch-check` = **3512/3512 blob, 0 missing** ⇒ `git checkout -- research/m4-native` restores every byte. The record named no paths, so this was unverifiable *from the record* — but it verifies. |
| 8 | r1-adapter (336 MB) | PARTIAL | `libzvec_c_api.so` (5093c7d7…) is byte-identical in `native-runtime-bundle-check-20261126/lib/`; `libonnxruntime.so.1` (3c8181b3…) byte-identical in two live cache paths. **`r4-adapter` ≈274 MB (cd7b6662…) has no surviving twin** (`find /home/masis -name 'r4-adapter*'` → only `.rs` sources); the row says "rebuildable" but names no commit. |
| 9 | Largest row: `indexing-perf-20261127/` (701 MB) | PARTIAL | Logs/workspaces rebuildable ✔, receipts mirrored ✔, but the row's named home is thin: of 6 `measure/` dirs in `~/.cache/zvec-grep/index-engine-main-potion-20261127/`, `run-a/measure` has **no `outcome.json`** and a **0-byte `samples.jsonl`**; the adjacent `CLEANUP-20261129.md` claims "every `measure/` directory (outcome.json … ≈3.2 M per arm)" — untrue for run-a, run-c, run-d. The FTS-buffer numbers survive only as `outcome-v1.json` in the mirror (`analysis-v1.json`, `query-parity-v1/`, `preflight-failures-v1.json` are **not** in today's mirror, but do survive in the 11-28 mirror). Report is **untracked** and its §FTS still points at the now-deleted `.tmp` path. |
| 10 | Row 2 scope (semantic-retrieval) | **FAIL** | Row declares "MIRROR-THEN-DELETE of `engine-build/` + `model-cache/` only … repo, corpus and receipts kept". In fact **16 of the 20 mirrored files were also removed from the kept repo** (`raw-artifact-verify.txt`, `GIT-LOG.txt`, `phase-d-score-report.md`, `diagnostic-target-map.md`, both source-verify trees, …). Content is preserved (hash-verified) but the disposition is misdescribed, and these 16 exist **only** in this untracked receipt dir. |
| 11 | Live dependencies | PASS | All 6 present, non-empty: `PREFLIGHT-v3.1.json` 2,823 B; `run_quality.py` 11,416 B; `corpus-v2` 37,031,691 B; `rag-phase5…/work` 122,981,500 B (csharp-corpus + model-cache); `libonnxruntime.so.1` 20,558,800 B; `direct-file-engine…/model-cache` 33,514,706 B. |
| 12 | "no path under `~/.cache/zvec-grep` deleted or modified today" | **UNSUPPORTED** | `find … -newermt '2026-11-29 15:00'` returns `index-engine-main-potion-20261127/` (incl. new `CLEANUP-20261129.md`), `correct-flow-20261126/CLEANUP-20261129.md`, `holdout-l2-20261128/corpus`, `rust-target-recovered-20261105/{release,debug,ort-prebuilt}`, `e12-recall-depth-20261129/`, `e13-candidate-pruning-20261129/census.json`. The cache **was** written today (other lanes plus two cleanup amendments); the four live deps merely predate it. Absence of deletions cannot be shown this way, and no `.deleted`/trash markers exist. |
| 13 | Repo integrity | PASS | `git status --short`: no staged changes; only pre-existing `M storage/mod.rs`, `M storage/zvec.rs` (mtime **2026-11-27**, not this task) + `??` untracked. `.tmp` exists, `test -w` → writable, `git check-ignore` → `.git/info/exclude:13`. |
| 14 | Half-deleted artefacts | PASS | No `.deleted`/`.partial`/`.bak` markers; zero 0-byte files matching `*receipt*|*REPORT*|*RESULTS*|*sha256*`; 19 empty dirs, all `.git` internals or pre-existing `tmp/` scrub dirs. Only `.tmp` and `.tmp/semantic-retrieval-…` carry a today mtime at depth 1, as expected after child removal. |
| 15 | KEEP rows | NOTES | *Still deletable (recorded/duplicated elsewhere):* `home-build-logs-20261031` (1.2 MB, "not recorded", nothing cites it); `project-sources` (5.1 MB copy of `rust/` from a retained branch); `phase1-wip-package-20261027T070707Z` (46 MB `.tgz`, identity already in git). *Operator should read:* `rag-overnight-20261122/canonical-handoff.patch` (only copy), `agent-evidence-gap-20261123/RESULTS.md` + `SHA256SUMS`, `indexed-semantic-foundations-20261124` (448.9 MB of score JSONL, no summary doc anywhere — its "no record to mirror" line is too absolute, 24 MB of it *is* already mirrored in the 11-28 set). |

**Verdict: APPROVE WITH NOTES** — no evidence that any *content* was lost; the one large claim that
looked unverifiable (m4-native, 243 MB) verifies at blob level, and every mirror hash is correct. The
defects are in the *record*, not in the data: a misdescribed disposition row, a stale self-hash, an
uncited prior mirror, and two overstated "untouched/kept" statements.

## Losses

- **`r4-adapter`, ≈274 MB, sha256 `cd7b6662…`** — bytes are not recoverable from the repo, the cache or
  a mirror; no duplicate exists on this host and no rebuild commit is named. Identity recorded, content
  gone. Everything else deleted is either in git (m4-native, 3512/3512 blobs), byte-duplicated in
  `~/.cache/zvec-grep` (both `.so` files), hash-mirrored (100/100), or a rebuild/download artefact.
- **~28–32 unnamed test-run dirs (≈31 MB, ≈10,000 files)** — called "regenerable test output", but no
  listing was preserved, so neither loss nor absence of loss can be established for their contents.
  This is an unidentifiable gap rather than a proven loss.

## Open items

1. Commit this receipt and the three `rust/docs/index-engine-*20261127/28.md` reports it cites; the 16
   mirror-only semantic files and most of the "recorded where" chain currently have exactly one copy,
   in an **untracked** directory.
2. Correct the record: row 2's disposition text (16 files beyond `engine-build/`+`model-cache/`), the
   `INDEX.md` self-row hash/size, and `index-engine-main-potion-20261127/CLEANUP-20261129.md`'s
   "every `measure/` has outcome.json".
3. Cite `~/.cache/zvec-grep/repo-cleanup-20261128/tmp-dot-receipts/` as the primary destination, and
   check whether it already covered the ~28 deleted dirs — it holds 4,872 indexing files plus
   `deleted-dot-tmp.txt`, and it is the only reason the FTS analysis artefacts survive.
4. Either record `r4-adapter`'s rebuild commit/recipe or state the byte loss explicitly.
5. Scope the "nothing in `~/.cache` touched today" claim — the cache was written today by other lanes.
6. m4-native recovery, if ever needed: `git -C .tmp/relation-chain-prototype checkout -- research/m4-native`.
