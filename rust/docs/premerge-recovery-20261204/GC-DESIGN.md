# Segment GC design (proposal)

Status: design proposal, not implemented. Scope: zvec-grep storage (fragments /
entities / files / directories collections), 2026-12-05.

## 1. Problem and constraints

Measured on the audit builds:

- A one-file edit is a delta write: `index_commit` 526 ms, ~1 MB.
- Native `optimize()` merges **all** persisted segments (`merge_segments_=true`,
  groups capped at 10M docs): 9.5–14.3 s on a 373 MB index, 97.4 s and a 4.6 GB
  rewrite on Ricons.
- The engine calls it after every writing pass because `index completeness < 1`
  (the unsealed writing segment counts as unindexed). Flush-only keeps rows
  searchable (FTS + vector) and costs 0.63 s and +1 MB.
- Bounded merge (`ZVEC_RESEARCH_MAX_SEGMENTS`) only merges the **smallest**
  segments to cap the segment count, and is skipped entirely once global garbage
  exceeds 30 % — then it falls back to a full merge.

Constraint set:

- Segments are immutable; deletion is a global tombstone (`delete_store`).
- The only way to reclaim dead bytes is to rewrite the segment that holds them
  (copying/evacuation). Mark-sweep can free a whole segment only when it is
  100 % dead, which never happens for a mixed corpus.
- Queries fan out over all segments; publish swaps a manifest under a short
  exclusive lock. Both costs grow with segment size and count.
- Disk is SSD: rewrite volume is endurance, not just time.

## 2. What good GC designs teach us

| Source | Mechanism | Lesson for segments |
|---|---|---|
| G1 (JVM) | Region-based, generational, **evacuating**, incremental; young collections plus **mixed** collections that evacuate old regions with the most garbage first; soft pause target | Pick dirty segments by ROI, bound work per cycle, keep a young/old split; publish = safepoint |
| Lucene `TieredMergePolicy` | Merges similar-sized segments, `segments_per_tier`, `max_merge_at_once`, floor segment size, **does not over-merge**, never produces a segment less than ~1.5× the largest input | Tiered merges control fan-out; without the 1.5× rule and a floor, write amplification explodes (published simulation: 94× with defaults, 3.6× with a floor, 7.7× with the 1.5× rule) |
| RocksDB | Leveled minimises space amp (≈1.1) at high write amp; tiered/universal trades space for write amp | The three amplifications (write, read, space) are a triangle; choose per workload, expose the knobs |
| Scylla ICS | Splits large SSTables into fixed-size **fragments** (1 GB runs) so compaction is incremental; space-amplification goal (1–2) | Fixed maximum segment size is a prerequisite for bounded GC work |

Two conclusions:

1. **Copying GC is the only fit** (segments are immutable; evacuation is the
   merge). The design question is selection and budget, not algorithm class.
2. **Code edits are not allocation-local**: a file edited today may live in a
   segment written a year ago. Age-based generations are weak here, so the
   primary policy must be **garbage-first by ratio**, with tiering only for the
   small/young segments.

## 3. Design: budgeted, region-based, garbage-first evacuation

### 3.1 Regions and the fan-out target

- `S_max` (256 MB, experimental) is the only hard layout invariant: every
  persisted segment is byte-bounded; a merge that would exceed it is split.
- **No hard segment-count cap.** Fan-out follows the data:

  N_target = ceil(allocated_bytes / S_max) + N_slack   (N_slack = 4..8)

  This is a policy target, not an invariant. With `S_max = 256 MB`, a 4.6 GB
  live set at 30 % garbage needs ~26 segments; a fixed cap of 24 would force
  continuous merges. If fan-out becomes too expensive at large N, the fix is
  the search architecture (tiered/hierarchical fan-out), not GC thrashing.
- The legacy monolithic base (4.6 GB) is split once by a rebuild.

### 3.2 Per-segment state: bytes, not document counts

`doc_count()` / `doc_count(filter)` are **document counts, not bytes**; native
segment metadata has no byte-size field (verified). Use the segment directory
size (`stat`) as `allocated_bytes` and derive:

    physical_docs, live_docs
    estimated_live_bytes   = allocated_bytes * live_docs / physical_docs
    estimated_reclaim      = allocated_bytes - estimated_live_bytes
    estimated_rewrite      = estimated_live_bytes * index_build_factor
    logical_age, last_gc_cycle, rewrite_count

Record `actual_reclaim` (dir size before/after) and `actual_write_bytes` each
cycle and calibrate the estimator. A doc-based ratio can be far off when row
sizes vary (a 30 % dead-doc ratio can be 4 % dead bytes). Vector rows are
near-uniform (fixed-dimension embeddings), text rows are not; measure per
collection.

ROI is `estimated_reclaim_bytes / estimated_rewrite_bytes`. `g/(1-g)` is only
the ideal case when bytes are linear in docs and index build is free.

### 3.3 Generations by logical age, never by output size

- **Young** = `logical_age < Y` and never rewritten by GC. **Old** otherwise.
- A GC output inherits `max(logical_age of inputs)` and its `last_gc_cycle`; it
  is **never** young because it is small. Young-by-size is the thrashing bug:
  an evacuated old segment would be re-merged by the next tier pass.
- New versions of edited files are the only genuinely young data (they land in
  the writing segment).
- Rules: no auto-merge of GC output into the young tier; no logical-age reset;
  no copying data merely to promote a generation.

### 3.4 Four operations with separate admission

| Operation | Admission | Rewrite |
|---|---|---|
| `DROP` | no live rows | none (retire the directory) |
| `EVACUATE` | byte garbage ratio ≥ `G_min`, ROI > 1 | the dirty segment(s), output ≤ `S_max` |
| `CONSOLIDATE` | fan-out above `N_target`; geometric growth | compatible segments only |
| `BUILD_INDEX` | segment lacks a ready vector index | the segment's index |

- `EVACUATE` deliberately **does not** require the 1.5× output rule: a 256 MB
  segment with 70 % garbage is worth rewriting to 76.8 MB. Lucene's
  `forceMergeDeletes` is the analogous path (10 % delete threshold, output
  capped at `maxSegmentSize`).
- `CONSOLIDATE` uses the 1.5× rule (output ≥ 1.5 × largest input) to prevent
  O(N²) rewrites. Lucene applies it to natural merges and **makes one
  exception**: when the largest input already has deletes ≥ `deletesPctAllowed`
  (20 %), the merge is allowed anyway (verified in `TieredMergePolicy.java`
  lines 578–593). Do not add any other override.
- No shared `OR` across operations.

### 3.5 Budgets and scheduling

`512 MB` is an **input budget** only, and experimental. Track separately:

| Budget | Scope |
|---|---|
| input | bytes read per task |
| write | filesystem bytes written (segment + index + temp) |
| temporary space | peak temp usage; reserve ≥ 2 × output + 10 % |
| memory / CPU | peak RSS, builder threads |
| time | soft deadline only; the native builder is not preemptible |
| rate | maintenance I/O per minute |
| cumulative | total rewrite per day/week |

Scheduling states:

- `NORMAL`: GC runs when candidates pay and resources are free; foreground wins.
- `PRESSURE`: a minimum progress share even when the workspace is never idle.
- `CRITICAL`: `DROP` first, then highest-ROI evacuation; if the index is mostly
  live data, apply indexing backpressure and report — do not lower `G_min`
  blindly (that raises WA and can fill the disk faster).

Publication is **atomic per cycle**: one optimize call with all tasks; native
applies every task meta in a single version commit and then retires inputs
(verified `collection.cc` optimize phase 3). Not per-output. A ~1 s publish at
`S_max = 256 MB` is a hypothesis; the measured 9–14 s at 4.6 GB was dominated
by application lock and reader drain, not linear in segment size.

### 3.6 No full merge in steady state

Major compaction is reserved for schema/model change and explicit rebuild.

### 3.7 Garbage prevention (source-level, confirmed)

`replace_file` (`store/mod.rs:928`) deletes **all** fragments of the file and
rewrites **all** of them, even unchanged ones. A one-line edit invalidates
every fragment in the file. `EntityId` = hash(file, content fingerprint, source
range), so ids are stable only where content and range are unchanged (typically
the prefix before an edit that shifts lines).

Prototype a delta replacement: fetch the file's existing fragment ids, delete
only missing/changed ids, write only new/changed ones; measure garbage,
embedding reuse and read cost. Full content-addressed fragment identity is a
larger schema change. This attacks garbage before GC tuning: the cheapest
garbage is the garbage never created.

### 3.8 Per-collection policy (do not share one policy)

The four collections differ in schema, size, cardinality and churn; one policy
is wrong for at least two of them. Measured on the 373 MB copy:

| Collection | Fields | Size | Base docs | Rows per file edit | GC shape |
|---|---|---:|---:|---:|---|
| `fragments_*` | text (FTS) + vector | 256 MB | 83 k | ~20 | evacuation cost = FTS + HNSW rebuild |
| `entities` | metadata + vector | 92 MB | 66 k | ~17 | evacuation cost = HNSW rebuild |
| `files` | scalar only | 5.5 MB | 4.4 k | 1 | rewrite whole, trivial |
| `directories` | scalar only | 0.3 MB | 3 k | 0–1 | rewrite whole, trivial |

Policy split:

| Collection | Strategy | `S_max` | `G_min` | Budget share |
|---|---|---:|---:|---:|
| fragments | garbage-first `EVACUATE`, byte ROI | 128 MB | 25–30 % | 60–70 % |
| entities | garbage-first `EVACUATE`, byte ROI, HNSW factor in `est_rewrite` | 128 MB | 30 % | 25–30 % |
| files | `CONSOLIDATE` the whole collection when dirty (no EVACUATE) | n/a | n/a | 5 % |
| directories | rewrite whole on change; `DROP` empty | n/a | n/a | 5 % |

Rules:

- `files`/`directories` are smaller than one `S_max` segment: a full rewrite is
  cheaper than any GC bookkeeping and leaves no tombstone backlog. Do not give
  them the same incremental machinery.
- `fragments` and `entities` carry vector indexes; their rewrite cost is
  dominated by index construction, not row copy. Use a per-collection
  `index_build_factor` in `est_rewrite`.
- Churn is ~17–20× higher in fragments/entities than in files, so the byte
  garbage thresholds are per collection.
- Budgets are per collection with borrowing: unused file/directory share can
  move to fragments when it is idle.
- Each collection is a separate native collection with its own manifest, so a
  GC cycle commits atomically **per collection**; cross-collection consistency
  is not required for reads.

## 4. Targets to qualify, not proven bounds

- **Work per cycle** ≤ input budget; total I/O = input + output + index build +
  temp; peak temp ≤ reserve. "512 MB" is not a total-cost bound.
- **Write amplification.** In steady state, if garbage is created at the same
  rate as new data, the ideal total is `WA ≈ 1/g` (initial write + GC):
  30 % → 3.33×, 20 % → 5.0×, 15 % → 6.67×. Tier merges, index construction and
  WAL add more. `WA ≤ 4×` is a **qualification target**, not a guarantee; state
  the denominator (logical payload / incremental persistence / native physical
  writes) with every number.
- **Space amplification.** `SA = (live + garbage + temp + retired_pinned +
  other) / live`. It is bounded only while reclaim ≥ creation; otherwise the
  backlog grows regardless of how small each cycle is. Measure the backlog
  slope, not just a snapshot.
- **Read amplification.** `N ≤ N_target` (dynamic). If `N_target` is large, fix
  search fan-out rather than force GC.
- **Publish pause.** Measure p50/p99; do not assume linearity in `S_max`.
- **Primary anti-thrashing metric:** `unchanged_live_bytes_rewritten` — bytes
  of live rows copied in a cycle whose `(doc_id, content_hash)` did not change
  — plus the distribution of rewrite counts per row. If unchanged bytes exceed
  reclaimed bytes, the cycle is net-negative and the policy is wrong.

## 5. Failure modes and guards

| Risk | Guard |
|---|---|
| Cascading merges (O(N²)) | 1.5× rule for CONSOLIDATE only; delete exception only |
| GC output re-enters the young tier | logical age; never young by size; no age reset |
| A hot file keeps dirtying one segment | byte-based `g`; ROI > 1; new-garbage requirement |
| Garbage concentrated in one huge legacy segment | one-time split into `S_max` segments |
| GC starves under continuous load | NORMAL/PRESSURE/CRITICAL with minimum progress |
| GC becomes a garbage source | `unchanged_live_bytes_rewritten` + rewrite-count histogram |
| Publish stalls queries | atomic version commit; measure; small `S_max` |
| Disk fills before GC | CRITICAL: DROP first, highest ROI; backpressure if live-dominated |
| Metrics absent | `N`, `Σallocated`, `Σlive`, byte-`g` histogram, WA/SA per cycle, rewrite counts, publish ms |

## 6. Migration and rollback contract

1. Write a **layout version and capability flag** into the manifest. A writer
   whose capability is below the layout version must refuse to open read-write;
   it must not silently re-optimize (the old binary would merge small segments
   back and destroy the layout).
2. Repartition the legacy base once (`max_doc_count_per_segment` for `S_max`);
   reuse persisted embeddings through the content-addressed manifest instead of
   re-embedding the source.
3. Enable flush-only writes and the daemon GC lane.
4. Rollback = restore the backup, or an explicit down-migration that runs one
   full optimize with user consent. Test that an old binary refuses, rather
   than mutates, a v2 index.

## 7. Open questions (to settle by measurement)

- `S_max` 128 vs 256 vs 512 MB: publish pause vs segment count vs GC granularity.
- `G_min` 0.2 vs 0.3 vs 0.4: space amp vs write amp under the real churn rate.
- Tier merge policy for the writing/sealed segments (`T = 4` vs 8).
- Does the delete store scale to many segments (filter cost per query)?
- Native cost of per-segment `doc_count(filter)` in the planner.

## 8. References

- G1: Oracle GC tuning guide, "Garbage-First (G1)"; Dev.java G1 overview;
  Red Hat "Part 1: Introduction to the G1 Garbage Collector".
- Lucene: `TieredMergePolicy.java`; "Merge Policy Tuning and Write
  Amplification" (search at depth); LUCENE-10574 write-amplification simulation
  (94× / 3.6× / 7.7×).
- RocksDB: "Compaction" wiki; "RocksDB Tuning Guide" (amplification factors);
  "Optimizing Space Amplification in RocksDB" (CIDR 2017).
- ScyllaDB: "Choose a Compaction Strategy"; "Maximizing Disk Utilization with
  Incremental Compaction"; "Incremental Compaction 2.0".

## 9. Spike results (2026-12-05)

Implementation: `receipts/gc-spike-native.patch` (only `build_compact_task`),
rebuilt profile library, two env knobs:

- `ZVEC_RESEARCH_GC_MIN_RATIO_PCT` — garbage threshold (0 disables the branch).
- `ZVEC_RESEARCH_GC_BUDGET_DOCS` — per-run budget in docs (default 131072).

Selection: per segment `g = 1 - live/physical`; candidates with `g >= min`,
sorted by `g / (1 - g)`; take while the doc budget allows; compact that set with
the delete filter (purges tombstones); build missing indexes on the rest. A
segment larger than the budget is skipped as oversized.

### Medium (373 MB, 1,500 of 2,993 `.cs` files edited, one flush pass)

| | before GC | after GC |
|---|---:|---:|
| index size | 486 MB | **373 MB (−113 MB, −23 %)** |
| segment dirs | 3 | 4 |
| query p50 (in-process) | — | **0.19 ms** (p95 0.33, max 1.43) |

Selected segments (logs):

```
fragments  seg=21 phys=83007 live=51923 g=0.374 roi=0.60
entities   seg=11 phys=66367 live=40583 g=0.389 roi=0.64
files/dirs 3 segments, 7443 docs
```

`index_optimize` 19.2 s (fragments 18.2 s, entities 0.95 s, files 0.97 s).
Clean segments were not touched. Reclaimed 113 MB by copying ~97 k live docs:
write amplification for the cycle ≈ 1.6–1.7, versus a full merge that would
rewrite all 486 MB including the ~330 MB clean part.

Steady state (next pass): only 1–2 doc segments were dirty; `index_optimize`
**12 µs**.

### Ricons (4.6 GB)

One edit leaves `g < 0.3 %`, so nothing is selected — correct. The base segment
holds 1.1 M docs, far above the 131 k doc budget; if it were dirty it would be
**skipped as oversized**. That is the case the one-time split must remove.

### Pathology observed

Native `optimize()` seals the writing segment on **every** call, so each pass
adds a segment and repeated passes create tiny 1–2 doc segments. The production
path must not use optimize as the GC vehicle: flush per pass (no seal), seal
only when the writing segment reaches the size cap, and run GC on the sealed
segments.

### Verdict

Garbage-first selection with a per-run budget works and recovers the garbage
without touching clean segments. Remaining work before the design is complete:
split the legacy base, expose the segment cap, and run GC as a daemon lane
rather than through `optimize()`.

## 10. What Rust teaches

Rust has no tracing GC. Its ecosystem solves reclamation with ownership, arenas,
epochs and atomic snapshots - which map more directly onto immutable segments
than any mark-sweep design.

| Rust mechanism | Storage mapping | Consequence for this design |
|---|---|---|
| RAII / deterministic `Drop` | explicit segment lifecycle; DROP is a real operation, not a finalizer | crash safety stays in WAL/manifest, not in a background tracer |
| Arena / region (`bumpalo`) | segment = region; allocate append-only, free the whole region | confirms copying/region reclamation; mark-sweep is not applicable |
| Epoch reclamation (`crossbeam-epoch`) | pinned readers hold an epoch guard; a retired segment is freed only after every older guard is gone | gives the missing reader-safe retirement protocol and a real bound on `retired_pinned` instead of a global drain |
| `ArcSwap` / `Arc` snapshot | immutable manifest snapshot; readers load an `Arc`, writers swap a new one atomically | publish without stopping queries; the old segment set is freed when the last reader drops |
| Generational arena (slot + generation) | segment/manifest identity with a generation counter; layout version | prevents ABA/stale references after reuse; only works if the manifest codec actually validates the version (review M3) |
| Tantivy `LogMergePolicy` | log-size levels, `min_num_segments`, `max_docs_before_merge`, `del_docs_ratio_before_merge` | a simpler proven policy: group by log2(size), merge a level on count or delete ratio |

Two refinements this forces on the proposal:

1. **Publication becomes an epoch/`ArcSwap` protocol**, not "publish and wait for a
   drain". A reader registers a guard before resolving a manifest snapshot; the
   writer swaps the snapshot and appends the old segments to a retire list; the
   list is drained when epochs advance. This is the piece the independent review
   marks as missing (pinned-reader retirement, no stop-the-world window).
2. **Tantivy is a viable fallback policy.** It merges a whole level when the
   level has `>= min_num_segments` segments or any segment exceeds
   `del_docs_ratio_before_merge` (doc-based, which is exactly the limitation we
   corrected with byte-based ROI). If per-segment ROI plus byte stats proves too
   complex for the first version, level-based merging is a proven simpler shape.

Not applicable: tracing-GC crates (`gc`, `shifgrethor`) need roots, write
barriers and `unsafe`; immutable segments have none of those problems. Do not
port a tracer.

## 11. Stage 2 spike: partition works, but cannot split one segment

Implemented in the profile tree (`receipts/gc-stage2-native.patch`):
`ZVEC_RESEARCH_GC_OUTPUT_DOCS` (default 65536) partitions the selected set into
groups whose live docs fit the target, one `CompactTask` per group.

Measured on the 427 MB copy after 1,000 edits, target 8,000:

```
fragments seg=24 phys=51923 live=35022 g=0.326
fragments seg=25 phys=16111 live=8763  g=0.456
fragments seg=27 phys=7879  live=4844  g=0.385
compact segments=1 live_docs=35022 output_target=8000
compact segments=1 live_docs=8763  output_target=8000
compact segments=1 live_docs=4844  output_target=8000
```

Result: 3 outputs (one per selected segment), GC 11.7 s, 427 -> 404 MB,
fragments segments 6 -> 7, verify pass OK, FTS and vector queries return the
edited rows. But **every output is still above the target** (35 k > 8 k):
`CompactTask` is N inputs -> 1 output, so a single oversized segment cannot be
split. Consequences:

- Partitioning bounds output size only when many inputs are merged.
- The 4.6 GB legacy base cannot be brought under `S_max` by GC at all; it needs
  a one-time rebuild or a native multi-output task.
- A fully dead segment is still compacted (live=0) instead of being retired;
  `DROP` remains unimplemented.

## 12. Stage 2 results: capped rebuild + partition + DROP

### Capped rebuild

`ZG_SEGMENT_MAX_DOCS` applies only when a collection is **created**, so an
existing index keeps its native 10M-doc cap and a rebuild picks the new one up.
Rebuilt the 4,418-file copy with cap 20,000 (3 m 14 s, 64,506 entities):

| collection | segments |
|---|---:|
| fragments | 6 |
| entities | 5 |
| files | 2 (one persisted + writing) |
| directories | 2 (one persisted + writing) |

### Partition on the capped layout

2,000 files edited (index 375 -> 536 MB), then GC with output target 20,000:

```
compact segments=2 live_docs=14525
compact segments=1 live_docs=10272
compact segments=2 live_docs=14478
compact segments=1 live_docs=13461
compact segments=3 live_docs=4418
```

GC 10.8 s, 536 -> 403 MB (-133 MB), every output <= 20 k live docs, verify pass
OK. The partition now does what it could not on a monolithic base: outputs are
bounded because the inputs are bounded.

### DROP

`CompactTask.drop_only_` retires fully dead segments with no copy. On a copy
whose only sources were deleted: `ZG-GC drop seg=3/6/7`, fragments 2 -> 1,
index 2.2 MB -> 0.672 MB, verify pass OK. The commit loop needed no change: a
null `output_segment_meta_` already means "remove inputs, add no output".

### Production recommendation

- Rebuild Ricons once with `ZG_SEGMENT_MAX_DOCS = 65536` (~256 MB fragments) to
  get ~18 bounded segments; then the GC partition keeps outputs bounded.
- The cap should become an engine policy (config), not an env-only knob.
- DROP stays the `drop_only_` flag; do not add a task variant.

## 13. ROI correction and the final policy

The earlier admission rule was inconsistent. With `ROI = reclaim / rewrite =
g / (1 - g)`, a 30 % garbage segment has ROI **0.43**; requiring `ROI > 1`
would reject every segment the 30 % threshold admits. The rule also ignored
index rebuild cost.

Corrected metric:

```
efficiency = g / ((1 - g) * (1 + f))      f = index rebuild cost factor
```

Admission: `g >= G_min` **and** `efficiency >= E_min`, sorted by efficiency.
With `f = 0.30`, `E_min = 0.50`:

| g | efficiency | passes? |
|---:|---:|---|
| 0.30 | 0.33 | no |
| 0.40 | 0.51 | yes |
| 0.50 | 0.77 | yes |

So the effective garbage threshold is ~40 %, which also aligns with total write
amplification `WA ~= 1/g`: 2.5x at 40 % versus 3.33x at 30 %.

### Final policy

| Parameter | Value |
|---|---|
| `G_min` | 40 % |
| `E_min` | 50 % (cost factor 30 %) |
| input budget | 65,536 docs (one segment) |
| output target | 65,536 docs |
| collections per cycle | 1, sequential |
| native concurrency | 1 |
| priority | nice 10 |
| guards | available RAM < 1 GB or disk < 6 GB: defer |

Measured with this policy on the capped copy (1,800 edits, 3 + 4 segments
merged, ~25 k live docs): **9.75 s wall, 185 % CPU, 1.10 GB peak RSS**. The
earlier 34 s / 2.08 GB / 564 % run was a forced 1 % threshold (ROI ~0.02), not a
policy cycle. The policy cycle is roughly 3x lighter.

Remaining engine work: run one collection per cycle (the current
`optimize_dirty` spawns one thread per dirty collection) and pass native
concurrency 1.
