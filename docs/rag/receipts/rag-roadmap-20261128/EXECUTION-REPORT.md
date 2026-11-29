# Roadmap execution report — P0/P1 (2026-11-28)

## Verdict: P1 NO-GO — stop before P2/P3

Roadmap P0 was executed and frozen before outputs. Frozen A/B/C/D replay on both batches produced **zero pack changes**: B/C/D abstained on all 96 cases. Primary P1 gate (non-tie arm gains answer-bearing evidence with zero lost correct points on confirmation) failed. Per roadmap, no storage work, no engine patch, no reindex, no selector promotion.

## P0 frozen batches

- Development: 48 cases (24 Rust, 24 C#), benchmark SHA `901e3efecb205059f61859db662b4e2bdacf58dd581fc2318f9d3a4c61555549`.
- Confirmation: 48 cases (24 Rust, 24 C#), challenge pairs with same operation token/different owner, benchmark SHA `572e4f8abb61bcbf636d17ec161832049686b1fcde50d3a7226c10e1ee21b9cc`.
- Source files from frozen v3.1 corpora, excluded all files used in v2.1/v3.1/v4.1/v5; dev/confirmation disjoint. Selection by ascending sha256(relative path), deterministic question templates, gold literals/spans captured before TES.
- TES binary SHA `6572433457d3…`, unchanged; no production/default/schema change.

### TES baseline

| Batch | Split | Sufficient cases | Hits / assertions | Integrity errors |
|---|---|---:|---:|---:|
| dev | Rust | 19/24 | 76/96 | 0 |
| dev | C# | 18/24 | 76/96 | 0 |
| confirmation | Rust | 1/24 | 5/96 | 0 |
| confirmation | C# | 15/24 | 63/96 | 0 |

Opportunities exceed the 10-case threshold, so this is not an inconclusive sample.

## P1 frozen replay

Rules frozen in `ARM-RULES.md` SHA `5855d5459e81…` before replay. Gold/case id never used by B/C/D; joined only for scoring/classification.

| Arm | Dev hits | Dev sufficient | Confirm hits | Confirm sufficient | Changed packs |
|---|---:|---:|---:|---:|---:|
| A (TES) | 152 | 37 | 68 | 16 | 0 |
| B full-window | 152 | 37 | 68 | 16 | 0 |
| C structural segment | 152 | 37 | 68 | 16 | 0 |
| D masked linkage | 152 | 37 | 68 | 16 | 0 |

No gains, no losses, no integrity errors. B/C/D abstained under the frozen strict-lead/path-hint rule; this is not evidence that the pool lacks candidates.

## Trace classification (missing assertions only)

| Batch | index-absent | not-recalled | out-of-pack |
|---|---:|---:|---:|
| dev | 20 | 12 | 8 |
| confirmation | 8 | 57 | 59 |

Gold-only greedy upper bound (diagnostic, never an arm): dev 2 cases rescuable, total hits 152→160; confirmation 16 cases rescuable, total hits 68→127. This confirms recall/pack opportunity exists, but the frozen query-derived selector did not act on it.

## Boundaries and caveats

- No answer-level model grading was run because the primary P1 assertion gate failed first.
- No P2 (storage/id/alias/metadata), no P3 (new queries/schema), no worktree/commit/push/deploy/reindex.
- Worktree remains on `088fa23` with only untracked plan docs (including one added externally, not touched here).
- Mutation detector reports the known Proxima read-cache file as changed; no source corpus/index manifest/content mutation, no protected_added. Same operational signature as prior v3.1 receipts.
- Host snapshots: `host-dev-before.txt`, `host-confirm-before.txt`, `host-confirm-after.txt`; inputs before/after in each run dir.

## Files

- Prereg: `PREREG.md`; arm rules: `ARM-RULES.md`.
- Frozen benchmarks/freezes: `benchmark-dev.json`, `benchmark-confirmation.json`, `FREEZE-*.json`.
- TES outputs/scores: `run-dev/RESULTS.json`, `run-confirm/RESULTS.json`.
- Replays: `arms-dev.json`, `arms-confirm.json`; oracle diagnostic: `oracle-upper-*.json`.
