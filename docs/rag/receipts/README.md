# Receipts — durable mirror of `~/.cache/zvec-grep/`

The RAG experiment receipts for this repository were written into `~/.cache/zvec-grep/<experiment>/`,
which is scratch space: it is pruned without warning, and several ledger rows pointed at it with a ⚠
"copy before pruning" marker. This directory is that copy. It exists so a verdict, a prereg or a
rejected patch can still be read after the cache is gone.

- `../EXPERIMENT-LEDGER.md` — the decision record (hypothesis, arm, verdict).
- `INDEX.md` — one row per source cache directory: files, bytes, ledger verdict (`unrecorded` where the
  ledger never recorded one), notes.
- `<cache-dir>/…` — the documents themselves, byte-identical to the cache copy, at the same relative
  path (nested artefacts such as `e2-window/`, `p17-accounting/`, `evidence/`, `bundle/docs/` keep their
  subdirectory so equal file names do not collide).
- `patches/` — the two patches for the rejected E5/E6 experiments, mirrored from `/tmp`.

**Nothing here is edited.** A receipt that contradicts the ledger, states a number the ledger does not,
or names a verdict only in its file name is copied as-is; the discrepancy goes in the `notes` column of
`INDEX.md`. The receipt is the artefact; the ledger is the decision.

## What was copied

Source root: `/home/masis/.cache/zvec-grep/`. Documents only:

| pattern | note |
|---|---|
| `RECEIPT.md`, `REPORT.md`, `RESULTS.md`, `RESULTS-*.md`, `EVAL-RESULTS.md`, `FIX-REPORT.md`, `SUBAGENT-REPORT.md`, `CLEANUP-REPORT.md` | the receipt documents |
| `PREREG*.md`, `*PREREGISTRATION*.md`, `*-REPORT.md`, `REVIEW*.md` | preregs and review passes |
| `*-PREREG*.md` | **extension** — the ledger cites `holdout-l2-20261128/E5-PREREG.md`, `rag-fix-arm*/ARM*-PREREG.md`, `rag-potion-rerank-20261127/P1-PREREG.md`, none of which match `PREREG*.md`; without this pattern those ledger cells would stay cache-only |
| `SUMMARY.json`, `FREEZE*.json` | freeze and run summaries, only if ≤ 256 KB |
| any `receipts/` subdirectory containing markdown | e.g. `e2-20261111/receipts/VERDICT-E2.md`, `e4-20261113/receipts/` |

All patterns were matched case-insensitively (`-iname`), because several documents are named
`…-preregistration-20261120.md` in lower case; a case-sensitive `find` silently loses them. Depth was
capped at four levels below the cache root.

Result: **98 source directories, 168 documents, 926,996 bytes**, plus `patches/e5-anchor.patch`
(2,031 B) and `patches/e6-symbol-anchor.patch` (6,242 B) — **935,269 bytes** of mirrored content (`README.md`
and `INDEX.md` are the only files here not copied from the cache). The 6 MB budget was
never approached, so no file had to be dropped for size, and no `SUMMARY.json` was over 256 KB (largest
mirrored file: `csharp-sql-benchmark-v2-20261126/FREEZE-MANIFEST.json`, 187,283 B).

## What was deliberately left out

| left out | why |
|---|---|
| `pack.json`, `packs/`, `results/`, `eval*/`, `runs-*`, `bench/`, `logs/`, `raw/`, `target/`, model files, tarballs, `_tmp` | data and build output, not documents. This includes the E8 eval trees `rag-arch-20261128/e2-window/runs-e8-32k/` and `runs-e8-48k/`, whose verdict is recorded in the ledger but whose receipts are run data. |
| `corpus/`, `isolated/`, `workspace/`, `run-*/` | copies of the `zvec-grep`/`be466fd` worktree made inside benchmark dirs (e.g. `holdout-l2-20261128/corpus/benchmarks/…/REPORT.md`, `index-engine-main-potion-20261127/run-a/workspace/…`). These are repo checkouts, not receipts of an experiment. |
| `repo-cleanup-20261128/tmp-dot-receipts/**` | a preserved temp tree; its three receipt markdown files are copies of an older experiment series, not a new receipt. |
| `*.sha256`, `preregistration-v*.json`, `receipt-hashes.json`, `prereg.json` | hash manifests and raw harness input; they match "prereg" but are not documents. |
| `fragment-flow-20261126/`, `fragment-ranking-20261126/`, `discovery-selection-20261126/` | these cache dirs contain only `checkpoint.md` plus data trees — there is no receipt document to copy. They are listed in `INDEX.md` with what the cache does hold. |
| `e5-20261114/…e8p2-20261115/`, `r0-20261114/`, `rag-*-20261115/` `receipts/` dirs | JSON/log data only, no markdown. |

## Integrity

Each copied document was compared byte-for-byte against its cache source:

```bash
cd ~/.cache/zvec-grep && DST=/home/masis/src/zvec-grep/docs/rag/receipts
while read -r f; do rel=${f#./}; cmp -s "$f" "$DST/$rel" || echo "MISMATCH $rel"; done < /tmp/docs.txt
```

168 checked, 0 mismatches; both patches compare equal to `/tmp/e5-anchor.patch` and
`/tmp/e6-symbol-anchor.patch`. `cp -p` preserved mtimes, so the file dates in this tree are the dates the
experiments ran.

## Regenerating

The cache is still present, so the tree can be rebuilt from it. Re-running this **adds/overwrites** what
matches; it never deletes, so a receipt that disappears from the cache stays in the repo:

```bash
SRC=/home/masis/.cache/zvec-grep
DST=/home/masis/src/zvec-grep/docs/rag/receipts
cd "$SRC"
find . -maxdepth 4 -type f \
  \( -iname 'RECEIPT.md' -o -iname 'REPORT.md' -o -iname 'RESULTS.md' -o -iname 'RESULTS-*.md' \
     -o -iname '*prereg*.md' -o -iname '*-REPORT.md' -o -iname 'SUMMARY.json' -o -iname 'FREEZE*.json' \
     -o -iname 'EVAL-RESULTS.md' -o -iname 'REVIEW*.md' -o -iname 'FIX-REPORT.md' \
     -o -iname 'SUBAGENT-REPORT.md' -o -iname 'CLEANUP-REPORT.md' \) \
  -not -path '*/results/*' -not -path '*/runs-*/*' -not -path '*/eval*/*' -not -path '*/target/*' \
  -not -path '*/_tmp/*' -not -path '*/corpus/*' -not -path '*/isolated/*' -not -path '*/workspace/*' \
  -not -path '*/tmp-dot-receipts/*' -not -path '*/packs/*' -not -path '*/logs/*' -not -path '*/raw/*' \
  -not -path '*/bench/*' | sort | grep -v '/receipts/' > /tmp/docs.txt
find . -type f -path '*/receipts/*' -iname '*.md' -not -path '*/tmp-dot-receipts/*' \
  | grep -v -E '^\./[^/]+/(results|runs|eval|target)' >> /tmp/docs.txt
sort -u /tmp/docs.txt -o /tmp/docs.txt
while read -r f; do rel=${f#./}; mkdir -p "$DST/$(dirname "$rel")"; cp -p "$f" "$DST/$rel"; done < /tmp/docs.txt
```

`INDEX.md` is maintained by hand: the counts and bytes were aggregated from the copied tree, and the
`verdict` column is transcribed from the ledger — a directory the ledger does not judge stays
`unrecorded`. Do not "improve" a verdict here; change the ledger instead.
