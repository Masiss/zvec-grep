# Level-2 Rust holdout — build and freeze receipt (2026-11-28)

Status: **DONE**. Frozen dataset produced; no scoring, no arm comparison, no tuning.
All artifacts live under `/home/masis/.cache/zvec-grep/holdout-l2-20261128/`.
Nothing outside this directory was written (except reading the source repo, the
binary, the port libraries, and the shared model cache).

## 1. Corpus provenance (Rust)

| item | value |
|---|---|
| repo | `/home/masis/src/zvec-grep` (origin `zvec-grep`) |
| commit | `7a2d1baf04f7cd39c7a49b1638272651e63dcd6d` (branch `main`) |
| materialisation | `git -C /home/masis/src/zvec-grep archive 7a2d1ba \| tar -x -C corpus` (tracked files only) |
| archive tarball | `logs/git-archive.tar`, sha256 `7f4f06711bb19717dc68243b54b2d6d7c742bfa85b7b5dc3dfdd1dab053543ba` |
| snapshot dir | `corpus/` |
| files (all) | 5202 files, 279,269,652 bytes |
| files (rust) | 302 files, 5,406,938 bytes |
| manifest (all files) | `logs/corpus-manifest-all.sha256`, sha256 **`7f7a156e7d232f636968c7ea4ed0e32f4eeeb63ea3d61488364fb372c1722d40`** |
| manifest (rust only) | `logs/corpus-manifest-rust.sha256`, sha256 `927440cb718357185d0ed8033b08cd7d255b750f81b688dc4d21f4c59e46ea50` |

Manifest procedure: `find . -type f -print0 | sort -z | xargs -0 sha256sum`, then
sha256 of that manifest file. Manifests were computed on the pristine extraction
**before** indexing; extension histogram is in `logs/corpus-stats.txt`
(json 2444, md 355, py 335, txt 325, **rs 302**, jsonl 242, …).

## 2. Binary and index

- Binary copied from `/home/masis/.cache/zvec-grep/rag-arch-20261128/target/release/zg`
  to `./zg`; sha256 **`16d9437618291442105a2680b1df357bbfbf5fba18ed0a3bf26a4946fd9360b5`**
  (no rebuild was performed).
- Env: `ORT_DYLIB_PATH=/home/masis/.local/lib/libonnxruntime.so.1`,
  `LD_LIBRARY_PATH=…/rag-answerability-20261128/port/lib`, `ZVEC_GREP_OBSERVABILITY=1`,
  isolated `HOME=./home`, `TMPDIR=./tmp`, `ZVEC_GREP_HOME=./zg-home`,
  `ZVEC_GREP_MODEL_CACHE=…/direct-file-engine-phase1-20261126/phase2/work/model-cache`
  (`local/potion-code-16m-v2`, 32 MB cache, no download), `ZVEC_GREP_DEVICE=cpu`.

Index command (exact, run with cwd `corpus/`):

```
/usr/bin/time -v env -i PATH=… HOME=… TMPDIR=… ZVEC_GREP_HOME=… LANG=C.UTF-8 \
  ORT_DYLIB_PATH=… LD_LIBRARY_PATH=… ZVEC_GREP_OBSERVABILITY=1 ZVEC_GREP_DEVICE=cpu \
  ZVEC_GREP_MODE=direct ZVEC_GREP_MODEL_CACHE=… \
  ./zg --index . --mode direct --embedding local/potion-code-16m-v2 \
  --model-cache … --device cpu --no-ignore=true -t rust --color never
```

| metric | value |
|---|---|
| exit code | 0 (`logs/index-exit.txt`, `logs/index-build.time`) |
| wall time | 12.39 s elapsed (11,350 ms engine-internal duration), user 20.10 s, sys 1.11 s |
| peak RSS | 684,112 KB (~668 MB) |
| files | 302 scanned, 302 added, 0 failed, 0 skipped (`logs/index-build.log`) |
| entities | 7,105 |
| index dir size | `corpus/.zvec-grep` = 58,384,376 bytes (56 MB), unchanged after smoke queries |
| manifest scan policy | `use_default_ignores: false`, `included_formats: [rust]` |

**Admission check: PASS.** Indexed files 302 = `.rs` files in the snapshot 302.
`zg --status` (management command, no query) reports coverage 302/302 files.
`--no-ignore=true` was used from the start, so the H3R10 default-ignore defect
(which excludes paths containing `env`) cannot apply; no re-index was needed and
there are no missing paths to list.

## 3. Benchmark (mechanical, seeded)

- Generator: `scripts/build_benchmark.py` (deterministic; parses the snapshot,
  samples with `random.Random(20261128)` after sorting files and shuffling the
  candidate index list; no hand-picking).
- Candidate pool: 5,365 `fn`/`struct` declarations (declaration + body spans by
  brace/`;` matching with string/comment/raw-string awareness). 60 accepted,
  9 dropped by the mechanical filters (`logs/build-drops.json`).
- Cases: **60**, `split: "rust"`, `language: "rust"`; 1 span each (contract
  allows 1–3); 47 distinct files; 54 functions / 6 structs (7 tagged `method`).
- Question templates rotated across the three prescribed phrasings.
- Assertions: **200** total (40 cases × 4, 20 cases × 2); all ASCII, ≥ 12 chars,
  each occurring **exactly once** in the corpus snapshot (substring-level check,
  not just whole-line), verified inside the span text.
- Span shape copied from `benchmark-holdout3.json`: `path`, `source_sha256`,
  `spans[{raw_start_byte_offset, raw_end_byte_offset,
  content_start_byte_offset, content_end_byte_offset, text}]`, plus `id`,
  `language`, `split`, `tags`, `semantic_assertions`, `answer_key`, `gaps`.
- File: `bench/benchmark-holdout-l2.json`, sha256
  **`cfb094fa23b3f885a363090604b8d27f28e330594f2a68f6c71ddb7dace9203b`**
  (128,916 bytes).

Machine verification script: **`scripts/verify_benchmark.py`**
(run after generation: `cases=60, assertions=200, errors=0`;
`logs/verify-summary.json`). It independently re-reads the snapshot and checks
file existence, `sha256`, UTF-8 boundary alignment, byte-offset→text equality,
assertion containment/ASCII/length, corpus-wide occurrence count = 1, and
assertion presence in exactly one file.

### Freeze

`FREEZE.json` (sha256 `7816fddbf35aa7ff3790c5711f767607b82c62778377be82774cac361e8c5830`)
records: benchmark sha256, case/assertion counts, corpus manifest hashes, binary
sha256, index dir size, and the no-retrieval statement. Partitions (seed
`20261129`, sorted ids, seeded shuffle; stored as explicit id lists in
`FREEZE.json` so the benchmark schema stays identical to the reference):

| partition | count | ids |
|---|---|---|
| gate | 40 | L2R01–L2R40 as listed in `FREEZE.json` |
| reserve | 20 | remaining ids as listed in `FREEZE.json` |

The reserve ids have not been read or used for anything since freezing.

## 4. Smoke queries (post-freeze, pass/fail only)

Run only after `FREEZE.json` existed: 3 plain
`zg --hybrid "<q>" --limit 50 --mode direct --refresh off --color never` queries
(about ignore-rule scanning, model-cache resolution, observability capture — not
derived from benchmark cases). All three: **PASS** (exit 0, non-empty output,
empty stderr): `logs/smoke-{1,2,3}.{out,err}`. No result was scored, compared or
used for tuning.

## 5. Resources

| checkpoint | disk `/` avail | RAM |
|---|---|---|
| before index (`logs/disk-before-index.txt`, `logs/ram-before-index.txt`) | 9.1 GB | total 15.7 GB, free 953 MB, available 4,470 MB, swap used 12.8 GB |
| after build + smoke (`logs/disk-after.txt`, `logs/ram-after.txt`) | 9.6 GB | total 15.7 GB, free 3,588 MB, available 7,107 MB |

Index peak RSS 668 MB. No OOM, no swap growth attributable to this run beyond
normal host activity.

## 6. Boundaries respected

- Writes: only under `/home/masis/.cache/zvec-grep/holdout-l2-20261128/`.
  `/home/masis/src/**`, `rag-arch-20261128/nodrift/**`, `h3r10-index-fix-20261127/**`,
  `rag-answerability-20261128/**` untouched (source repo dirty state is identical
  to the pre-session state: same 2 modified + 18 untracked paths, mtimes 2026-11-27).
- No git commit/push/deploy, no service change, no `ZVEC_RAG_*` or source edit,
  no rebuild of the workspace, no model download, no reindex beyond the one build.

## 7. Deviations / limits (read this)

1. **RAM gate interpretation.** The pre-index `free -m` showed `free` = 953 MB
   (below the 2 GB abort threshold) but `available` = 4,470 MB. I treated
   "free RAM" as available memory and proceeded; the build's measured peak RSS
   was 668 MB and the host stayed responsive. Under a strict `free`-column
   reading this run would have aborted before indexing — flagged for the owner.
2. **One pre-freeze generator iteration was discarded.** The first generation
   passed the generator's whole-line uniqueness filter but 8 assertions were
   substrings of other files' lines; the verifier caught them, so the generator
   was tightened to substring-level corpus uniqueness and the set regenerated
   from the same seed (9 drops). No retrieval was involved at any point.
3. **One case span contains non-ASCII source text** (a Chinese path literal in
   `setup.rs`); its assertions are ASCII as required. Assertion text is ASCII
   everywhere; span text is verbatim source.
4. **`zg --status` ran before the freeze** (management command, not a query) to
   confirm 302/302 coverage.
5. **Not verified:** retrieval quality, recall, latency, or any engine behaviour
   on this corpus — deliberately out of scope until the benchmark is used by an
   authorized run. Index build was a single run (no repeats).
6. The 283 MB `logs/git-archive.tar` is retained for provenance (re-verifiable
   against the commit); it is not needed for retrieval.
