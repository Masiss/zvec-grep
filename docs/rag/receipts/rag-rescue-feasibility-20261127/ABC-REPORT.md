# A/B/C external-metadata test — result and stop gate

Preregistration `PREREG-SITE-BRANCH.md` SHA-256 `c6efdbd3…` was frozen before question generation. Question batch `branch-batch-v5/FREEZE.json` SHA `563cff7f…`, benchmark `63b75ba1…`, 12 new questions (6 Rust, 6 C#), selected by sha256(relative path) with ≥2 branch conditions, frozen before TES run. Pool/caps/fragments unchanged; metadata table is external.

## Result

56 matched useful/noisy pairs satisfied “same file, same query-symbol set, both have operation sites” (`abc-results.json` SHA `b2420740…`; facts with gold hidden `abc-metadata-facts-gold-hidden.json` SHA `9e081c1b…`).

| Condition | Pairwise accuracy | Mean useful−noisy margin |
|---|---:|---:|
| A — old metadata | 54/56 = **0.964** | 0.203 |
| B — A + sites (no branch link) | 54/56 = **0.964** | 0.203 |
| C — B + branch link | 51/56 = **0.911** | 1.810 |

Site count added no separation at all: matched pairs by construction have the same op-site presence. Branch linkage in this implementation appears on both useful and noisy fragments at equal rates (27/56 pairs have link>0 for each side) and is often higher for noisy fragments (e.g. H5C04 34 vs useful 23), flipping three B-correct pairs to C-incorrect. The larger mean margin is driven by a few large wrong-side link counts, not better discrimination.

## Stop gate applied

The preregistered gate is: **if C does not improve pairwise accuracy over B on relation-needed pairs, stop; do not add a production schema field.** All 12 questions are relation-needed (`versus` with both branch conditions as gold). C = 0.911 < B = 0.964, so the gate fired.

Therefore:

- No production schema, extractor field, index column or selector change.
- No pack-selection experiment, no rescued/lost counts, no p95/allocation/pack-size measurement, no no-metadata/transfer run. The three pre-port evidence items are **not claimed**.
- TES, `blind_v4.py`, `blind_symbol.py` (already marked NOT-ADMITTED) unchanged; no port.

The negative result is specific: branch linkage as extracted from surface co-occurrence in this external table does not separate fragments that B already separates, and it adds noise. A future attempt would need a different, pre-registered relation definition (e.g. real branch-arm pairing from AST/IR rather than window co-occurrence), frozen and tested on a new batch — not a reweighting of these scores.

No engine/source/index/model/daemon change; worktree remains at `3178c8f` with the two pre-existing untracked plan docs.
