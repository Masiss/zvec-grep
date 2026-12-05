# Review: GC-DESIGN.md (segment GC design proposal)

Scope of this review: adversarial verification of `GC-DESIGN.md` (326 lines, 2026-12-05) against
the zvec native profile source, the engine write path, and the archived receipts. Doc is read-only;
nothing outside this file was modified.

Notation: `doc:N` = `GC-DESIGN.md` line N. `collection.cc` = `/home/masis/src/zvec-grep/.local/native/zvec-native-profile/src/db/collection.cc`.
`store/mod.rs` = `/home/masis/src/zvec-grep-audit-20261204/rust/crates/zg-engine/src/storage/store/mod.rs`.

## 1. Verdict

**NOT-READY** (as an implementation spec; the policy core is sound) — because two of the doc's
load-bearing mechanisms are not implementable with the primitives it cites: there is no native
split/byte-cap operation (`CompactTask` is strictly N inputs → 1 output, segment_helper.h:54-80), and
the §6 rollback guard cannot be enforced by an added manifest field because the decoder discards
unknown fields and never validates the version (manifest_codec.cc:976-978, version_manager.cc:42-73).

### Revision checklist from the external review (verified present / not sufficient)

| # | Requirement | Status |
|---|---|---|
| 1 | no hard N_max, dynamic fan-out | present (doc:56-63); contradicted by doc:325 "expose the segment cap" |
| 2 | separate DROP/EVACUATE/CONSOLIDATE/BUILD_INDEX, 1.5× only for consolidation | present (doc:99-115) |
| 3 | GC output never young, no age reset | present (doc:86-95) |
| 4 | byte-based ROI + estimator calibration | stated (doc:70-84) but **not validated** — the spike is doc-based (see U4) |
| 5 | separate input/write/temp/memory/CPU/time/rate/cumulative budgets | present (doc:121-129) |
| 6 | WA/SA as qualification targets | present (doc:204-213) |
| 7 | pressure-aware scheduling without idle starvation | present (doc:131-137); conflicts with a known SIGABRT exclusion (M5) |
| 8 | atomic publish of whole task set | present (doc:139-141) and **verified** in code (M-note below) |
| 9 | layout version + rollback an old binary cannot destroy | stated (doc:238-248) but **not enforceable as designed** (M3) |
| 10 | per-collection policy | present (doc:163-198) |
| 11 | `unchanged_live_bytes_rewritten` + rewrite-count distribution | present (doc:217-220, 231) but undefined storage/semantics (S2, S3) |

Verified as accurate in code (no action needed): `merge_segments_{true}` (include/zvec/db/options.h:64);
grouping cap 10M docs (include/zvec/db/schema.h:26, collection.cc:1360/1375/1384); bounded merge only
when `!purge_deleted_docs` and 30 % threshold (collection.cc:1209-1212, 1299, constants.h:44); optimize
seals the writing segment on every call (collection.cc:984-988); single version commit then input
destruction (collection.cc:1053-1118); `replace_file` deletes and rewrites all fragments of the file
(store/mod.rs:961-964, fn at 928); `EntityId` = `hex8(file_id)+sha256(fingerprint‖range)[..24]`
(domain/entity.rs:77-92); no byte-size field in `SegmentMeta`/`BlockMeta` (meta.h:178-260, 38-95).

## 2. Must-fix (with the concrete failure each causes)

**M1. Byte-bounded `S_max` has no executing primitive.**
`doc:53-55`: "`S_max` (256 MB, experimental) is the only hard layout invariant: every persisted segment is
byte-bounded; a merge that would exceed it is split."
Native compaction maps N input segments to exactly one output (`CompactTask::output_segment_id_` /
`output_segment_meta_`, segment_helper.h:54-80, 98-150) and grouping is driven by **document** counts
(`schema->max_doc_count_per_segment()`, collection.cc:1360, 1375, 1384; default 10,000,000,
schema.h:26/425). There is no split task and no byte cap.
Failure: the Ricons base (1.1 M docs in one segment) can never be brought under `S_max` by EVACUATE —
the spike's own selector skips it as oversized (`phys > budget_docs → continue`, collection.cc:1258-1266),
and §6.2's "one-time split" (doc:242) has nothing to execute it.

**M2. `S_max` is 256 MB in §3.1 and 128 MB in §3.8.**
`doc:53` vs `doc:179-180` (`fragments` 128 MB, `entities` 128 MB). This changes `N_target` (doc:57) and the
26-segment worked example (doc:59-60), and invalidates the spike's budget rationale.
Failure: the fan-out target and the budget split are computed from different constants; the doc cannot be
implemented without a second decision.

**M3. The §6.1 capability guard cannot refuse an old binary as written.**
`doc:238-241`: "A writer whose capability is below the layout version must refuse to open read-write; it
must not silently re-optimize."
Today the manifest decoder drops unknown fields (`default: break;`, manifest_codec.cc:976-978);
`Version::Load` never inspects `manifest.version` (version_manager.cc:42-73); `Version::Save` does not even
populate it (version_manager.cc:76-96). So an old binary reads a v2 manifest without error.
Failure: exactly the failure the doc warns about — old binary opens, its default `merge_segments_=true`
optimize merges the small GC segments back, and the layout is destroyed. Adding the field is necessary but
not sufficient; the codec needs a version-range check and a read-only fallback.

**M4. "Seal when the writing segment reaches the size cap" has no trigger.**
`doc:317-318`: "flush per pass (no seal), seal only when the writing segment reaches the size cap".
The only automatic seal test is `doc_count() >= schema_->max_doc_count_per_segment()` (collection.cc:1920-1922);
every other seal is the unconditional one inside `optimize()` (collection.cc:984-988).
Failure: the young tier is unbounded in bytes (bounded only by the 10 M-doc default), so flush-only churn
produces one giant un-sealed segment and a single later seal creates a segment far over `S_max`.

**M5. Pressure scheduling contradicts a documented native crash mode.**
`doc:133-134`: "`NORMAL`: ... foreground wins." / "`PRESSURE`: a minimum progress share even when the
workspace is never idle."
Native rejects optimize whenever any iterator is open (`check_no_active_iterators`, collection.cc:979) and the
engine's own suite records that overlapping iterator/write with optimize "fails and can SIGABRT"
(`#[ignore = "zvec 0.8.0 native maintenance exclusion: concurrent iterator/write during optimize fails and can
SIGABRT"]`, store/tests.rs:2886). Scalar list paths do open iterators (files/mod.rs:72-105,
directories/mod.rs:73-78).
Failure: a PRESSURE-mode GC lane that fires under load either fails every pass (the error propagates out of
`finalize_writes`, store/mod.rs:701-720) or aborts the process. The doc needs an explicit exclusion window,
retry/backoff semantics, and a statement that GC cannot preempt readers.

**M6. `DROP` admission as written requires a full scan, which is worst under disk pressure.**
`doc:101`: "`DROP` | no live rows | none (retire the directory)".
Native only discovers emptiness after reading the segment's rows and finding `doc_count == 0`
(segment_helper.cc:126-141). A zero-scan admission test does exist — `DeleteStore::range_count(min_doc_id,
max_doc_id)` (delete_store.h:120) compared with `doc_count()` — but the doc does not specify it.
Failure: `CRITICAL` "DROP first" (doc:135) reads whole segments precisely when the disk is full.

## 3. Should-fix

**S1. Estimator double-counts index bytes.** `doc:74-80` derives `estimated_live_bytes = allocated_bytes *
live_docs / physical_docs`. `allocated_bytes` is the directory size, which includes HNSW/FTS blocks whose size
depends on *whether BUILD_INDEX has run*; a segment awaiting `BUILD_INDEX` has no index bytes while an indexed
one does. Calibration must record the index state it was measured in, and `est_rewrite` must be recomputed
after indexing, or ROI oscillates between "cheap" and "expensive" for the same segment.

**S2. Per-segment GC state has no home.** `logical_age`, `last_gc_cycle`, `rewrite_count` (doc:82-84) have
nowhere to live: `SegmentMeta` exposes only id, persisted blocks, indexed vector fields and writing block
(meta.h:178-260). §6 should specify the sidecar file, its atomicity relative to the native manifest commit,
and the reconciliation rule when the sidecar and manifest disagree (orphan sweep, rollback, restore).

**S3. `unchanged_live_bytes_rewritten` is over-specified and expensive.** `doc:217-219` defines it on
`(doc_id, content_hash)` pairs. Rows already carry a content hash: `EntityId` is
`sha256(content fingerprint ‖ source range)` with `file_id` (domain/entity.rs:77-92), already the row key.
Define the metric over the stored key (and count rows whose rewrite preserved it) instead of a new per-row
hash; otherwise the metric will not be implemented.

**S4. §9 reports WA without a denominator, violating §4.** `doc:301-302` "write amplification for the cycle ≈
1.6–1.7" vs `doc:207-209` "state the denominator ... with every number". Arithmetic says it is
output/reclaimed (192/113); say so.

**S5. Delete-store bytes are missing from the SA formula.** `doc:210-211` lists "retired_pinned + other". Each
flush that modifies the delete store writes a **new, full numbered bitmap snapshot** (segment.cc:2306-2321),
and there is no per-id removal API (delete_store.h:66-124), so tombstones are never reclaimed. This also
weakens `doc:186-189` ("leaves no tombstone backlog") for files/directories.

**S6. §3.8's budget shares do not add up to a schedule.** `doc:180-183` gives 60-70 / 25-30 / 5 / 5 %, and
`doc:184-185` allows borrowing; combined with per-collection atomic commits (`doc:196-198`) the scheduler has
four independent publishers. State the global admission order and what happens when two collections both
want the disk in the same minute.

## 4. Claims that are still unproven or overstated

**U1.** `doc:141-143`: "A ~1 s publish at `S_max = 256 MB` is a hypothesis; the measured 9–14 s at 4.6 GB was
dominated by application lock and reader drain, not linear in segment size."
The receipts put 9.5–14.3 s on the **373 MB** index and 97.4 s on Ricons (receipts/flush-only-write-20261205.txt:11-14),
so "9–14 s at 4.6 GB" is a number mismatch. The "dominated by application lock and reader drain" attribution
has no measurement behind it and is contradicted by the spike's own split (18.2 s of the 19.2 s is fragments
compaction, doc:299). Rewrite as an explicit hypothesis; do not assert causation.

**U2.** §9 as a whole is **UNVERIFIED**. There is no archived run log: `receipts/` contains the patch
(`receipts/gc-spike-native.patch`) but no `ZG-GC` output, and neither the patch nor the run is listed in
`receipts/MANIFEST.md`. The numbers (486→373 MB, −113 MB, 19.2 s, p50 0.19 ms, steady-state 12 µs) are single-run,
one workload, host load unstated. Archive the log and hash it before §9 is cited as evidence.

**U3.** `doc:291-297` "Selected segments (logs)" is not verbatim. The patched code prints
`ZG-GC cand seg=%d phys=%zu live=%zu g=%.3f roi=%.2f` (receipts/gc-spike-native.patch:226); the shown lines are
reformatted and drop the collection name prefix that identifies which collection logged them. Label as a
normalized excerpt.

**U4.** `doc:323-325`: "Garbage-first selection with a per-run budget works and recovers the garbage without
touching clean segments." True, but the spike implemented **document-count** garbage
(`garbage = (physical - live)/physical`, patch:214-231) with a **doc** budget (`ZVEC_RESEARCH_GC_BUDGET_DOCS`,
patch:167-185; collection.cc:1163-1180), i.e. the pre-revision policy. It therefore does not support the doc's
central revision — byte-based `g`, byte ROI, calibration (requirement 4). Only the *selection shape* is proven.

**U5.** `doc:309-311`: "The base segment holds 1.1 M docs, far above the 131 k doc budget; if it were dirty it
would be skipped as oversized." Consistent with the code path (collection.cc:1258-1266) but unsupported by any
archived run; the Ricons conclusion rests on U2.

**U6.** `doc:110-114`: "Lucene applies it to natural merges and **makes one exception** ... (verified in
`TieredMergePolicy.java` lines 578–593). Do not add any other override." **UNVERIFIED** — no Lucene source is
on disk in this environment, so "verified" cannot be reproduced, and the 1.5× output rule is not a rule I can
confirm exists in `TieredMergePolicy` (Lucene's documented knobs are `segmentsPerTier`, `maxMergeAtOnce`,
`floorSegmentMB`, `deletesPctAllowed`). Replace with a quoted excerpt + URL, or downgrade to "inspired by".

**U7.** `doc:65-66`: "native segment metadata has no byte-size field (verified)." Correct
(meta.h:178-260, BlockMeta at 38-95 has no offsets/sizes), but the consequence is unstated: `allocated_bytes`
must be `stat`ed per segment per cycle and is the only signal available; the planner therefore depends on
filesystem metadata, not on the manifest. Say that, since it affects crash/rollback reasoning.

**U8.** `doc:59-60`: "With `S_max = 256 MB`, a 4.6 GB live set at 30 % garbage needs ~26 segments". Arithmetic
holds for 256 MB (6.57 GB/0.25 ≈ 26) but is inconsistent with §3.8's 128 MB policy (would be ~52), and "4.6 GB
live set" conflates live bytes with total index size (doc:11-13 calls 4.6 GB the Ricons index).

## 5. Missing correctness protocol details

- **Concurrent delete during evacuation (partially verifiable, must be stated).** Optimize snapshots the delete
  set with `delete_store_->clone()` before locking down (collection.cc:1001-1004), so rows deleted during the
  cycle are *copied into the output*. That is only safe if global doc ids survive the reduce. `_zvec_g_doc_id_`
  is preserved in the scalar-reuse fast path (segment_helper.cc:326-338) and blocks carry min/max doc ids
  (segment_helper.cc:541-542), but I did **not** verify the full-population reduce preserves them —
  **UNVERIFIED**. The doc must state the invariant ("evacuation preserves row identity; tombstones stay
  authoritative") and add a test: delete file, start evacuation, delete again mid-cycle, assert no resurrection.
- **Delete-store ordering / resurrection window (missing).** Deletes reach disk only at flush, as a new
  numbered bitmap snapshot (segment.cc:2306-2321); there is no per-delete WAL. GC is safe only while it never
  removes tombstones. Write down: "GC must not mutate, prune, or rewrite the delete store; only flush may
  advance `delete_snapshot_path_suffix`."
- **Pinned-reader retirement (missing assumption).** In-process safety comes from the unique schema lock plus
  iterator rejection (collection.cc:975-985, 1053-1060). Cross-process is safe only because read-only sessions
  take the **shared** storage flock and writers the exclusive one (store/mod.rs:1206-1215, 1217-1232) — so
  single-writer is an implicit precondition of the daemon GC lane. State it, or the "publish stalls queries"
  guard (doc:232) is answering the wrong question.
- **Crash between output move and version commit (missing).** Output directories are moved to final names in
  phase 2, before the commit (collection.cc:1030-1047); the in-process path only cleans up on error
  (collection.cc:1013-1016). Recovery repairs this via `cleanup_orphan_segment_dirs`
  (collection.cc:2385-2392, 2456-2535) **only on a read-write open**. Segment ids advance in memory and are
  persisted at commit (collection.cc:228-236, 1075, 2419), so the sweep is what prevents id collisions with
  leftovers. GC multiplies the number of these windows by ~10³; §6 needs a crash-injection test.
- **Manifest/version edge cases (missing).** §6 does not say what happens when: the sidecar is newer than the
  manifest (rollback to a backup), the manifest names a segment whose dir was swept, `N_target` is recomputed
  while a cycle is in flight, or two collections' GC cycles interleave with a schema/model change (which
  already forces a writing-segment switch, collection.cc:1907-1965).
- **`N_target` semantics (missing).** `N ≤ N_target` (doc:214) is defined on `allocated_bytes`, which includes
  garbage; an evacuated collection therefore *raises* its segment count toward the target by design. State
  whether `N_target` is computed pre- or post-evacuation, or the read-amplification target will appear violated
  after a successful cycle.

## 6. Prototype / measure next, in order

1. **Delta replacement in `replace_file`** (doc:157-161) — measures the garbage-creation rate that every other
   number depends on; lowest risk, largest expected win (today all of a file's fragments are rewritten,
   store/mod.rs:961-964).
2. **Re-run the GC spike with byte-based selection and a byte budget** (not `ZVEC_RESEARCH_GC_BUDGET_DOCS`),
   archiving the `ZG-GC` log and hashing it into `receipts/MANIFEST.md`; per-collection `index_build_factor`
   from measured reclaim vs rewrite (fragments FTS+HNSW, entities HNSW-only).
3. **`unchanged_live_bytes_rewritten` + rewrite histogram** on the same run, derived from the existing
   `EntityId` key, so the anti-thrashing metric exists before the policy is tuned.
4. **A native partial-split task (byte-bounded output)** — prerequisite for `S_max` as an invariant and for
   Ricons; measure split cost on the 1.1 M-doc base.
5. **Byte/time-based seal trigger** and its segment-count growth under 1,500-edit churn (today only the
   10 M-doc test exists, collection.cc:1920-1922).
6. **Publish-pause decomposition**: instrument phase 1/2/3 separately (the `native_timeline::Span` machinery
   already exists, collection.cc:497-560) to replace the unsupported "lock and reader drain" attribution (U1).
7. **Concurrent-delete-during-evacuation test** and a doc-id-preservation proof (Section 5).
8. **Old-binary-opens-v2 test** after the codec change, including the read-only fallback (M3).
9. **Delete-store growth and filter cost** vs bitmap size under hard-delete churn (S5) — this is also the
   answer to open question 7.4 (doc:254).

## 7. Integrity

- `sha256(GC-DESIGN.md)` as read: `4e7f8ff3a5bfc7c808a08d5d51f671eb11c1faa72571d4824565e71ff6b78487`
  (326 lines; hash taken before any reading of the file, and the file was not modified).

## Sources

Local only; no network access was used and no external URLs were consulted.

- `rust/docs/premerge-recovery-20261204/GC-DESIGN.md`
- `rust/docs/premerge-recovery-20261204/receipts/gc-spike-native.patch`, `flush-only-write-20261205.txt`, `MANIFEST.md`
- `/home/masis/src/zvec-grep/.local/native/zvec-native-profile/src/db/collection.cc` (lines 966-1130, 1140-1430, 1900-1970, 2360-2535)
- `.../src/db/index/segment/segment_helper.{h,cc}`, `segment.cc` (2280-2330), `segment_manager.cc`
- `.../src/db/index/common/delete_store.h`, `meta.h`, `schema.cc`, `constants.h`, `version_manager.cc`, `manifest/manifest_codec.cc`
- `.../src/include/zvec/db/schema.h`, `options.h`
- `rust/crates/zg-engine/src/storage/store/mod.rs` (lines 640-730, 900-1000, 1200-1240), `store/tests.rs:2886`
- `rust/crates/zg-engine/src/storage/fragments/mod.rs:270-330`, `files/mod.rs:72-105`, `directories/mod.rs:73-78`
- `rust/crates/zg-engine/src/domain/entity.rs:77-92`

Unverifiable in this environment: Lucene `TieredMergePolicy.java` (U6), the GC spike run outputs (U2),
and the exact Ricons 4.6 GB rewrite volume.
