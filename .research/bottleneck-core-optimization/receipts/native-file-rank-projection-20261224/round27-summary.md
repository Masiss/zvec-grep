# Round27 — rank-only file projection candidate (no-go)

Date: 2026-12-24. This follow-up tested whether the shared post-recall rank path could avoid fetching unused file columns without changing persisted format or skipping payload validation.

## Candidate and correctness

Candidate added `Files::fetch_rank_rows`, requesting only `file_id`, `path`, `path_key`, `modified_epoch_ms`, and `payload`; it still ran the unchanged full `decode_file_doc` and all payload/identity/path consistency checks. `load_search_rank_data` alone used this method; final top-K hydration retained the full fetch. Focused file-storage tests passed 8/8, including equality with full fetch on valid records and rejection of corrupt payloads.

The release query binary before the change SHA was `522749d318c29d84da786533d976de341d923eef84beaf4035be1f07c4440315`; candidate binary SHA was `de3106a4d3e903a3b9f26406b86a26fc9260f00e8674650e8ab28f3d5442b7b8`. Both used the same Round26 native SDK SHA `56d6ea125e10fa3c418045d49941cfc30de4e57ba731cf7fc187d9c41bf53bbe`, same index and FTS route, same two-second test protocol, stage trace off/native trace on, and cache mode off. Candidate ran first, baseline second.

Each run passed query validity (8/8 positive, max 10 hits), first-result hash `280c4f044ede4ff8b7e1fea1c645e8e138d928b998e9e889d32568db0a89d26a`, and before/after index-content comparison (746 files / 3,062,476,583 bytes).

## Structural result and decision

- Baseline file projections: 93 rank-candidate rows plus 10 final rows/query, full file columns; 10.675 MiB projected/query.
- Candidate: 93 rank-candidate rows with the reduced five-column projection (7.512 MiB) plus the same 10 fully hydrated top-K rows (2.135 MiB); total 9.647 MiB/query, saving 1.028 MiB/query. Entity-rank projection stayed 39.251 MiB and FTS fragment recall stayed 17.397 MiB; total reduction was about 1.5% of those projected buffers. IPC mapping counts/lengths were unchanged.
- Timing was not favorable: candidate first-query wall clock ~270 ms, reported `search_total` 232 ms, p50 213.408 ms; baseline ~260 ms / 219 ms / 204.861 ms, respectively. Candidate ran first, the host is noisy, and this is one unpaired-order measurement; it does not establish a regression, but provides no speedup evidence.

**Decision: NO-GO; the implementation was reverted.** The modest ~1.5% projected-byte reduction and unchanged mapping footprint do not justify another storage API path when measured latency did not improve. Keep the receipts as evidence, not the candidate code. The dominant remaining fetched row set is entity rank data (`entity_id/file_id/metadata/payload`, ~39.25 MiB/query). A source audit found `ranking/mod.rs` uses code metadata for symbol-match/definition bonuses, while `decode_rank_entity` validates content and fragment boundaries from payload; dropping either changes ranking or integrity semantics. Safely reducing this set requires an equivalent representation/validation design (likely a persisted sidecar or schema change), not a simple projection.

The corrected candidate/baseline receipts are `round27-candidate-verified-cache-off/` and `round27-baseline-verified-cache-off/`. An earlier attempt with an incorrect expected-hash input was excluded and its incomplete scratch receipt removed after the corrected run passed.
