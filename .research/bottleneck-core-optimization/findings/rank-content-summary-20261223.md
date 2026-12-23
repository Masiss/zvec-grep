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
