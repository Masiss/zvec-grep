# Receipt 0127 — application lifecycle (2026-12-25)

Measured `zg` through a scratch daemon plus the public MCP `agent` toolset. The full run exercised startup, a generated 127-file initial index, warm searches, unchanged scan, six-file add/modify/delete, targeted-cold and warm MCP search, 40-second idle, shutdown/restart, first post-restart MCP search, CLI status, and final shutdown.

- Full analysis: `../../findings/application-level-performance-20261225.md`
- Compact measurements: `metrics.tsv`
- Build and model hashes: `build-provenance.txt`, `model-artifact-sha256.txt`
- Workload generation and file manifest: `generate-workspace.py`, `workload-generation.txt`, `workload-manifest.sha256`, `workload-files.txt`
- Raw CLI outputs/timing: `initial-index.out`, `initial-index.time`, `index-*.out`, `index-*.meta.json`, `index-*.time`
- MCP query/freshness results: `query-*.json`, `freshness-*.json`, `mcp-*-pair*.json`, `restart-first-query.json`
- Process counters: `index-before.json`, `index-after.json`, `snapshots.jsonl`, `idle-snapshots.jsonl`, `before-shutdown.json`, `before-final-shutdown.json`
- Targeted cache residency: `targeted-cache-eviction-verified.json`, `mcp-cold-warm-pair-summary.json`

The 15-second `ZVEC_GREP_WATCHER_IDLE_TIMEOUT_SECONDS` override was set only for this scratch daemon. Model bytes were copied from the local QMD model cache to the scratch model cache and hashed before measurement, so model pages were warm. All index mutations targeted the scratch workspace. One preflight command typo issued a read-only search against the repository root and failed compatibility validation; it did not run an index/update command.

The modify request changed six files; its explicit CLI result reported five modified / 55 entities. All six new markers were subsequently found through read-only FTS. Treat that count as watcher/request-boundary uncertainty, not a clean isolated six-file timing.

The scratch daemon was stopped and `server status` returned `stopped`. The scratch directory is scheduled for exact-path removal after receipts and reports are verified.
