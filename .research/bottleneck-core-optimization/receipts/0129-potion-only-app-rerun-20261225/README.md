# 0129 — Potion-only application rerun

Fresh scratch-only MCP lifecycle run with `local/potion-code-16m-v2` on CPU, using the same deterministic 127-file / 1,213-entity generated workload shape as 0127. No Gemma model was loaded. Scratch was removed after the run; evidence below is retained.

- Main runner: `run-potion-lifecycle.py`; independent raw search response check: `verify-search-raw.py`.
- Condensed measurements: `summary.json`; narrative interpretation and model-choice correction: `../../findings/potion-only-app-rerun-20261225.md`.
- Provenance/model hashes: `run-configuration.json`, `runner-script.sha256.txt`.
- MCP status and one raw successful search: `final-index-status.json`, `query-raw-response-check.json`.
- Stage timings/process and host snapshots: `potion-rerun-127-*.json`, `idle-40s.json`, `host-*.json`, and `profiles/`.
- Cleanup: `cleanup-result.md`; generated scratch/index/model copy is no longer present.

The earlier Gemma command and the correction are documented in the findings report; Gemma was an assistant-selected benchmark parameter, not a user-approved configuration change.
