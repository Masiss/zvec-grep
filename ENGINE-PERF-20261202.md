# Engine performance record — 2026-12-02

Scope: measurements taken while auditing the upstream merge (`work/upstream-jsonc-safe-20261202`,
HEAD `481721d2`) against `main`. Every number below comes from a recorded command; receipts live in
`.tmp/receipts/K-status-latency-and-index-bottleneck-20261202.md` of the audit worktree
(`/home/masis/src/zvec-grep-upstream-audit-20261201`).

Binaries: branch `.tmp/target-A/debug/zg`; main
`~/.cache/zvec-grep/upstream-measure-20261202/target-main/debug/zg` (built from the `main` worktree,
including its dirty storage overlay). All CLI runs unset the four `ZVEC_GREP_OBSERVABILITY*` /
`ZVEC_PI_OBSERVABILITY` variables.

Host at measurement time: load average 3.0–4.0, `Mem available` 5.7 GB before and 5.9 GB after.
Corpora are copies under `~/.cache/zvec-grep/upstream-measure-20261202/bench`.

## 1. Indexing wall time, main vs merged branch

Cold index per run, same corpus copy, two runs per binary:

| Corpus | files | entities | main run1 / run2 | branch run1 / run2 |
|---|---|---|---|---|
| rust (clap snapshots) | 496 | 6,560 | 24.25 s / 18.11 s | 22.84 s / 20.83 s |
| csharp (HRIS) | 822 | 15,045 | 49.25 s / 49.98 s | 51.16 s / 49.99 s |

No merge regression; all differences are inside run-to-run noise (±10%). An earlier single-run branch
figure of 66 s on the csharp corpus was an outlier and is superseded by the two-run figures above.

## 2. CPU and peak memory (csharp corpus, one cold index each)

`/usr/bin/time -v`:

| Binary | wall | user | sys | %CPU | peak RSS |
|---|---|---|---|---|---|
| main | 48.59 s | 90.86 s | 1.73 s | 190% | 774,876 KB ≈ 757 MB |
| branch `481721d2` | 47.93 s | 90.46 s | 1.54 s | 191% | 774,184 KB ≈ 756 MB |

No CPU or memory regression (<0.5%). ~190% CPU on a 15 GB host means roughly two cores are busy while
embedding dominates: the pipeline is embedding-bound, not machine-bound.

## 3. Stage profile (`Index diagnostics` timings, branch)

Per-file stages are summed across concurrent workers, so their totals can exceed wall time.

| Stage | rust | csharp | share of wall |
|---|---|---|---|
| `index_embedding` | 30.7 s | 77.4 s | dominant (overlapped) |
| `index_commit` | 6.7 s | 19.6 s | 27–30% |
| `index_prepare` | 4.1 s | 10.6 s | 16% |
| `index_optimize` | 3.0 s | 6.0 s | 9–12% (single-threaded tail; fragments 2.4 / 5.0 s) |
| `index_reconcile_manifest_publish` | 1.4 s | 4.4 s | 5–7% |
| `index_reconcile_manifest_readback` | 1.4 s | 4.2 s | 6% |

`main` shows the same profile, so the merge did not introduce a bottleneck.

## 4. Status burst latency — #451

Isolated daemon (`--server run --listen 127.0.0.1:799x`, isolated `HOME`/`ZVEC_GREP_HOME`), 300-file warm
index, whole-burst wall time, three repetitions:

| Concurrent status requests | main (no #451) | branch (#451) |
|---|---|---|
| 1 | 182 / 221 / 226 ms | 206 / 212 / 250 ms |
| 8 | 227 / 271 / 241 ms | 1,457 / 1,654 / 1,640 ms |
| 32 | 675 / 721 / 701 ms | 5,101 / 5,808 / 5,958 ms |

A discarded first attempt used the default port; `zg --server` binds a fixed `127.0.0.1:7999`, which the
operator's daemon already owned, so those numbers measured the wrong process and are not used.
Reading: #451 serialises inspections per workspace — ~10% on the single-request agent path, ~8× on a
32-request burst. Single-flight coalescing per workspace would remove the burst cost without dropping
the serialisation.

## 5. Manual-index liveness under continuous watcher events — #456

Isolated daemon, 380-file workspace, background loop rewriting `mod/a.txt` at a fixed interval, then one
manual `--index` through the daemon with 20 files genuinely modified. Single run per rate.

| Event interval | events/s | exit | wall | result |
|---|---|---|---|---|
| none | — | 0 | 4.25 s | 20 added / 360 unchanged |
| 0.01 s | ~100 | 0 | 3.62 s | 20 modified / 360 unchanged |
| 0.005 s | ~200 | 0 | 4.04 s | 20 modified / 360 unchanged, 60 entities |

Bounded and comparable to the no-load baseline up to ~200 events/s: no starvation observed at these
rates. Limits of the measurement: one workspace, one run per rate, synthetic events, rates above 200/s
not tested. A separate 0.05 s run was lost to daemon lifecycle plumbing (port reuse), not to product
behaviour.

## 6. Optimisation candidates, ranked by measured share

1. `index_embedding` — the dominant term (30.7 s cumulative on rust, 77.4 s on csharp) with ~190% CPU:
   raise `--embedding-concurrency` / batch size. Only lever that changes the dominant term.
2. `index_commit` — 27–30% of wall: `WRITE_BATCH` (1024) and per-file finalize frequency.
3. `index_optimize` — 9–12%, with a single-threaded fragment tail (2.4 s / 5.0 s): parallelise per-model
   fragment maintenance or defer it through the existing `optimize.pending` marker.
4. `index_prepare` — 16%: verify whether the per-file loop is serial, since `--embedding-concurrency`
   only bounds embedding.
5. Status burst — single-flight coalescing (§4).
6. Peak RSS 757 MB for 822 files — model buffers plus native collections; profile before changing.

## 7. Instrumentation gap (what must be added before acting on §6)

`Index diagnostics.timings` records wall time only. Missing: thread CPU time per stage
(`CLOCK_THREAD_CPUTIME_ID`), peak RSS per pass or at stage boundaries, a split of `index_prepare`
(read / decode / chunk / extract) and of `index_commit` (native write / manifest publish / readback).
Without those, stage CPU vs parallelism cannot be separated from wall time, which is what decides
whether the fix is concurrency or fewer writes.
