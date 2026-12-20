# ADR 0010: Flat default vector index with HNSW compatibility

- Status: Accepted (2026-12-20 owner decision)
- Scope: new vector collection creation, existing HNSW readability, Flat qualification follow-up

## Context

The performance research session compared Flat and HNSW on the matched 13,911-file /
287,823-entity workspace. HNSW indexing was dominated by bulk graph work (H7 T0: HNSW
stages ~78.7% of process CPU; `bulk_l0_prune` alone ~61% of HNSW CPU). Matched Flat
indexing used substantially less CPU and persisted space, while peak RSS was comparable;
matched query runs also showed Flat competitive or better on p50 latency, system CPU,
page faults, and RSS. HNSW-specific optimization remains available, but Flat avoids the
dominant graph-construction work for the normal path.

Residual Flat qualification (larger-cardinality crossover, memory lifecycle after
finalize/close/repeated incremental updates, and recovery/incremental edge cases) remains
open and will continue in a new session. Existing workspaces already persist HNSW
collections and must remain readable.

## Decision

- New vector fragment collections default to Flat (`IndexParams::flat(metric)`).
- Keep HNSW implementation, native patches, and optional backend support; do not delete
  HNSW code or research.
- Existing HNSW collections retain their persisted schema and remain readable/queryable;
  do not automatically migrate or rebuild existing indexes.
- Preserve persisted-format and storage contracts; this decision changes only the default
  chosen when creating a new vector collection.
- Continue Flat scalability/crossover, memory lifecycle, and recovery qualification as
  follow-up research before any further default/format change.

## Alternatives considered

- Keep HNSW as default: rejected by owner after matched evidence; HNSW graph construction
  dominates indexing CPU while Flat is competitive on query and resource footprint.
- Automatically migrate or rebuild existing HNSW indexes: rejected; unnecessary risk to
  published generations and persisted compatibility. Existing indexes stay usable as-is.
- Remove HNSW support: rejected; HNSW remains a supported optional backend and research
  baseline.

## Consequences / verification

- `fragments_schema` creates new fragment collections with `IndexParams::flat`.
- Regression test asserts the default schema vector field is Flat.
- Existing HNSW index compatibility is verified by opening/querying an existing HNSW
  workspace without rebuild; serial storage/engine suites cover collection open/write/
  query/recovery paths with the new default.
- Detailed session evidence and residual qualification live in
  [`../performance-research-handoff-20261220.md`](../performance-research-handoff-20261220.md).
