# Round22 — multi-workspace read-cache retention and sweep cost

## Status

**Baseline and 100-ms candidate measured; 100 ms is NO-GO for the default. No source change retained.** This was a synthetic lock/cache maintenance probe, not an end-to-end query benchmark. No canonical workspace was opened.

## Paired synthetic protocol

The probe created eight tiny one-document FTS `IndexStore` fixtures, opened each once in one `ReadSessionCache` using production code, released all query/workspace leases, and sampled a 3-s idle window. Fixture roots were directed to worktree-local `.tmp/fixtures/round22-cache-reaper/` and removed after each run. The baseline was the checked-in 50-ms interval; the candidate changed only the reaper interval to 100 ms.

| Metric | 50 ms baseline | 100 ms candidate |
|---|---:|---:|
| Window | 3.007455 s | 3.008333 s |
| `statx` in `.zvec-grep/` | 912 | 464 |
| `openat` of `locks/home` | 456 | 232 |
| `flock` | 456 | 232 |
| Active-to-closed PSS difference | 430,536 KiB | 431,684 KiB |
| Active-to-closed FD difference | 104 | 104 |

The candidate cut these maintenance calls by about 49.1%, with no material memory/FD change. The PSS differences are observed only for eight tiny synthetic fixtures (about 52.6 MiB and 13 FDs per session in the baseline); do not extrapolate them to real indexes or use them alone to choose a capacity cap.

Five synthetic external-writer handoffs per variant held `locks/home` exclusively and then waited for exclusive `locks/read-cache`. Baseline waits were 3.72, 39.09, 20.01, 33.76, 35.71 ms (median 33.76 ms, range 3.72–39.09); candidate waits were 79.51, 86.74, 87.75, 66.12, 73.11 ms (median 79.51 ms, range 66.12–87.75). With only five samples this is not a tail-latency estimate, but the observed median increased by 45.75 ms. No end-to-end query-latency benefit was measured.

Candidate correctness: the research probe passed; the focused `workspace::read_session::tests::` module passed 19 tests with 2 ignored. The candidate Rust test binary built successfully after a transient first attempt timed out at 180 s. A later single bounded retry, after host resources recovered (MemAvailable 7.57 GiB, I/O PSI some avg60 0.30), completed in 2m35s, max RSS 2,117,216 KiB, no swap, exit 0. Raw attempts and host receipts are under `receipts/round22-cache-reaper-sweep/`.

## Disposition

Reject 100 ms as the default: the roughly half-rate idle probing was bought with a material observed regression in the cross-process writer drain wait, and no query-side/end-to-end savings were established to justify it. Keep the existing 50-ms interval. Do not tune an intermediate interval without a representative multi-workspace workload and an explicit writer-latency budget; do not add a global capacity limit without representative workspace-size data and memory/query/write constraints.

The first wrong-manifest invocation ran zero tests and the first test process used default `/tmp` fixture roots. Those attempts are preserved as failures, excluded from results, and cleaned. All reported measurements used worktree-local fixture roots. Both temporary source/test edits were restored byte-for-byte; SHA-256s are in `receipts/round22-cache-reaper-sweep/restored-source.sha256`. No fixture remains.

## Receipt map

Raw outputs, strace, build, correctness, and host snapshots: `receipts/round22-cache-reaper-sweep/`. Round21's HNSW dirty-close guard is a separate synthetic-only research candidate, checkpointed by local commit `aa292ae3`; it is not in `native/patches/`.
