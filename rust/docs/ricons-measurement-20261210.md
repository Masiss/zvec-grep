# Ricons: post-refactor performance and resource assessment

**Date:** 2026-12-10 · **HEAD:** `669229b0` · **Receipt:**
`~/.cache/zvec-grep/ricons-measurement-20261210/measurement-receipt.json`

Workload: `/home/masis/itc/Ricons`, 26,170 files, 1,140,020 entities, 4.8 GiB of
source. Command: `zg --index … --mode direct --rebuild --embedding
local/potion-code-16m-v2 --device cpu --embedding-concurrency 2`, release build,
SDK `e3240ae4…`.

> **Status update 2026-12-11:** superseded in part by later measurements — FTS tokenizer is now `code` (not jieba) and the extraction walk threads frame context (ancestor climbs eliminated). Current Ricons e2e: pass 360s, ast_walk 38s, commit 148s, entities unchanged. See `investigation-20261210-embedding-parser-fts-scalar-commit.md` sections 13-15 and `refactor-checkpoint-20261209-night.md` sections 11-12. Numbers below are the Dec-10 receipt record.

## Why there are four runs

The first run of the current binary was 28% slower than the committed 2026-12-09
receipt (671 s vs 522 s), which looked like a refactor regression. It is not: the
**pre-refactor binary at `20de9603`, built and run today on the same host, takes
622.6 s** for the same input. The host drifts by at least 20% on this workload,
and one run per configuration cannot separate a 5% change from that drift.

## Measurements

| run | wall | user CPU | peak RSS | native commits | RssAnon at pass end | after trim |
|---|---|---|---|---|---|---|
| pre-refactor `20de9603` | 622.6 s | 1694.0 s | 4874 MiB | 2042 | 2953 MiB | – |
| HEAD, no trim | 671.2 s | 1781.4 s | 4423 MiB | 2958 | 2648 MiB | – |
| HEAD + heap trim | 657.5 s | 1788.5 s | 4859 MiB | 2989 | 2967 MiB | **334 MiB** |
| HEAD + trim + flush reason | 755.9 s | 1890.9 s | 4463 MiB | 2975 | 2680 MiB | **274 MiB** |

Output is identical in every run: 26,170 files added, 1,140,020 entities, one
optimize pass, same index format version.

## What the numbers do and do not support

- **Attributable:** the heap trim. 2,967 MiB → 334 MiB in 0.1 s, reproduced as
  2,680 MiB → 274 MiB. The allocator reported 21 MiB live against 2,825 MiB free
  at the same moment, so the retained memory was not live data.
- **Attributable:** user CPU is 5.1% higher than pre-refactor (1781 s vs 1694 s)
  on identical output. Within one configuration the CPU total is far steadier
  than wall clock, so this is the one timing delta worth naming.
- **Not attributable:** wall clock. The same pre-refactor binary measures 522.4 s
  (2026-12-09) and 622.6 s (today); the 755.9 s run additionally performed 65 s
  of `index_optimize` that the others did not.
- **Not attributable:** peak RSS. It spans 4423–4874 MiB across runs, wider than
  any difference between the binaries.
- **Not attributable:** native commit count. It moves 2042 ↔ 2975 for identical
  input while files per full batch stays 16.7–17.0, so it is a scheduling
  outcome. The flush reasons now recorded in the profile show 628 of the ~2975
  flushes come from the queued-commit byte bound added by this refactor; the rest
  are the pre-existing row bound. Aggregate commit time is 379–489 s.

## Comparison with 2026-12-09

| | 2026-12-09 | 2026-12-10 |
|---|---|---|
| pre-refactor binary, wall | 522.4 s | 622.6 s |
| pre-refactor binary, ingest | 460 s | 562 s |

The 20% gap between two runs of the *same* binary is host drift, not code. Any
future comparison must A/B both binaries back to back on one host, which is what
the table above does.

## Resource behaviour

During ingest, live allocations peak near 1.6 GiB while RssAnon reaches 2.98 GiB,
so roughly half of the pass's anonymous RSS is allocator-retained rather than
live. `Budget::resident_upper_bound_bytes()` (1 GiB of payload) bounds what the
pipeline keeps; the rest is backend and allocator transient.

The no-op pass over the resulting index completes in 2.2 s and reports 0
entities, on an index built by the previous binary — the freshness decision
and the cross-version format both hold.

## Next

Phase 8 (execution model) should be decided on the *shape* evidence, not these
wall-clock numbers: the pass is CPU-bound at ~275% of one core with two
embedding workers, and the ceiling is set by embedding evaluation, not by the
I/O or the commit path (commit time is 379–489 s aggregate inside a 600 s
ingest, overlapping the embedding work).
