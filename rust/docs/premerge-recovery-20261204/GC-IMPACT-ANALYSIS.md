# GC blockers: blast-radius analysis (2026-12-05)

Scope: what each must-fix item from `GC-DESIGN-REVIEW.md` touches, whether it
changes the on-disk format, what it can break downstream, and how to contain it.
No code was changed for this analysis.

Classification: **F** = on-disk format, **N** = native execution/API, **E** =
engine policy, **D** = documentation/parameter only.

## 1. Per-blocker impact

| Blocker | Class | Change surface | Format? | Downstream | Risk | Containment |
|---|---|---|---|---|---|---|
| M1 no split primitive | N (planner, **partial**) | partition the selected set into k disjoint groups, one `CompactTask` per group. **A single segment larger than the target cannot be split** (CompactTask is N inputs -> 1 output); the legacy base needs a rebuild or a multi-output task. | **no** | native planner, engine optimize call, tests | low-medium | env flag; groups are only split across multiple inputs |
| M2 `S_max` 256 vs 128 | D | one constant per collection | no | doc only | none | decide once |
| M3 rollback guard | **E, not F** | engine manifest already has `version` + `deny_unknown_fields` (`storage/manifest.rs:27,29`); add a GC layout version or a sidecar with its own version | **no native change** | engine open/write, daemon, old binaries | medium | old binary fails closed instead of silently merging; sidecar recomputed on mismatch |
| M4 no seal at byte cap | N (additive) | expose a seal-only call around the existing `switch_to_new_segment_for_writing`; engine calls it at the cap | **no** | native API, engine write path, WAL | medium | new API only; old binary never calls it |
| M5 SIGABRT under load | E (scheduling) | engine-wide maintenance RW lock for **iterators only**; writes are allowed (native phase 2 is explicitly "readers and writers proceed freely"); retry/backoff | no | engine store, files list paths, daemon | medium | native check stays; iterators wait; persistent rejection defers |
| M6 DROP needs a scan | N (small) | planner drops a segment when `doc_count(filter) == 0`; needs a native retire path (or a drop task) | no | planner, version commit | low | start with a no-copy retire task; fall back to merge |

Two corrections to the review's severity:

- **M1 does not need a new native primitive.** `execute_compact_task` and the
  version commit already loop over an arbitrary number of `CompactTask`s
  (`collection.cc:1053-1118`). Splitting = partitioning the input set into
  groups whose live docs fit the target and emitting one task per group. That
  is a planner change, not a format or task-type change. The only requirement
  is disjoint inputs, which the planner controls.
- **M3 can avoid the native codec entirely.** The engine's own manifest has a
  version field and `deny_unknown_fields`, so it already fails closed on an
  unknown field (`manifest.rs:27,29,84`). Put the GC layout version there, or in
  an engine-owned sidecar outside the native collection dirs. The native
  `manifest_codec.cc` is then untouched, and the rollout does not depend on a
  native version negotiation.

## 2. What each stage touches

| Component | M1 | M2 | M3 | M4 | M5 | M6 |
|---|---|---|---|---|---|---|
| native `build_compact_task` | yes | — | — | — | — | yes |
| native collection API | — | — | — | yes (seal) | — | small (retire) |
| engine `store/mod.rs` | yes (call shape) | — | yes | yes | yes | yes |
| engine manifest | — | — | yes | — | — | — |
| daemon scheduler | — | — | — | yes | yes | — |
| CLI / MCP surface | — | — | — | — | — | — |
| read sessions / cache | — | — | — | — | yes | — |
| on-disk segment format | **no** | no | no | no | no | no |
| schema / embeddings | no | no | no | no | no | no |

## 3. What stays untouched (the important part)

- Segment file format, document ids, delete-store format, manifest codec.
- Schema, embeddings, collection names, query semantics.
- Existing indexes remain readable by the old binary: multiple segments are
  already valid, so a split index is not a new format. An old binary may run
  its own full optimize and merge the small segments back — it **undoes the
  layout**, it does not corrupt data. That is a performance regression, not a
  compatibility break.
- The only new persistent state is GC bookkeeping (ages, rewrite counts,
  layout version), which is engine-owned and recomputable.

## 4. Risk concentration

- **M5 is the only true operational risk.** The engine's own suite records that
  overlapping iterator/write with optimize can SIGABRT
  (`store/tests.rs:2886`). A GC lane that fires under load without an exclusion
  window is unsafe. Fix is engine-level (RW lock + backoff) and must land
  before any scheduling change.
- **M4 is the second.** Sealing under the write lock changes the WAL/segment
  lifecycle; it needs the same crash tests as the existing seal path.
- M1/M3/M6 are contained: planner, manifest version, and a no-copy retire.
- M2 is a one-line decision.

## 5. Staged rollout

| Stage | Content | Flag | Rollback |
|---|---|---|---|
| 0 | M2 constant, doc corrections | none | revert doc |
| 1 | M3 engine-side layout version + sidecar; M5 RW lock + backoff | `ZG_GC_LAYOUT` | remove flag; sidecar ignored |
| 2 | M1 split planner (k tasks), M6 no-copy retire | `ZG_GC_SPLIT` | k=1, drop=merge |
| 3 | M4 seal-only API + engine seal at cap | `ZG_GC_SEAL` | never call the new API |
| 4 | epoch/`ArcSwap` publication (Rust lessons) | `ZG_GC_EPOCH` | old publish path |

Every stage keeps the previous behaviour behind a flag and leaves the on-disk
format unchanged, so rollback is "stop using the feature", not "restore a
backup".

## 6. Test matrix before enabling by default

- Old binary opens a new-layout index: must read; write must not corrupt (it may
  merge, which is acceptable and documented).
- New binary opens an old index: sidecar missing → recompute; no forced rebuild.
- Crash (SIGKILL) during split/seal/DROP: manifest and segments consistent;
  no orphan output served.
- Concurrent list/scan + GC: no SIGABRT, no failed pass; GC waits or backs off.
- Split correctness: N inputs → k outputs, no duplicated or missing rows;
  live-doc count preserved.
- Per-collection: fragments/entities (vector+FTS) and files/directories
  (scalar) exercised separately.
