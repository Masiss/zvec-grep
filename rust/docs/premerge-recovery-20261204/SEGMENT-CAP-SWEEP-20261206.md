# Segment-cap design correction and sweep (2026-12-06)

**Status:** The implementation is merged into local `main` (`24aea7a4`, `f4b7819a`, `05f97139`; current local HEAD `3fd2ae8c`), but has not been pushed or release-qualified. The sweep itself remains exploratory and was run in the candidate worktree before merge. This report is an addendum; it does not rewrite the frozen earlier bottleneck receipts.

## Finding and design correction

The defect was two independent defaults for a newly created index: GC planning used a 65,536-doc target, while native collection creation left the cap unset and inherited zvec's 10,000,000-doc default. The planner's 65,536 is a design budget, not a value inferred from the Ricons index size.

The merged implementation makes the workspace's persisted `MaintenanceConfig` the source used by both sides. With no cap override, a new index records `segmentMaxDocs=65,536` and `gcBudgetDocs=65,536`; native collection schemas are created with that cap, and the planner uses the saved configuration. When maintenance planning evaluates a configured collection, a native-cap/config mismatch raises `INDEX_INCOMPATIBLE` rather than silently planning against a different value. Tests cover default/config persistence and applying the configured cap to every newly created native collection.

**Legacy behavior is intentionally non-migrating:** an old workspace without `maintenanceConfig` continues to use each existing native collection's recorded cap. This avoids silently rewriting an index. Existing oversized native segments cannot be split by the current compaction operation; applying a new cap to them still requires an explicit rebuild. The change fixes the default mismatch for new/configured generations; it does not retroactively resize old collections.

## Frozen sweep and method

- Corpus: `ws2` snapshot, 4,418 files indexed and 64,506 entities; 7,999 source files / 53,188,151 source bytes in the source manifest. This is **not** the 4.9-GB Ricons corpus.
- Same frozen source copy and deterministic 1,800-file patch in every arm (1 file added, 1,799 modified on the measured update); ten fixed FTS/vector queries, 20 measured calls per query per route/checkpoint plus five warmups. No relevance judgments were available.
- Caps: 16,384; 32,768; **65,536 default with `ZG_SEGMENT_MAX_DOCS` unset**; 131,072. For the incremental pass, cap-related environment variables were unset in every arm to verify that the manifest/native schema, not the process environment, governed later writes.
- Execution was sequential and in ascending-cap order, one run per condition. Host CPU/I/O pressure varied; the captured host snapshots and process metrics are part of the receipts.
- In each arm the normal incremental indexing pass itself selected and completed one `compact` action; the post-pass maintenance marker was absent. No synthetic extra `maintain()` call was made. The query checkpoint is after this integrated update/compact pass.
- The CLI does not report compact-only duration. “Update + compact” below is the whole incremental process/CLI duration, not GC-only time.

## Results

MB below is decimal. Initial/final sizes are `logical_bytes`; the raw snapshots also contain allocated bytes and collection-level details. Segment counts are `fragments/entities`.

| Cap | Initial fragments/entities | Full index logical MB | Rebuild wall s | Update + one compact CLI s | Compact candidate physical/live docs; garbage; efficiency | Post-update logical MB |
|---:|---:|---:|---:|---:|---|---:|
| 16,384 | 5 / 4 | 391.4 | 84.8 | 41.3 | 16,384 / 6,711; 59.0%; 1.44 | 522.4 |
| 32,768 | 3 / 2 | 386.2 | 106.9 | 29.5 | 32,768 / 14,399; 56.1%; 1.28 | 504.8 |
| 65,536 | 2 / 1 | 383.4 | 91.7 | **22.8** | 65,536 / 36,786; 43.9%; 0.78 | **494.7** |
| 131,072 | 1 / 1 | 397.8 | 48.5 | 40.6 | 8,836 / 2,619; 70.4%; 2.37 | 541.6 |

The one-run baseline/post-update query p50s (ms) were:

| Cap | FTS baseline → after update/compact | Vector baseline → after update/compact |
|---:|---:|---:|
| 16,384 | 234.2 → 251.5 | 238.3 → 360.4 |
| 32,768 | 222.9 → 257.2 | 229.2 → 259.8 |
| 65,536 | **143.7 → 162.1** | **155.3 → 182.5** |
| 131,072 | 199.9 → 217.6 | 190.0 → 220.8 |

These query numbers are exploratory, not a cap ranking: they are single runs in a shared host with changing load/I/O pressure and fixed execution order. Post-update queries also include a changed corpus. No recall/precision comparison was run. The 131,072 cap exceeds the total entity count (64,506), so that arm does not exercise an entity segment reaching its cap; it primarily changes fragment fan-out.

## Interpretation

The default-path correctness check passed: with `ZG_SEGMENT_MAX_DOCS` unset, the newly rebuilt 65,536 arm persisted both cap and GC budget as 65,536, and the later incremental invocation—with the variable still unset—used that generation and completed one compact action without leaving debt. The split-default defect is now corrected on local `main` for new/configured indexes.

On this `ws2` workload, smaller caps created more segments. The 65,536 arm had the smallest post-update logical index and shortest measured update+compact pass; 131,072 did not improve the one-run query p50 and had the largest post-update index/update duration. This supports keeping the existing 65,536 design budget as the working default rather than increasing it, but **does not establish a production optimum**. The non-monotonic rebuild/query timings, single observations, small corpus, and absence of relevance judgments preclude a stronger conclusion.

A large-corpus Ricons A/B, randomized/repeated runs, relevance validation, and compact-only timing would be needed before promoting a cap-performance claim. The historic 20k ws2 result and 65k Ricons receipt are context only; they are not treated as directly comparable rows in this sweep.

## Verification and qualification

- Candidate cap-sweep validation: `cargo test --manifest-path rust/Cargo.toml -p zg-engine --lib --features gc-cap-sweep -- --test-threads=1`: **798 passed, 0 failed, 28 ignored**; formatting and `git diff --check` passed.
- Latest local `main` validation after trust-fast-path hardening: full `zg-engine --lib -- --test-threads=1`: **820 passed, 0 failed, 28 ignored**; all 12 integration targets passed serially (**61 passed**). The storage-store group also passed with default parallelism (**65 passed, 0 failed, 6 ignored**). See `/home/masis/.cache/zvec-grep/verify-trust-20261206/receipts/zg-engine-lib-serial-final.log` and `zg-engine-integration-serial.log`.
- Release CLI candidate built and executed on this host. Native SDK verification is **not release qualification**: the available host SDK is tied to GLIBC 2.44, whereas the release target requires GLIBC 2.31. Code is merged only to local `main`; it has not been pushed or deployed.

## Evidence and provenance

The frozen corpus and raw artifacts remain outside the repository at:

`/home/masis/.cache/zvec-grep/segment-cap-config-sweep-20261206/`

Evidence gap: the cap-16,384 initial `full-index.json` snapshot was not preserved; its initial byte and segment counts are present in that arm's hashed `summary.json` only. Treat those specific initial counts as summary-level evidence, not an independently re-readable raw snapshot. The other arms have preserved `full-index.json` files.

Key files: `dataset-v1/dataset-manifest.json`, `dataset-v1-ERRATA-001.json`, `run-plan.json`, `run-plan-amendment-001.json`, `runs/cap-{16384,32768,65536,131072}/summary.json`, `receipts/cap-{16384,32768,65536,131072}-raw.sha256`, `receipts/zg-engine-full-unit-suite.log`, and `receipts/native-sdk-qualification-check.txt`. The v1 corpus/query hashes and all raw per-arm logs/results are preserved there. `dataset-v1-ERRATA-001.json` clarifies that the historical 20k result was already known from the user's supplied context; no result from this v1 sweep was inspected before its corpus/query freeze, and the query list is defined in the generator rather than learned from retrieval outputs.

This addendum does not replace the existing GC design, D3 evidence, or prior Ricons receipts.

- Candidate worktree `/home/masis/src/zvec-grep-cap-sweep-20261206` was removed after the merge; only the main worktree remains.
- Implementation commits on local `main`: `24aea7a4`, `f4b7819a`, and `05f97139`. Current local `main` is `3fd2ae8c`, nine commits ahead of `origin/main` (`c6dd8137`); no push was made.
