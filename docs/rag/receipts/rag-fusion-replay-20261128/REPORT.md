# Fusion displacement replay — no gain on the locked arms

96 saved cases (32 v3.1 + 64 B64), plus Q3 separately. The saved TES assertion vectors matched 96/96; trace-to-pack ordered ranges matched 97/97. No invalid assertion coordinates or pack integrity/cap failures. No retrieval, runtime changes, or selector implementation. See `PROTOCOL.md`, `INPUTS.sha256`, `RESULTS.json`, `DISPLACEMENT.json` and `time.txt`.

| Cohort | A0 hits | A0 sufficient | Missing in known pool | Passed nominal cutoff on a raw route, failed it after RRF | A1 gains/losses | A2 gains/losses |
|---|---:|---:|---:|---:|---:|---:|
| v3.1 | 127/159 | 23/32 | 24 | 9 | 0/0 | 0/0 |
| B64 | 128/192 | 38/64 | 40 | 13 | 0/0 | 0/0 |
| Total | 255/351 | 61/96 | 64 | 22 | 0/0 | 0/0 |

The width is the number of distinct parent fragments represented in A0; this is a **nominal** rank cutoff, not a simulation of TES rejection. Counts are assertion-level, not fragment-level or case-level. All 64 pool-present misses had a complete occurrence in a single fragment. Zero of the 22 crossings used a top-5 raw route witness. This describes raw-to-RRF order displacement; it is not proof that RRF alone caused each loss. Counts are on exposed cohorts and are not independent confirmation.

A1 (top-one FTS and Vector) changed delivered bytes in 1/96: 1 admitted reserve, 1,861 newly delivered and 1,437 removed bytes. A2 (best eligible single-route top-5 displaced reserve) changed 7/96: 7 admitted reserves, 8,008 newly delivered and 9,710 removed bytes. Each arm keeps 255/351 and 61/96 sufficient. Every admitted reserve added no missing assertion and all newly delivered bytes were outside rubric gold spans. These are noise proxies, not universal irrelevance labels. Both use original ordered TES items for refill; no additional candidates or runtime allocation policy were exercised.

Q3 validates the mechanism but neither arm rescues it. `Parser::add_env`: absent from top-200 FTS, Vector 4 → RRF 35 → post-fusion relevance 34 → not selected; A0 nominal width 24. Both reserves pick the Vector rank-1 (RRF 29) `value_source.rs` fragment, add 242 bytes outside gold, and still score 1/2. The 1,022-byte correct fragment would fit alongside A0's 22,789 bytes, so the byte cap does not prevent a qualified reservation; raw route rank alone did not identify the right fragment to reserve.

Earlier multi-route entity slate NO-GO is separate: four entity-level routes (base, TF-IDF, metadata, facet) with separate wallets and source expansion, gains on its cohorts but failed four quality gates. This experiment kept the existing FTS/Vector fragment identities, no separate wallets or expansion; it neither repeats nor rehabilitates that policy.

Verdict: no promotion of A1/A2; do not infer that fusion never hurts or that a broader threshold works. No additional arms or tuning were run. Replay 2.39 s and peak RSS 49,560 KiB are offline harness measurements, not engine overhead.
