# B2 opt-in native file-seal probe v1 — proposed, resource-gated; not run

## Question

Does sealing native collections at fresh-build file boundaries prevent later replacement of one large file from evacuating a mixed segment's live rows from other files, without unacceptable build or query cost?

## Frozen scope

- Synthetic only: reproduce the prior 4-file/512-entity shape, including one 401-entity file and 111 entities across the other files; one deterministic one-token update to the large file.
- No canonical index/data access or copy, no production default, no GC-policy threshold change, no background/deferred maintenance.
- Use exact current source and pinned Round21 SDK identity; record test binary hash and actual dynamic-library resolution.
- Baseline current cross-file bulk windows vs one opt-in native `seal` at each file boundary. Do not repeat Rust-only window flush (prior Round9 NO-GO).

## Metrics and correctness

Capture native maintenance plans before/after update: physical/live counts by segment, IDs, chosen action, and rows rewritten. Measure initial build, update, maintenance and query cost separately; include user/system CPU, wall, process max RSS/PSS/swap/I/O, host state and affinity. Check exact output hashes and marker results for the modified file plus all 111 unchanged entities. Record index hashes/metadata; the disposable synthetic index must be removed after receipts are secured.

Do not freeze numerical latency thresholds until a fresh matched baseline run establishes run-to-run spread. Candidate must show repeatable reduction in maintenance amplification and no material regression in total build+update or representative query cost; segment count must remain bounded. One pair can only be directional evidence.

## Resource gate and stop

Before compilation, fixture preparation, or measurement, capture `free`, `df`, PSI, load and active processes. Require at least 4 GiB `MemAvailable`, at least 20 GiB disk free, and memory/I/O full-pressure `avg10 < 0.5`; do not wait/poll repeatedly or lower thresholds. As of the 2026-12-23 19:32 preflight, available memory was 2.3 GiB, so the resource gate rejected any build/fixture/run. The final 30 minutes of the original campaign budget are reserved for integrated verification, cleanup and handoff; do not reset the hard stop.
