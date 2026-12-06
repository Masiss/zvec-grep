# D3 — Regression evidence and controlled comparisons

Question: did the 2026-12-03 upstream merge (and the zvec 0.8.1 upgrade) make
incremental indexing worse, or is the measured cost long-standing?

Answer established here: **the cost is long-standing and comes from the native
full-collection optimize that runs after every writing pass.** The merge did not
change that path; the deferral fix that removes the cost exists in history but was
never merged. A forward-port of it on `main` is measured below.

> **Historical snapshot:** this report predates the later plan-based GC merge.
> Current `main` replaces unconditional full optimize with planned maintenance;
> E1's objective is addressed by that successor, not by merging the direct
> `bounded:4` policy. See [current status](CURRENT-ENGINE-BOTTLENECK-STATUS-20261206.md).

## 1. Provenance

| Arm | Source | Binary | Native lib |
|---|---|---|---|
| main | `e783d594` (+ audit instrumentation commit `03002241`) | `target/main-081/debug/zg` for runs 1–2 (that path was later rebuilt with E1; hash not preserved) and `target/main-clean-081/debug/zg` sha256 `37142a36…` for the hash-bound run 3 | 0.8.1 `f9d83ee1…` |
| pre-merge | `b463708e` (+ same instrumentation commit) | `target/premerge-080/debug/zg` | 0.8.0 `5093c7d7…` |
| pre-merge rust, new native | `b463708e` | `target/premerge-081/zg` (same binary, 0.8.1 `.so` beside it) | 0.8.1 `f9d83ee1…` |
| E1 candidate | `audit/e1-bounded-port-20261204` (main + E1 commits + instrumentation) | `target/main-081/debug/zg-e1` | 0.8.1 `f9d83ee1…` |

Builds: `cargo build -p zg` (dev profile, the profile the 2026-12-04 measurements
used), `--offline --locked`, `ORT_DYLIB_PATH=…/libonnxruntime.so.1`
(sha256 `3c8181b3…`), `ZVEC_LIB_DIR` pointing at each native pair.

Instrumentation: one commit shared by every arm prints the `IndexResult.timings`
entries the engine already collects (`index_scan`, `index_diff`,
`index_prepare`, `index_embedding`, `index_commit`, `index_optimize`,
`index_optimize_fragments`, …) when `--debug` is set. No engine behavior change.

Corpora:

| Corpus | Source | Indexed files | Entities | Fragments | Index size |
|---|---|---:|---:|---:|---:|
| Ricons-derived (`bench/ws`) | Ricons/HRM/Esign/NewSolution/… copy from the 2026-12-04 profile corpus (`387 MB` source) | 16,848 | 641,709 | 732,907 | 2.72 GB |
| Medium (`bench/ws2`) | `HRM/` subtree | 4,417 | (561 entities for one 27 KB file) | — | 366 MB (cold-built by this audit) |

The Ricons-derived arm started from a copy of the profiling workspace index with
`sourceRoot.recordedPath` rewritten; the no-op pass confirmed the index is accepted
(16,848 unchanged, optimize 9 µs). Every arm restores that pristine index and a
pristine file before its edit, so each arm sees the same delta.

Model `local/potion-code-16m-v2`, CPU, `--embedding-concurrency 1`, same model cache.

## 2. One-file incremental edit — Ricons-derived index

Edit: append one comment line to `Esign/Apps/AppConsole/Modules/SendEmail.cs`.

| Arm | Pipeline wall | `index_optimize` | fragments | Peak RSS | FS output blocks |
|---|---:|---:|---:|---:|---:|
| main (0.8.1) | **39.99 s** | 33.54 s | 30.36 s | 1.95 GB | 5,948,872 |
| main (0.8.1) repeat | **51.57 s** | 44.54 s | 41.28 s | 1.95 GB | 5,946,344 |
| main (0.8.1), hash-bound rebuild `37142a36…` | **53.68 s** | 44.57 s | 41.57 s | 1.96 GB | 5,959,992 |
| pre-merge (0.8.0) | **50.09 s** | 43.10 s | 39.26 s | 1.88 GB | 5,936,072 |
| pre-merge (0.8.0) repeat | **60.09 s** | 50.87 s | 47.90 s | 1.94 GB | 5,953,392 |
| pre-merge rust + 0.8.1 native | **51.13 s** | 44.17 s | 40.60 s | 1.93 GB | 5,948,472 |
| E1 candidate, `immediate` (default) | **55.70 s** | 48.53 s | 44.53 s | 1.91 GB | 5,948,016 |
| E1 candidate, `bounded:4` | **9.87 s** | **0.039 s** | — | **0.56 GB** | **91,928** |
| no-op (reference, two runs) | 5.38 / 5.85 s | ≤ 0.000009 s | — | 0.38 GB | 16 |

Reading:

- pre-merge and post-merge are indistinguishable within host noise; the three
  hash-bound/earlier `main` runs span 39.99–53.68 s for identical input. The host was
  shared and noisy (load 2.5–3.8; another session running Python jobs); the same
  `main` binary measured 39.99 s and 51.57 s on identical input (±29 %). A
  merge-attributable regression of that size cannot be claimed or excluded from
  these runs, but the **source is identical on the write→optimize path**, so no
  Rust-side change exists to attribute.
- the native 0.8.1 library alone does not explain the cost: pre-merge Rust with
  the 0.8.1 library is 51.13 s vs 50.09 s with 0.8.0.
- optimize is 84–85 % of the pass and writes ≈ 3.0 GB of filesystem output for a
  2.72 GB index — a full rewrite, independent of the one-line delta.
- deferring maintenance removes the rewrite: 9.87 s, 39 ms optimize, 556 MB peak,
  92 k blocks (**−98.5 % FS output, −80 % pipeline wall, −71 % peak RSS**).

## 3. Bounded maintenance — sequential edits (same index, `bounded:4`)

No restore between edits; each edit appends one line to the same file.

| Pass | Pipeline wall | `index_optimize` | Debt record after pass |
|---|---:|---:|---|
| 1 | 9.87 s | 0.039 s | `{dirty:15, pending:1, retry:false}` |
| 2 | 5.98 s | 0.027 s | `{dirty:15, pending:2, retry:false}` |
| 3 | 5.98 s | 0.023 s | `{dirty:15, pending:3, retry:false}` |
| 4 (bound reached) | 39.55 s | 33.49 s | cleared |

Amortized pipeline cost: 61.4 s / 4 edits = **15.3 s per edit** vs ~45–56 s for
immediate maintenance (−69 %). The catch-up pass is a single full optimize, not a
larger-than-usual one.

Index size across the same sequence (bytes, `du -sb`):

| State | Bytes | vs pristine |
|---|---:|---:|
| pristine | 2,717,419,961 | — |
| after deferred edit 1 | 2,722,854,275 | +0.28 % |
| after deferred edit 2 | 2,728,344,843 | +0.48 % |
| after deferred edit 3 | 2,733,865,409 | +0.68 % |
| after catch-up | 2,717,734,079 | +0.09 % |

## 3b. E1 re-assessment — two gaps found and fixed

The port was reviewed against the production paths before recommending it. Two
defects were found, both caused by interactions with capabilities that did not
exist when E1 was written (2026-11-10):

| Gap | Mechanism | Observed | Fix |
|---|---|---|---|
| Full builds deferred | the env policy applies to every pass, so a fresh/`--rebuild` index was left unoptimized with a debt record | `--index` on a fresh fixture with `bounded:4`: 657 ms, debt `{dirty:15,pending:1}` | `IndexStore::force_maintenance()` set when the pass is a rebuild |
| Clean-scan stranded debt | `begin_clean_scan` returns a Hit before storage is opened, so a pending debt record (e.g. after an interrupted maintenance pass) was never settled — even under `immediate` | after the deferred build, an `immediate` no-op returned in **0 ms / 0 scanned** and left the debt | skip the Hit when `optimize.pending` exists |

Verified after the fix (`receipts/e1-hardening-checks.txt`): full build under
`bounded:4` ends with no debt (1191 ms); a bounded incremental write records
`pending:1`; the following immediate no-op scans, optimizes and clears the debt
(990 ms instead of a 5 ms cache hit). `storage::store` tests: 55 passed / 0
failed / 6 ignored.

These are exactly the classes of failure a blind cherry-pick would have shipped:
the E1 branch's own tests passed without them because the lazy-open and
clean-scan changes landed after the experiment.

## 3c. E1 is a cadence change, not an algorithm change

E1 does not touch extraction, fragmentation, embedding, deduplication, fusion or
ranking, and it does not change the native `optimize()` implementation. It
changes **when** the existing maintenance call runs and persists why it has not
run yet. The semantic delta is that an index may legitimately be multi-segment
between maintenance passes — a state the read path already handles (it is the
state after a crash), but one that downstream code must not assume away.

Interaction points reviewed:

| Interaction | Why it matters | Status |
|---|---|---|
| Lazy fragment open (`ed973f6f`) | `needs_optimize()` returns `false` when the collection is not open, so it cannot see an incomplete index | safe: `finalize_writes` runs after the pass opened fragments for writing, so a writing pass still detects incompleteness; a crash without a write is covered by `retry:true` in the debt record; `93bf17f1` adapted the maintenance test to lazy open |
| Clean-scan Hit | returns before storage opens, so debt was never settled | **was broken, fixed** in `7e580ae0` (§3b) |
| Full build / staged publish | a fresh staged index was published unoptimized | **was broken, fixed** in `7e580ae0` (forced immediate) |
| Read-only open | must never write a debt record or optimize | `plan_maintenance` is only reached from a read-write `finalize_writes`; `write()` rejects read-only |
| Close | `close()` flushes but does not optimize | debt stays on disk; next open restores it; no data loss |
| Debt age | a workspace that stops writing could stay unoptimized forever | 24 h backstop (`debt_is_stale`), evaluated on the next pass; an idle workspace still needs `--maintain` |
| Crash mid-optimize | index may be incomplete | marker written with `retry:true` before native work; next open forces a full settle |
| Downgrade to a pre-E1 binary | older code reads the marker's **existence** only | safe by construction: an older `main` sees `needs_optimize = true` and runs immediate maintenance on its next pass; the JSON body is ignored |
| Upgrade from a legacy marker | old marker is an empty file | parse fails → `forced = needs_optimize` (true) → one immediate settle |
| Public status/CLI | no consumer reads `needs_optimize` outside storage | verified: no `needs_optimize` reference in `zg-cli` or the status API |
| Concurrent readers during deferral | reads must stay correct | same multi-segment query path as a post-crash index; measured availability in §3d |
| WAL recovery (0.8.1) | recovery opens and may flush collections | **covered**: `interrupted_wal_keeps_deferred_debt_and_settles_after_recovery` (`test/e1-wal-debt-20261205`, `6572c91d`) kills a deferred writer, asserts the WAL and the debt record both survive, that the first read recovers and still serves the row, that recovery keeps the marker byte-identical, and that a later pass settles it |

The algorithmic consequence is the drift already measured (§5): FTS is exact and
identical, vector top-10 identical 4/4, hybrid 3/4 with one file leaving the
top-10. That is a property of an approximate, multi-segment index, not of a
changed algorithm.

## 3d. Query availability during an index pass (measured)

Harness: `bench/probe_maintenance.py` (outside the repo), daemon mode, warm
resident handles, `--fts` queries at ~20 ms baseline.

| Corpus | Phase | n | p50 | p95 | p99 | max | errors |
|---|---|---:|---:|---:|---:|---:|---:|
| medium 373 MB | baseline | 40 | 23.8 ms | 42.7 | 320.8 | 320.8 | 0 |
| medium | during (optimize 9.5 s) | 751 | 25.8 ms | 43.7 | **51.4** | **3877 ms** | 0 |
| Ricons 4.6 GB | baseline | 20 | 17.1 ms | 18.9 | 19.2 | 19.2 | 0 |
| Ricons | during (optimize 97.4 s) | 8414 | 19.1 ms | 29.0 | **32.6** | **14186 ms** | 0 |

- Only 0.08 % of Ricons queries were affected (7 of 8,414; 2 exceeded 10 s), all
  clustered at pass boundaries (scan start, publish/commit), not across the
  optimize. p95/p99 hide them entirely.
- A pinned reader (a long query already running when the pass starts) blocks the
  writer's drain and the next query: pinned 5.1 s, first query after the trigger
  7.2 s on medium.
- 30 s `LockWait` was not reached (max 14.2 s). On slower storage or a larger
  index a boundary block can cross it and surface as `RESOURCE_BUSY`.
- Native phase 2 is lock-free; the blocks are the application write lock plus
  the exclusive read-cache residency, not native concurrency.
- `check_no_active_iterators` rejects optimize only while `DocIterator`s are
  open (scan API); searches do not create them and the engine never calls
  `create_iterator`.

## 3e. Write amplification is native optimize, not the row write

A one-file edit on the 373 MB copy:

| Step | Cost | Effect on disk |
|---|---:|---|
| `index_commit` (delete + reinsert one file's rows) | 525.8 ms | delta only |
| `index_optimize` (immediate policy) | 9.5–14.3 s (97.4 s on Ricons) | rewrites the whole collection |
| `flush` only (measurement hook) | **634.7 ms** | **+1 MB (+0.27 %)**, segment count unchanged |

After the flush-only write the new content is found by **FTS and vector search**
(unique marker `zqxflushprobe`), and in-process query latency stays sub-ms
(p50 0.12 ms vs 0.03 ms baseline). Four edits grow the index 373 → 378 MB
(+1.3 MB/edit) with no new segment.

Why the engine optimizes anyway: `index completeness < 1` after a write is a
property of the unsealed writing segment, not a searchability requirement.
Native `optimize()` merges **all** persisted segments (`merge_segments_ = true`);
the "build missing indexes only" mode exists in native source but not in the
shipped 0.8.1 library. The fix is therefore a policy change: flush on
incremental passes, compact on a size/tombstone policy.

### Segment-only optimize (no merge)

With the rebuilt native (`ZVEC_RESEARCH_SEGMENT_ONLY=1`, absent from the
shipped 0.8.1 library): `index_optimize` **905 ms** vs 9.5–14.3 s for the full
merge, +3 MB, **+1 segment per run** (optimize seals the writing segment).
That is the building block for a write path that never rewrites the collection:
flush per pass, segment-only compaction, and a bounded merge when the segment
count crosses a limit. The bounded merge itself is not in the shipped API; it
needs a small native addition (merge only a subset of segments).

## 4. Medium corpus (4,417 files, 366 MB index) — independent build

Cold-built by the audit with the clean `main` binary (so reuse identities are
consistent), 5 m 29 s, 1.35 GB peak, 3.25 M FS blocks.

| Pass | Pipeline wall | optimize | Peak RSS | FS blocks | Reuse |
|---|---:|---:|---:|---:|---|
| no-op | 1.06 s | — | 313 MB | 3,024 | — |
| line-shift edit, immediate | 6.77 s | 4.71 s | 949 MB | 801,640 | **566 of 567 fragments reused**, 1 embedded |
| line-shift edit, `bounded:4` | 2.01 s | 0.004 s | 452 MB | 36,536 | 275 reused, 1 embedded, 1 new |

Two capabilities survive visibly here:

- **E2 cross-pass content-addressed reuse is alive on `main`**: a line-shift edit
  (every line moves, no fragment text changes) computed one embedding and reused
  566 vectors through the per-file manifest, including vectors whose fragment IDs
  changed.
- **E2 does not remove the optimize cost**: the immediate line-shift pass still
  spent 4.71 s (70 %) in optimize.

A reuse attempt against the profiling index with a differently-built binary
returned `manifest_miss` and zero reuse. That is the identity guard failing
closed (the embedding backend build hash covers `src/models`), not a lost
capability.

## 5. Where the cold-build time goes (recorded, re-read)

From the 2026-12-04 profile artifacts (`run-cold`), Ricons 16,848 files, 1,341 s:

| Stage | Wall | Process CPU |
|---|---:|---:|
| prepare | 375.4 s (28.0 %) | 425.5 s |
| — extract | 254.1 s | |
| — fragments (embedding-input construction) | 58.2 s | |
| — chunk | 28.8 s | |
| commit | 484.2 s (36.1 %) | 460.5 s |
| — native write | 283.6 s | |
| — readback + manifest readback | 97.4 s + 97.1 s | |
| — publish | 100.6 s | |
| optimize | 77.6 s (5.8 %) | 517.6 s |
| embedding (overlapped) | 722.5 s | 1,236.6 s |

Cold optimize is *not* the dominant term; incremental optimize is, because it is
paid per edit against a fixed, large index.

## 5b. A real merge-introduced cost: every pass opens all native fragment collections

`ed973f6f` added `stored_index_unusable`, which calls `verify_storage()` before
every index pass. `verify_storage` opens **every native fragment collection**
(FTS + HNSW) to check checksums, plus (since `481721d2`) reads the `files` and
`directories` tables. On an index whose fragment stores are ~2.6 GB, that open is
not free even when nothing changed.

Ablation on the same 2.72 GB index, no writes, alternating runs; peak RSS is
stable to a few MB across runs (raw: `receipts/noop-verify-ablation.txt`):

| Variant | Peak RSS | No-op wall (quiet runs) |
|---|---:|---:|
| A — merged `main` (table reads + native fragment open) | **373.0–374.8 MB** | 6.8–7.4 s |
| B — A minus the `files.list()` + `directories.load()` reads | 357.1–357.6 MB | — |
| C — B minus `fragments.verify_storage()` (no per-pass verification) | 148.2–149.1 MB | — |
| D — pre-merge `b463708e` (no `stored_index_unusable`) | 146.3–148.2 MB | 5.9–6.5 s |

Attribution:

- the **native fragment open is the cost**: ~+209 MB of the +226 MB delta;
- the table reads cost ~16 MB;
- the pre-merge binary with the new 0.8.1 native library matches pre-merge, so
  the native upgrade is not involved.

This is not the 45 s incremental problem, but it is a real price paid on every
automatic refresh and on every incremental edit, and it scales with index size.
Candidate fix: verify on a bounded cadence / after an unclean shutdown only, or
verify without opening the vector/FTS indexes (manifest or metadata probe) — the
correctness intent (do not trust an index that cannot be opened) is preserved by
opening lazily on first use and rebuilding only on failure there (D6 §1).

## 6. Retrieval parity while maintenance is deferred

4 queries × 3 routes, run against a one-segment-deferred state and again after
catch-up (medium corpus):

| Route | Queries with identical top-10 file set | Note |
|---|---:|---|
| FTS | 4 / 4 | identical |
| Vector | 4 / 4 | identical |
| Hybrid | 3 / 4 | one query returned the same 8 files in both states; one query lost one file from the top 10 |

A query against the deferred *Ricons* index returned the edited file's symbols
(`class SendEmail`, range 14–205), so reads are served from the un-optimized
state. Unit tests on the candidate also assert FTS results under deferral.

Limitation: this is membership parity on one small query set without relevance
labels; it bounds the risk, it does not prove retrieval quality is unchanged.

## 7. Root cause and "first bad" attribution

| Mechanism | Introduced by | Date | Evidence |
|---|---|---|---|
| `finalize_writes()` optimizing **all four** collections whenever anything was written | upstream `#246` `f80ffcfa` | 2026-10-13 | commit adds `needs_optimize` + `directories/entities/files/fragments.optimize()` in `finalize_writes` |
| `replace_file` marks `needs_optimize = true` on every file write | same line of commits (`f80ffcfa`, `16603d26`) | 2026-10-13 | `git log -S 'needs_optimize = true'` |
| `dirty = DIRTY_ALL` on every file write | `ff4f4ac9` (local) | 2026-10-31 | `git log -S 'state.dirty = DIRTY_ALL'`; still present at `e783d594` |
| Local attempt to remove the per-pass cost | E1 `cc567c47`…`47cb38b4` | 2026-11-10 | branch `work/e1-bounded-maintenance-20261110`, never merged |

`replace_file` genuinely touches all four tables (file row, directories,
entities, fragments), so `DIRTY_ALL` is *accurate*; finer dirty masks are not the
lever (E1's own 2026-11-10 conclusion, re-confirmed by this audit). The lever is
*when* optimize runs.

This also reinterprets E1's verdict: its NO-GO was based on a 300-file corpus
where the fixed pass cost was ~0.85 s and deferral could not reach a 50 % wall
gate. At 2.72 GB the optimize is 33–51 s of a 40–60 s pass, so the same mechanism
is worth far more than the gate assumed. The measurement below is the missing
scale point.

## 8. Measurement limitations

- Shared host, load 2.5–3.8, another session's CPU-heavy jobs. Same-binary repeats
  differ by up to 29 %. Cross-arm conclusions use only differences larger than
  that; the deferral effect (4–5×) is far outside it.
- Debug builds (matching the 2026-12-04 profile). Absolute times are not release
  numbers; the ratios and the code path are what the audit needs.
- One index/corpus family for the headline numbers (Ricons-derived) and one
  independent medium corpus. No second large corpus was built.
- FS "output blocks" are process block counts, not device-level writes.
- Deferred-state ANN parity is measured on 4 queries without gold labels.
- The native C++ source is not present in this workspace, so
  `Collection::optimize()` semantics are established behaviorally (full rewrite
  equal to index size) rather than by reading `c_api.cc`.

## 9. Reproduction

All commands and raw receipts (`.out`, `.time`) are under
`/home/masis/src/.tmp/premerge-audit-20261204/receipts/`. The one-file harness is
`bench/run_arm.sh`; the sequential/parity passes are recorded in §3 and §6 with
their exact commands in the audit session log. Branches:

- `audit/premerge-recovery-20261204` — documents + instrumentation commit;
- `audit/premerge-b463708e-20261204` — pre-merge tree + same instrumentation;
- `audit/e1-bounded-port-20261204` — `main` + E1 commits, default `immediate`,
  tested (54 passed / 0 failed / 6 ignored in `storage::store`);
- `recovery/e1-bounded-20261204` — the same engine tree as two commits on `main`
  (`6145c891` recovery, `7e580ae0` hardening; no instrumentation, no docs).
