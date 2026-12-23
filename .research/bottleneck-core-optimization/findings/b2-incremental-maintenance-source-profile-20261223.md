# B2 incremental-maintenance source reprofile (2026-12-23)

## Scope and blocker

The B1 synthetic rank-view checkpoint is `3fd59514`. Its fixed-order synthetic pair reduced max RSS 55.49% but had +0.279% stage time; it cannot identify the remaining production query bottleneck. A current-candidate canonical Ricons E2E check was blocked before launch: `MemAvailable=2.3 GiB`, below the campaign's 4 GiB low-headroom floor, and the current candidate needs a current-source release `runtime_starvation` test binary. Reusing the pre-candidate binary would not verify this implementation. The frozen manifest hash was checked; no canonical query or index-content scan/copy occurred. See `receipts/canonical-e2e-attempt-20261223/`.

No current-candidate query reprofile is available. Historical trace-only first call showed 2.695 s recall + 1.782 s load-results for 307 loaded/10 returned, but it was under memory/swap pressure and is not a baseline. B1 synthetic timing does not prove an E2E speedup or locate the current dominant query stage.

## Current update/maintenance path

- Fresh-build ingestion enters `IndexStore::bulk_ingest_files` (`storage/store/write.rs`) and coalesces prepared entity/fragment documents across file inputs into native write windows. Current constants are 1,024 native rows or an estimated 32 MiB, whichever first. Rust-window flushes are not native segment boundaries.
- Existing-file replacement compares common stable entity IDs and retains equal entities; it prepares changed entities and stale IDs separately (`storage/store/validate.rs`). The file-reconcile path can reuse vectors by model and embedding-input fingerprint (`pipelines/indexing/prepare/reuse.rs`). Thus the historical 401-row mutation count is workload/identity-specific; do not assume every existing-file update rewrites every entity on current code.
- The maintenance planner uses default `min_garbage=0.40`, `min_efficiency=0.50` (`storage/store/maintenance.rs`). A native segment with 512 physical and 111 live rows has garbage 0.783 and efficiency about 2.77, so it is eligible for evacuation. Evacuation must rewrite the 111 live rows to preserve them before reclaiming stale rows.
- `IndexStore::finish` calls native `maintenance_plan`, selects a prioritized action, and invokes `optimize_segments` (`storage/store/finalize.rs`). A native `zg_zvec_fp16::seal` primitive is already used by the store's `Seal` action; this is materially different from merely flushing Rust windows.

## Evidence and interpretation

Prior Round9 synthetic evidence (candidate-H17, one-run observations) recorded a 4-file/512-entity initial bulk build followed by a one-token edit in a 401-entity file. The mixed segment changed from 512 physical to 111 live (g=0.783), with 498.8 ms `index_optimize`, 409.0 ms fragment optimization, and 767.1 ms update wall. A prior opt-in Rust file-local window-flush candidate did **not** create native segment boundaries; it still compacted the mixed segment and had slower update (817.6 vs 767.1 ms). That candidate is NO-GO and must not be repeated.

## Next independent hypothesis (not yet implemented or measured)

Test an opt-in **native per-file seal** at fresh-build file boundaries, then update the large file. Hypothesis: if native seals actually isolate files, the old segment for the changed file may become fully dead and be dropped rather than evacuating live rows belonging to other files. Risks: extra initial-build/seal cost, more segments and query work, and native may still coalesce or otherwise fail to provide file locality. This is the only candidate suggested by the present B2 source reprofile; it is not accepted.

Required evidence before any keep decision: same frozen synthetic corpus for baseline and candidate; exact SDK/test identity; native segment plans after build and update; GC action/rows moved; initial-build, update, maintenance and representative query costs; exact FTS/result parity for changed and unchanged files. Never trade a local update win for unbounded segment/query growth. Predeclare comparison thresholds from a fresh matched baseline variance; do not raise GC thresholds or defer cleanup to manufacture a win. The previous Rust-flush NO-GO already consumed one locality experiment, so this must be the final bounded locality candidate unless it identifies a genuinely different mechanism.

## Current disposition

B2 source reprofile identifies segment composition as a plausible incremental maintenance cost amplifier, but current measurement is blocked by low memory headroom (2.3 GiB) and no current-source release probe binary. No new index was created and no B2 source code was changed. Current campaign is PARTIAL; do not claim a measured B2 improvement. Resume only with a fresh safe resource window and the explicit native-seal experiment plan.
