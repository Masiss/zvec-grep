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

### 3.1 Regions

- Hard maximum segment size `S_max` (target 256 MB, ≈ 64k docs at the measured
  4 KB/doc). Every persisted segment ≤ `S_max`; a merge that would exceed it is
  split into multiple outputs.
- The legacy monolithic base (4.6 GB) is split **once** by a rebuild; after that
  the invariant holds.
- The writing segment is capped so it seals at `S_max` too (set
  `max_doc_count_per_segment` accordingly).

### 3.2 Per-segment state

For each segment: `physical_bytes`, `live_bytes` (via the delete filter),
`garbage = physical - live`, `g = garbage / physical`, `birth_cycle`, `tier`.
Cheap to compute; already available internally (`doc_count()` vs
`doc_count(filter)`).

### 3.3 Two collection modes

**Young (tiered, fan-out control).** Segments below `S_young` (e.g. 32 MB) or
younger than `Y` cycles are merged when a tier holds more than `T` segments
(`T = 4`, `max_merge_at_once = 4`). Purpose: keep the segment count and read
amplification bounded, cheaply.

**Old (garbage-first, mixed).** Each cycle, rank old segments by ROI
`g / (1 - g)` (reclaim per byte copied) and evacuate those with `g ≥ G_min`
(default 0.3) until the byte budget is spent. G1's "garbage first" rule, applied
to segments.

### 3.4 Never over-merge (the WA guard)

A merge is admitted only if one of:

- output bytes ≥ `1.5 ×` the largest input segment (geometric growth; prevents
  re-merging similar-sized segments), or
- the merge is a tier merge needed to hold the segment count ≤ `N_max`, or
- space pressure (free disk < 10 %) overrides, with `G_min` lowered to 0.15.

Without this rule the published Lucene simulation shows 94× write amplification
from cascading merges.

### 3.5 Budget and scheduling

- Per cycle: `B = 512 MB` of merged input (or a 60 s wall budget, whichever
  first). A cycle is one bounded unit of work; there is no unbounded merge.
- Runs when the workspace is idle (no queued index/query job), driven by the
  daemon; one GC at a time globally.
- Publish per output segment via the existing tmp-dir + manifest swap. With
  `S_max = 256 MB`, the exclusive publish window shrinks from the measured
  9–14 s (4.6 GB) to roughly 1 s.
- No write-path optimize at all: incremental passes only flush.

### 3.6 No full merge, ever

Major compaction (rewrite everything) is reserved for schema/model change and
explicit rebuild. The steady state never rewrites a clean segment.

## 4. Bounds (why it does not degrade)

Let `g` be the garbage ratio at which a segment is collected (0.3), `S_max` the
segment cap, `N_max` the fan-out bound (24), `B` the cycle budget.

- **Work per cycle** ≤ `B` (512 MB), independent of index size.
- **Write amplification**: each collected segment copies `1 - g` of its bytes to
  reclaim `g`; `WA_reclaim = (1 - g) / g ≤ 2.3` at `g = 0.3`. Tier merges add
  `O(log_T N)` rewrites for young data. Combined target: **≤ 4×** steady state,
  versus `O(index/delta)` today (≈ 370× on medium, ≈ 1000× on Ricons).
- **Space amplification**: dead bytes ≤ `g` plus one in-flight output, so
  `SA ≤ 1 / (1 - g) + S_max / index ≈ 1.45` at `g = 0.3`.
- **Read amplification**: `N ≤ N_max` segments (24), versus unbounded today.
- **Publish pause**: proportional to `S_max`, not to the collection.

No term above grows with the number of edits or with index size, which is the
property the current full-merge design lacks.

## 5. Failure modes and guards

| Risk | Guard |
|---|---|
| Cascading merges (Lucene 94× case) | 1.5× output rule + floor size + tier cap |
| A hot file keeps dirtying one segment | per-segment `g` threshold; collect only when ROI pays |
| Garbage concentrated in one huge legacy segment | one-time split into `S_max` segments |
| GC starves under continuous writes | budget per cycle; GC is a low-priority lane; debt marker records backlog |
| Publish stalls queries | small `S_max`; publish per output; measure the boundary window |
| Disk fills before GC | space-pressure mode at 10 % free (lower `G_min`, largest reclaim first) |
| Metrics absent | expose `N`, `Σphysical`, `Σlive`, `g` histogram, WA per cycle, publish ms |

## 6. Migration

1. Rebuild once with `max_doc_count_per_segment` set for `S_max` (one full
   rewrite, planned window). Legacy indexes can also be split by a full
   reindex.
2. Enable flush-only writes and the daemon GC lane.
3. Keep `optimize` only behind an explicit `--rebuild`/major-compaction path.
4. Rollback: the old binary sees no marker change it cannot ignore; it would
   simply run a full optimize once.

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
