# B1 synthetic rank-view gate — result

**Dataset:** `b1-rank-view-synthetic-v1`; 307 entities × 1 MiB UTF-8 payload, four files, 200 FTS + 200 vector hits, overlap 93, 307 fused candidates, top-K 10. Frozen manifest SHA-256: `e4b7cdd3af59a316b6725d87b130f3d288ab721a0758ea092be0c141d5646628`.

**Binary / SDK:** test binary SHA-256 `1512649297eb3df3c4bdc60fd5fe628e18ffc7096ac99ec711bdc14cb7e1cd7a`; exact loader path and SDK SHA-256 `ca6bbb043a9212400369e782344895772c3beb19641da517af42ed3c50ff0463` (Round21 read-only SDK). Full process ran first, compact second; this order is frozen and not counterbalanced.

## Matched result

| Metric | Full-hit path | Compact rank-view | Difference |
|---|---:|---:|---:|
| `/usr/bin/time -v` max RSS | 1,015,544 KiB | 452,048 KiB | −563,496 KiB (−55.49%) |
| End-of-stage RSS | 1,006,392 KiB | 452,312 KiB | −554,080 KiB |
| End-of-stage PSS | 1,002,818 KiB | 448,734 KiB | −554,084 KiB (−55.25%) |
| End-of-stage swap | 0 KiB | 0 KiB | — |
| Measured load/rank/hydration interval | 1,218.012926 ms | 1,221.409576 ms | +3.396650 ms (+0.279%) |
| `/usr/bin/time -v` wall | 1.26 s | 1.24 s | −0.02 s (order/cache-sensitive) |
| Result SHA-256 | `c35b24a8ddf0c084d076557578d16ad814a9d60634c04b865169e1e8fd35c829` | same | exact match |

Predeclared synthetic gate: max RSS reduction ≥20%; compact interval slowdown ≤10%. **PASS** (55.49% lower max RSS; 0.279% slower interval). This is one matched pair, not a repeatability distribution; full→compact order may favor the second run through OS page-cache warming. PSS is a single end-of-stage reading, not a sampled peak. The fixture is deliberately memory-amplifying and does not model production entity-size distribution or native route retrieval. Therefore this is mechanism evidence only, not a production performance or readiness claim.

Before and after both conditions: all 128 index file hashes were identical to `index-before.sha256`; stable file metadata snapshots (path/type/size/mode/mtime/ctime) were identical. The canonical Ricons/HIS_EMR indexes were not accessed or copied.

The synthetic fixture lived only at `.tmp/b1-rank-view-synthetic-v1` during the pair. It is task-owned and disposable; after verifying and recording all receipts, remove it and retain only hashes, manifest, command, pre/postflight, and raw output receipts.
