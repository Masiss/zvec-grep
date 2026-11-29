# Phase 4 D04 result — REJECT / NO-GO

## Executive finding

The single frozen D04 arm was replayed exactly once across all 12 C# v3 cases and scored exactly once. **No candidate pack changed:** all 12 outputs are byte-identical to frozen Phase 3 C0. The preregistered fail-closed path activated for every case because the implementation added a non-preregistered containment invariant (`content_range` must lie inside entity `range`) at `scripts/replay.py:33`. That invariant is false for valid chunk/context fragments and produced 1,886 pool-integrity records. The policy therefore never reached exact-symbol prefix assembly.

This is an implementation/operational failure, not evidence that the frozen exact-symbol policy itself hurts quality. Under the frozen stop rule, the recorded run is **REJECT / NO-GO**. No replay, correction, second arm, tuning, production port, repository edit, commit, reindex, model change, deployment, or Phase 5/6 action was performed after results were visible.

## Frozen identity and verification

- Preregistration: `2c124939fb35f7e8650943901c127a0a5e9ffe5bc997726e7983d000543f742e`; matched `PREREGISTRATION.sha256` before any candidate work.
- Frozen v3 cases: `8816d5ecfff2bd767d52f3fa62d985e9cedb80518bd9e0b9ff35bc308da4fe7b`; matched the required SHA.
- Reviewed binary provenance: `755123055fa50e6a171df9edc8dea1b80238fe69f141410e860fdfb00977c7cd` at `/home/masis/.cache/zvec-grep/direct-file-engine-phase1-20261126/bundle/bin/zg`. It was hashed for provenance; this offline pack replay did not execute it.
- Stored CodeMetadata export: `56a3d2e84e91c1b79f57c38c5cf14530e94be34dceb41eea973f3beaeda51b46`; 1,730 C0-pool entities, 1,703 stored code metadata and 27 missing metadata. Export used `CollectionOptions.set_read_only(true)` against the same private C# index.
- Sealed inputs: `5ecc7f43b70afeed566375453e1397c96978078af119bdc4c816962b3c20643f`; 3,682 files / 419,453,813 bytes in `INPUTS.sha256`; verification passed before replay and again after replay.
- Pool definition: union of `stage=context_group_items` entities in the 12 frozen C0 traces. Original fragment rank and `content_range` came from those rows; first-occurrence deduplication was enforced.
- Synthetic tests: 13/13 PASS before sealing and again immediately before replay. Tests covered raw identifier extraction, case-insensitive exact matching, entity/fragment tie-breaks, prohibited fallbacks, missing metadata, full coverage, same `(path,SHA256)` clipping, gap preservation, C0 order, both caps, and integrity fail-closed behavior.
- Seal time: `2026-11-26T18:00:34.562460+00:00`; replay began only after seal verification.

## Exact blocker

`load_pool` added this check:

```python
if not (full['start_byte_offset'] <= a <= b <= full['end_byte_offset']):
    errors.append(f'pool_content_outside_entity:{fid}')
```

The preregistration requires source hash/range/UTF-8/content integrity, not containment of `content_range` inside entity `range`. A representative frozen D01 row demonstrates the invalid assumption:

- `fragment_id`: `000000f21d86e93364a996256faa236600000000`
- entity `range`: bytes `[23504, 24072)`
- fragment `content_range`: bytes `[23507, 24075)`
- both ranges have valid bounds and UTF-8 boundaries in the hashed source, but the content range ends three bytes later.

Because `replay_case` returns C0 on any pool-integrity record, this implementation defect suppressed the arm in every case. The check remains frozen in the executed script and all 1,886 records remain in per-case ledgers; nothing was rewritten to hide the failure.

## Per-case replay and scoring ledger

“Selected” below is the gold-blind metadata/fragment selection computed before fail-closed return. It did not cause a pack change because the pool-integrity return happened first.

| Case | Pool errors | Exact symbol matches | Selected symbol | Rank | Selected fragment | Policy result | Candidate exact | All-gold | Tokens |
|---|---:|---:|---|---:|---|---|---:|---|---:|
| D01 | 146 | 1 | Form | 591 | `0000014118a55836b1f9c050c8c3cfd000000000` | pool_integrity_failure | 0/2 | no | 6589 |
| D02 | 113 | 0 | — | — | `—` | pool_integrity_failure | 0/6 | no | 6452 |
| D03 | 249 | 244 | Keyword | 201 | `000000080192fd921aa31f6a7ea4013d00000000` | pool_integrity_failure | 0/1 | no | 7185 |
| D04 | 166 | 152 | EmployeeUpdateInfo | 119 | `0000013ea49089b8bd16d79b7d3f2b3f00000000` | pool_integrity_failure | 0/1 | no | 6303 |
| D05 | 155 | 11 | Detail | 50 | `000000f4843acd8c6588f66ff39235b700000000` | pool_integrity_failure | 0/1 | no | 6195 |
| D06 | 179 | 0 | — | — | `—` | pool_integrity_failure | 0/3 | no | 7160 |
| D07 | 153 | 4 | UpdateOrgTotalEmployee | 10 | `000001fa3b5e56d5eeed542316e8465100000000` | pool_integrity_failure | 1/3 | no | 6811 |
| D08 | 139 | 2 | DeleteEmployeeByIds | 4 | `0000013e6cefa28832d657ffc30c8af600000000` | pool_integrity_failure | 1/2 | no | 6824 |
| D09 | 171 | 94 | EmployeeBaseViews | 2 | `00000003b65cdcfc85b84e73decf0aec00000000` | pool_integrity_failure | 1/1 | yes | 7292 |
| D10 | 186 | 140 | CoreService | 1 | `0000012bd6a00e2b6aa936e3630c92fc00000003` | pool_integrity_failure | 0/2 | no | 5636 |
| D11 | 92 | 1 | UpdateEmployeeAttr | 1 | `0000013e2a15b617fdfe3a162869840000000000` | pool_integrity_failure | 1/1 | yes | 6395 |
| D12 | 137 | 3 | UpdateOrgTotalEmployee | 1 | `000001fa3b5e56d5eeed542316e8465100000000` | pool_integrity_failure | 1/2 | no | 6470 |

No changed packs exist, so there is no changed-pack metadata/fragment causation table. Every case's complete metadata candidates, selected entity/fragment, reason, action ledger (empty on fail-closed), hashes and integrity receipt are preserved in `ledgers/D01.json` … `ledgers/D12.json`.

The D04 selection that was prevented from assembly was:

- entity `0000013ea49089b8bd16d79b7d3f2b3f`
- stored `symbol_name` `EmployeeUpdateInfo`, exact case-insensitive question identifier match
- fragment `0000013ea49089b8bd16d79b7d3f2b3f00000000`, original rank 119
- path `Services/HRIS/Service.Core/Executes/Employees/Employees/EmployeeCommand.cs`
- SHA-256 `9e773b9904d87877f6898abe551171f2549c8b89afc9545842662b9b79615fe5`
- content range bytes `[24119, 24525)`, lines 562–573

D04 nevertheless remained 0/1 exact and not all-gold because the frozen policy was not applied.

## Scores and gates

The independent scorer read gold only after replay outputs were fixed. Fresh C0 scoring exactly reproduces Phase 3: 5/25 exact spans, 2 all-gold cases, macro precision `0.01582275149517105`, mean full tokens `6609.333333333333`.

| Metric | C0 | Candidate | Delta / ratio |
|---|---:|---:|---:|
| All-gold cases | 2 | 2 | 0 |
| Exact spans | 5 | 5 | 0 |
| Macro precision | 0.01582275149517105 | 0.01582275149517105 | 0 |
| Mean full tokens | 6609.333333333333 | 6609.333333333333 | 1.00x |
| Total bytes | 294760 | 294760 | 0 |
| Changed packs | — | 0 | all 12 byte-identical |

| Frozen gate | Result |
|---|---|
| `D04_all_gold` | FAIL |
| `D11_all_gold` | PASS |
| `no_C0_all_gold_loss` | PASS |
| `total_exact_non_regression` | PASS |
| `macro_precision_non_regression` | PASS |
| `mean_tokens_le_1_10x` | PASS |
| `zero_hash_range_utf8_content_cap_gap_errors` | FAIL |
| `zero_metadata_pool_identity_errors` | PASS |
| `no_source_index_model_mutation_outside_documented_private_caches` | PASS |
| `git_unchanged_and_no_staged_files` | PASS |

**Verdict: REJECT / NO-GO.** D04 all-gold and zero-integrity gates fail. D11 remains all-gold; there is no C0 all-gold loss, exact/precision regression, or token inflation. Candidate pack-level integrity itself passes, but the separate pool-integrity gate correctly records the implementation-generated 1,886 errors.

## Mutation, resources, and repository state

- Full payload/stat snapshots before metadata export, after metadata export, before replay, and after replay are preserved under `audit/`.
- Zero payload additions/removals/changes in the Phase 3 private corpus/index, Phase 3 private model, original v2 corpus/index/model, frozen cases, C0 packs/traces, reviewed binary bundle, or metadata exporter directory. Zero metadata-only changes were observed in those roots.
- Git worktree list/status snapshots are unchanged; no staged files. The research worktree's pre-existing uncommitted direct-file changes were present before this task and remained untouched.
- Replay resource receipt: wall `0.54 s`, user `0.50 s`, system `0.04 s`, peak RSS `47,444 KiB`, exit 0.
- Metadata export resource receipt: wall `0.39 s`, peak RSS `53,988 KiB`, exit 0.
- Scorer resource receipt: wall `4.27 s`, user `4.06 s`, system `0.35 s`, peak RSS `43,204 KiB`, exit 1 because frozen gates failed as designed.
- Host load/memory/pressure/process receipts: `audit/host-before-replay.txt`; final protected snapshot includes host-independent mutation evidence. No model download or index build occurred.

## Artifacts

- `PREREGISTRATION.md`, `PREREGISTRATION.sha256`
- `INPUTS.sha256`, `INPUTS.sha256.sha256`, `SEALED-INPUTS.json`, `logs/input-verification*.txt`
- `metadata/stored-metadata.jsonl`, `metadata/EXPORT-SUMMARY.json`
- `scripts/replay.py`, `scripts/score.py`, `scripts/common.py`, `scripts/snapshot.py`
- `tests/test_replay.py`, `logs/synthetic-tests-final-pre-replay.log`
- `RUN-D04.json`, `packs/C0/D01.json` … `D12.json`, `ledgers/D01.json` … `D12.json`
- `SCORES.json`, `scores/token-chunks/*.txt`, `logs/replay.*`, `logs/score.*`
- `audit/protected-*.json`, `audit/host-before-replay.txt`
- `REPORT.md`, `GATES.json`, `RESULT.json`, `ARTIFACTS.sha256`

## Residual risk and next action

The only valid conclusion is that this executed implementation failed closed and the arm is NO-GO. No quality conclusion about the preregistered exact-symbol prefix policy can be drawn from byte-identical C0 outputs. A corrected evaluation would require a separately authorized fresh run with a new frozen implementation that removes only the non-preregistered containment check, repeats synthetic tests, reseals inputs, and performs a new single replay; that action is **not** authorized or performed here.
