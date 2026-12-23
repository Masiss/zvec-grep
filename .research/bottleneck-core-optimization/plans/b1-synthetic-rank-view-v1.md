# B1 synthetic rank-view gate — dataset v1

**Status:** frozen pre-measurement specification; no probe result has been collected.
**Dataset ID:** `b1-rank-view-synthetic-v1`
**Implementation:** ignored unit probe `rank_view_memory_probe` in `crates/zg-engine/src/pipelines/indexed_search/pipeline/tests/rank_view_probe.rs`.

## Frozen fixture

- 307 canonical entities, each with exactly 1 MiB of UTF-8 content; four source files.
- One fragment per entity; synthetic vector dimension 3.
- 200 FTS-route hits and 200 vector-route hits, with 93 overlapping entity IDs and 307 unique fused candidates.
- Rank limit 10. Full and compact conditions use the same read-only fixture, candidate IDs, routes, ranking policy, SDK, and process environment.
- No source files are created. Each synthetic `FileSnapshot` carries a deterministic non-empty hash marker (derived from dataset version, relative path, entity count, and payload size) to satisfy the storage invariant; it is not represented as a hash of real source bytes.
- No canonical index/data is copied or read by this probe. The fixture is disposable and created under `.tmp/b1-rank-view-synthetic-v1`.
- The 1 MiB row size is an intentionally memory-amplifying stress condition, not a claim about production entity-size distribution. Any pass is mechanism evidence only; production benefit remains unqualified.

The probe writes `manifest.json` with these parameters and all entity/fragment/file IDs before either result condition runs. Record its SHA-256 and the fixture index file hashes before measurement. Do not edit this v1 after looking at results; a generator defect requires a separately versioned erratum.

## Matched conditions and evidence

1. Run `full` then `compact` once each in separate fresh test processes against the same index, with the exact pinned Round21 SDK (`libzvec_c_api.so` SHA-256 `ca6bbb043a9212400369e782344895772c3beb19641da517af42ed3c50ff0463`).
2. Capture `/usr/bin/time -v` wall time and maximum RSS for each process, plus the probe's affected-path elapsed time and result SHA-256.
3. Verify result hashes match and the index content hashes/metadata remain unchanged. Preserve raw outputs, resource snapshots, and test binary/library identities under the versioned receipt directory.
4. Gate: compact process maximum RSS at least 20% below full, and compact affected-path elapsed time no more than 10% slower. One matched pair is directional evidence only; the fixed full-then-compact order is not counterbalanced and may favor the second run through page-cache warming. Report that uncertainty and any shared-host activity; do not infer p50/p95. No throughput or production-memory claim follows from a synthetic pass.

The full path materializes and ranks all 307 entities. The compact path fully validates them in batches of at most 32, retains rank/ownership data, and reloads only the top 10 for final hits. This probe does not benchmark native route retrieval.

## Resource guard

Expected fixture payload is 307 MiB, plus native table/index and test-process overhead (estimated artifact envelope: under 1 GiB; no model download). Before preparation and each measured process, abort/defer if `MemAvailable < 4 GiB`, free disk on `/home < 20 GiB`, memory PSI `full avg10 >= 0.5%`, or I/O PSI `full avg10 >= 0.5%`. The single process is run serially; do not overlap with another heavy task.
