# Receipt 0145 — forced-finalize flush and build-index no-op audit

**Disposition: no patch; follow-up closed.** This is a source audit plus re-aggregation of existing profiles, not a new benchmark. The clean 0122 end-to-end qualification remains pending; no watcher or PSI gate is active.

## Question

Forced `IndexStore::finalize_writes` flushes dirty collections, then calls native seal, then calls native build-index on the same collections. Is the later build-index call repeating meaningful work, and does the native writer dump repeat the earlier persistence flush?

## Evidence

`source-audit.md` records the call chain. Rust forced maintenance does an explicit flush before sealing. Native `SegmentImpl::flush_impl` returns before component I/O when both `has_unflushed_changes_` and WAL records are absent. The later writer `dump_forward()` calls that same flush helper, so after a successful explicit flush it is an early-out; it does not repeat the IDMap/indexer flush work. Skipping the preflush would move that required persistence into the writer dump, rather than eliminate it, and would change failure/durability boundaries.

The forced seal and build-index stage durations were extracted from the ten existing large 4,300-file arms in receipts 0135–0137 (five baseline/candidate pairs, not pooled as a causal estimate):

| Stage | Range | Median |
|---|---:|---:|
| `index_forced_seal_fragments` | 1,110,808–1,530,359 μs | 1,319,224 μs |
| `index_forced_build_fragment_indexes` | 49–153 μs | 53 μs |
| `index_forced_seal_scalars` | 219,500–328,995 μs | 254,734 μs |
| `index_forced_build_scalar_indexes` | 117–338 μs | 139 μs |

The second build-index pass is therefore at most 0.338 ms in these runs; it is not a material target beside seal/index completion. Existing 0130 native timeline spans show required `seal_indexes` work (8 spans, 1.627 s aggregate), including FTS seal (1.116 s) and scalar seal (0.502 s). The 99 `segment_flush_stage` spans record component flush work; event totals are aggregate spans over objects/threads and are not additive to the Rust wall-stage values.

## Decision

Do not combine or remove the seal/build calls based on this evidence: the measured build pass is already negligible, and changing lifecycle/failure ordering has no demonstrated ROI. Do not remove the preflush: successful seal's dump reaches the same flush helper, so the flush is moved, not eliminated. Continue to preserve durability and error semantics. No code was changed by this audit.

## Reproduction

`python3 analyze-0145.py` regenerates `stage-summary.json` from the preserved 0130 native profile and 0135–0137 operation JSON files. It launches no workload. `SHA256SUMS` covers the receipt files.
