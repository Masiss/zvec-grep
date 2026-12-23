# Rank candidate load: avoid materializing escaped content (2026-12-23)

## Finding

B3's rank projection avoided retaining full `Entity` content, but
`RankText`'s serde visitor still fell back to `Owned(String)` for every
escaped JSON string. Canonical source content almost always contains escaped
newlines/quotes, so each fused candidate payload decoded during
`load_search_rank_data` allocated and copied its whole content into a temporary
`String`, validated fragment ranges, and dropped it. That is unnecessary work
on the warm `load_results` stage (~10.6 ms p50 before this change) and its
churn is amplified on cold sessions.

## Change

`RankText` now keeps either a borrowed unescaped `&str` or a compact
`RankTextSummary` (byte length, non-whitespace flag, and a UTF-8 continuation
bitmap allocated only for non-ASCII content). Fragment-range validation mirrors
`Entity::validate_content_and_fragments` including exact error messages/order;
unescaped content keeps using the shared validator.

## Verification

- `cargo test -p zg-engine --lib --offline storage::entities::codec::tests`:
  9 passed, including a parity matrix over valid/invalid byte offsets for
  escaped multibyte content that compares full vs rank error strings.
- `cargo test -p zg-engine --lib --offline storage::`: 200 passed, 8 ignored.
- `cargo clippy -p zg-engine --lib`: no warnings in changed code.

## Limits

No representative E2E or synthetic timing was run because the canonical query
gate remains below the 3 GiB MemAvailable floor; no speedup percentage is
claimed. The image content branch remains on the existing decoder. Content
actual byte values are not needed for rank validation, but full hydration
continues to use the original decoder unchanged.


## Representative E2E qualification (2026-12-24 00:30)

On current HEAD (`8401c69d`) with canonical Ricons index and pinned Round21 SDK:
cache-on 12 queries returned 10 hits each, first 2.878 s then warm p50 47.9 ms
(load_results 1.732 s cold, recall 850 ms), max RSS 1,840 MB; cache-off 3
queries took 2.293/1.407/1.058 s and read 4.55 GB. Full index content
comparison and first-result validity PASS. Host load ~7 so this is
qualification evidence, not a speedup percentage; see
`canonical-storage-amplification-20261223.md`.
