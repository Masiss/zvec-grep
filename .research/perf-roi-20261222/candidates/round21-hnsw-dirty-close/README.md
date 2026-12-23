# Round21 HNSW dirty-close guard — experimental native candidate

**Status:** qualified only for the synthetic legacy HNSW clean-close path; not promoted to the default native patch stack or production.

## Change

`native.patch` adds one guard around `ChunkBroker::close`'s metadata flush: flush only when `dirty_` is true. The patch applies to the pinned zvec source revision in `native/zvec-pin.txt` (`8f6d600db769dcabf92f7af11a8242453b7ae5bf`) and changes only `src/core/algorithm/hnsw/hnsw_chunk.cc`.

The patch is intentionally stored under `.research/.../candidates/`, not `native/patches/`; normal SDK builds do not apply it.

## Scoped evidence

- Baseline Round20 used explicit `Collection::create_index(IndexParams::hnsw(...))`; the stored `.proxima` was `HnswStreamer` with no `quantizer` key. Read-only query returned 3 hits but emitted one `Storage write data failed` error during close.
- Round21's patched SDK first seeded a dirty HNSW writer fixture and then successfully queried/closed it. Against the exact same Round20 fixture, it returned the same 3 hits, emitted zero close write errors, and preserved all 13 files / 3,716,658 bytes with identical hashes and stable non-atime metadata. All fixture opens were read-only; `.proxima` was mapped `PROT_READ|MAP_PRIVATE`; no fixture write/sync syscall occurred.
- Patch SHA-256: `fe2fccc00a9ce6f2779390910e6bdbddde867a28130685c36a6e5cc629ebf101`.
- Full raw receipts, including harness failures and controls, remain in the local ignored directory `.research/perf-roi-20261222/receipts/round20-explicit-hnsw-build/` and `round21-hnsw-clean-close/`; synthesis: `.research/perf-roi-20261222/findings/round21-hnsw-readonly-close.md`.

## Limits / next qualification

This is not a performance claim and does not cover every HNSW version/layout. Integrating it into `native/patches/` requires a separately scoped patch-stack/SDK build and relevant native tests. It does not authorize another canonical query or production promotion.
