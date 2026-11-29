# E4 non-C# pilot (directional)

Frozen `e4-noncsharp-pilot-v1`: 8 files / 131 entities across Rust, SQL,
Markdown, TOML and a 1,000-line pacman log slice; 10 answerable + 2 no-answer
queries. Anchors were chosen from source before any retrieval run.

Files here: `queries.json` (frozen), `manifest.json`, `corpus-sha256.txt`,
`independent_check.py`, `matrix/` (raw runs + evaluate.py scores for Gemma,
Jina @2048 and CodeRank).

Not decision-grade: recall saturates at 1.0 because non-code entities are whole
sections/files; use MRR/nDCG as the only informative signal. Proprietary/system
source files are not redistributed.
