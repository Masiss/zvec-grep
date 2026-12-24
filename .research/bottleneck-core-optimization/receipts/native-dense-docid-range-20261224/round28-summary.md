# Round28 — matched FTS baseline/candidate for dense doc-ID synthesis

Date: 2026-12-24. This is one adjacent, same-index pair isolating patch 0111 on the FTS route. Both runs use the same release test binary SHA `522749d318c29d84da786533d976de341d923eef84beaf4035be1f07c4440315`, the same two-second `runtime_starvation` query test, cache mode off, stage tracing off, native tracing on, and direct canonical index `/home/masis/itc/Ricons/.zvec-grep`. Both before/after content comparisons passed (746 files / 3,062,476,583 bytes; manifest SHA `6d8a5f2db673139320d4b511041b910119844975cb4f05542f6d71c093bcda22`).

- Baseline: Round25 batched-scalar SDK (pre-0111), stamp `linux-x86_64-e3880058aaa3f70d540398a1b599997c9a3aca46ccb73eac455e3850dd3f409f`, library SHA `88e8534ef556c7ed6e57dd7b556a3303af662cc49c08850d19ea435fb14ad942`.
- Candidate: Round26 dense-docid SDK (0111), stamp `linux-x86_64-ea170c5ce9ce0fff6ae87b4bd8da0371885226e8b33cefcaa52599cbd3a9a6cd`, library SHA `56d6ea125e10fa3c418045d49941cfc30de4e57ba731cf7fc187d9c41bf53bbe`.
- Run order: baseline first, candidate second. The runner hashes the whole index before the query, so the OS file cache is warm; this is not a cold-I/O measurement.

| Metric | 0110 baseline | 0111 candidate |
|---|---:|---:|
| Positive queries / total | 7/7 | 9/9 |
| First-query wall clock / reported search_total | ~310 ms / 257 ms | ~220 ms / 194 ms |
| Warm p50 | 249.122 ms | 189.532 ms |
| p99 | 311.087 ms | 223.363 ms |
| First-result SHA-256 | `280c4f044ede4ff8b7e1fea1c645e8e138d928b998e9e889d32568db0a89d26a` | same |
| Scalar IPC scan opens/query | 15 | 0 |
| Scan batches/query | 1,429 | 0 |
| Dense-ID rows reconstructed/query | 484,922 scanned | 484,922 metadata-synthesized |
| Dense-synthesis metadata events/query | 0 | 8 |
| Total IPC mapped length/call sum | 1.558 GiB/query | 1.453 GiB/query |
| Unscoped IPC mapped length/call sum | 780.10 MiB/query | 671.89 MiB/query |

The baseline scan materialized only 3.700 MiB of global-doc-ID scalar buffers/query, but did so across 1,429 batches and 15 forward-store scans; the full mapped lengths for those scans summed to 780.10 MiB/query. The candidate uses block metadata to synthesize the same 484,922-ID mapping, removes all scans, and reduces total `ipc_open` mapped-length sum by about 108 MiB/query. FTS recall opens stay 19/query. The first-result hash and hit validity match.

Interpretation: this single adjacent pair shows a directional p50 reduction of 23.9% (249.1→189.5 ms) and p99 reduction of 28.2% (311.1→223.4 ms) while removing the measured scan work. Because it is one pair, candidate ran second, the full-index hash prewarms file cache, and sampled RSS/host load are not matched, do not treat it as a qualification or a general speedup claim. It supports the mechanism and justifies keeping 0111; repeat only in a suitable controlled window if broader performance qualification is later authorized.
