# Canonical E2E storage access amplification (2026-12-24 00:30-00:31)

## Scope and qualification

Current HEAD `8401c69d` release `runtime_starvation` binary SHA-256
`4629663070a92d6adbbaf84fb11567c8347b23f413d57a571036a99d32d49e00`, pinned
Round21 SDK `ca6bbb04...50ff0463`, Ricons index manifest unchanged, query
`pdf export controller`, stage trace off, refresh off, indexing skipped.
Both conditions returned 10 hits, first-result validity PASS, and full index
content comparison PASS (file set/byte hashes/metadata unchanged).

## Results

| condition | queries | query latency | first query stages | max RSS | process read_bytes |
|---|---:|---|---|---:|---:|
| cache-on (daemon-style session) | 12 | first 2.878 s; warm p50 47.9 ms, range 41.4-65.5 ms | load_results 1.732 s, recall 850 ms, embed 245 ms | 1,840 MB | (warm session retained) |
| cache-off (plain API/CLI-style) | 3 | 2.293 s, 1.407 s, 1.058 s (p50 1.407 s) | load_results 1.592 s, recall 387 ms, embed 219 ms | 2,223 MB | 4.546 GB |

Host load was high (~7.1 before the cache-off run), so latency comparisons to
earlier 35 ms warm runs are not a matched speed claim. The cache-off process
read ~4.55 GB for only three queries over a 4.62 GB index, while cache-on
amortizes native collection/index opening and retains ~1.84 GB RSS. This is
the remaining dominant storage access amplification: cold read sessions pay
native collection/index open and paging on every query.

## Disposition

No source/index mutation and no performance speedup is claimed from these
runs. Freshness prefilter and rank content summary commits are included in
the measured binary; warm cache-on timing is documented as qualification, not
paired regression evidence. Further cold-session improvement requires native
read-only collection/index open lifecycle work (or cache policy change) and a
properly verified SDK build; it remains open.
