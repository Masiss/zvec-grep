# E2 embedding reuse/dedup verdict (2026-11-11)

Worktree: `/home/masis/src/worktrees/zvec-grep/e2-content-addressed-20261111`
Commits: `0b1c667` (dedup + reuse), `e93b5db` (sidecar binds stored-vector bytes)
Corpus subset: 421 files / 8,905 fragments (45,903-file tree sampled).
Host: single host; one run per condition; local llama.cpp `embeddinggemma-300m`.

## Arms
- P0: no content dedup, no embedding reuse (baseline).
- E2-A: batch-local content-addressed dedup of identical embedding inputs.
- E2-B: content-addressed vector reuse within a modified file (plus existing same-id reuse).
- E2-C: pass-level cross-file completed-vector cache. Attempted, measured no gain, removed.

## Results (final code, wall / CPU / RSS HWM)
| workload | P0 | E2-A | E2-B | E2-B requests / reused |
|---|---:|---:|---:|---:|
| line_shift | 142.7 s / 546 s / 2141 MB | — | **4.11 s / 8.46 s / 838 MB** | 24 / 317 of 341 |
| line_shift + E2-A | — | — | **3.53 s / 6.77 s / 836 MB** | 13 unique / 317 reused |
| duplicate (two copies, same batch) | 3.90 s / 9.07 s | **2.45 s / 4.00 s** | — | 12 requested → 6 embedded |
| doc_edit | 2.53 s / 4.30 s | — | **2.18 s / 2.97 s** | 2 / 2 (326 same-id + 2 content) |
| local_edit | 2.94 s / 5.38 s | — | **1.97 s / 2.51 s** | 2 / 0 (329 same-id) |
| no-op | 30 ms / 40 ms | — | 31 ms / 40 ms | no embedding pass |

E2-B line_shift: 34.7× wall, 64.6× CPU reduction. Same-id reuse alone was 0/341 for
line_shift, 329/331 for local_edit, 326/330 for doc_edit. Incremental E2-B benefit is
concentrated in identity/range churn (line shifts, renames, doc shifts), not local edits.

## Correctness
- Full `cargo test -p zg-engine -- --test-threads=1`: **752 passed, 0 failed, 24 ignored**
  (plus integration targets 8/1/4/17/8/1/2/11/2/3/2 all pass). `cargo fmt --check` pass;
  clippy no new warnings.
- Readback fix: sidecar `vector_fingerprint` is now hashed from the vector fetched back
  from native storage, not from encoder input. Before this fix, real-model reuse was
  **always 0** because native fetched FP16 bytes differed from the encoder input hash.
  New regression test: `committed_manifest_binds_vector_fingerprint_to_stored_vector`.
- Fresh-vs-reused parity: same 341 fragment IDs; vector search top-10 paths and scores
  identical on reused (`trial-b-line_shift`) and fresh (`parity-fresh`) indexes.
  64/341 stored-vector fingerprints match bitwise; the rest differ from batch-dependent
  FP16 inference, not from reuse (query results/scores identical).

## E2-C
- Natural duplicate embedding inputs in the 421-file subset: 2,769/8,905 (31.1%);
  2,681 cross-file.
- A bounded (20k), pass-local completed-vector cache was implemented and measured.
  Two 22-fragment duplicate files, each pushed as a separate batch: 44 requests / 44
  unique, **0 cache hits** under concurrent scheduling. Removed.
- Conclusion: NO-GO for pass-level cache without in-flight request coalescing (OnceCell
  + wait graph), which was outside the bounded change. E2-A already captures duplicates
  co-located in the same batch.

## Verdict
- E2-A: **GO** (bounded, measured, correctness tests, no regression).
- E2-B: **GO** (large win on line/identity shifts; neutral-to-positive elsewhere).
- E2-C: **NO-GO** this round (evidence of duplicates exists, but completed-cache design
  yielded no cross-batch hits under concurrency; removed).
- No production migration, no global persistent content-addressed store, no resource-policy
  change. Old sidecars without stored-vector fingerprints fail closed and re-embed once.

Artifacts: `receipts/{p0,b,ab}-line_shift.json`, `{p0,a}-duplicate.json`,
`{p0,b}-{doc_edit,local_edit}.json`, `{p0,ab}-noop.json`, `final-tests2.log`,
`VERDICT-E2.md`; queries from harness vquery on `work/trial-b-line_shift` and
`work/parity-fresh`.
