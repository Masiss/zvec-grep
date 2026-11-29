# E4 receipts (2026-11-13)

External, not committed. Companion to
`rust/docs/e4-embedding-selection-20261113.md` on
`work/e4-embedding-selection-20261113`.

- `compatibility-gguf-meta.json`, `artifact-sha256.txt`,
  `qat-projection-evidence.json` — artifact identity, GGUF metadata, tensor
  lists and the QAT missing-projection evidence.
- `sanity/` — raw semantic-sanity logs (initial ambiguous probe and the clear
  probe used for the gate).
- `inference/` — raw model-layer fixed-workload and semantic-sanity logs;
  `inference-summary.json` normalizes them with tokenizer counts.
- `workload-tokens.json` — per-tokenizer token counts for the fixed workload.
- `index/` — per-arm index stdout, `/usr/bin/time -v` and pre/post host state.
- `matrix/<arm>/` — 9 raw retrieval runs per arm, `.time` files, `evaluate.py`
  scores, `summary.json`, `attribution.json`, `paired-*.json`.
- `matrix/all/` — symlinks used for paired comparisons.
- `e4-final-summary.json` — combined retrieval + cost summary.

Frozen dataset hashes: queries `a2d2210e…`, corpus `ac8c5d80…`.
Workload hash: `70dea2014773c96360ce19ce64c25de9a770554085f75aad6ee19626f54f9c40`.
