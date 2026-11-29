# Phase 4 D04 corrected result — KEEP

## Verdict and scope

**KEEP: every frozen gate passes.** The parent-authorized corrected replay used the same preregistration, policy, constants, tie-breaks, inputs, and gates. Exactly one clean replay covered all 12 C# v3 cases, followed by exactly one score. No second arm, tuning, repository edit, commit, reindex, model change, deployment, Phase 5/6, or production port occurred.

The first implementation run is preserved unchanged under `invalid-run-1/` and labeled **INVALID_IMPLEMENTATION**, not quality evidence. Its original REJECT was caused by a non-preregistered containment check and is superseded by this valid KEEP result.

## Authorized correction and regression proof

The only production-policy code change was removal of this line from `load_pool`:

```python
if not (full['start_byte_offset']<=a<=b<=full['end_byte_offset']):
    errors.append(f'pool_content_outside_entity:{fid}')
```

Source hash, source bounds, entity-range bounds, UTF-8 boundary, rank, and fragment deduplication checks remain. `common.py`, `score.py`, and `snapshot.py` are byte-identical to the invalid run; no policy constant, tie-break, scorer metric, or gate changed. Exact diffs are in `logs/corrected-code.diff` and `logs/corrected-tests.diff`.

A new synthetic regression writes a frozen-style pool row with entity range `[0,10)` and valid content range `[0,35)`. `load_pool` accepts it with zero errors and preserves both ranges. All **14/14** synthetic tests passed before resealing and replay, including raw identifiers, case-insensitive exact matching, rank/entity/fragment tie-breaks, prohibited fallbacks, missing metadata, full coverage, same-path/hash clipping, gap preservation, C0 order, caps, fail-closed integrity, and this wider-content-range case.

## Frozen identities and seals

- Preregistration SHA-256: `2c124939fb35f7e8650943901c127a0a5e9ffe5bc997726e7983d000543f742e`; verified before correction and replay.
- Frozen v3 cases SHA-256: `8816d5ecfff2bd767d52f3fa62d985e9cedb80518bd9e0b9ff35bc308da4fe7b`; unchanged.
- Reviewed binary SHA-256: `755123055fa50e6a171df9edc8dea1b80238fe69f141410e860fdfb00977c7cd` at `/home/masis/.cache/zvec-grep/direct-file-engine-phase1-20261126/bundle/bin/zg`; provenance only, not executed.
- Read-only stored CodeMetadata export SHA-256: `56a3d2e84e91c1b79f57c38c5cf14530e94be34dceb41eea973f3beaeda51b46`; 1,730 C0-pool entities, 1,703 stored metadata and 27 missing metadata.
- Corrected input seal SHA-256: `1eaa9cd93d059d21ab970856445f9174f76529031fa3469df79836043996a7c5`; 3,689 files / 418,340,960 bytes. Verified before replay and after replay.
- Corrected seal time: `2026-11-26T18:03:00.751144+00:00`.
- Pool: `stage=context_group_items` from the 12 frozen C0 traces; original rank and `content_range`, first occurrence per fragment.
- Invalid-run original artifact manifest SHA-256: `7cb11af4a669dae50af208c6b919d330dfc523828d87294957b963ed1b2887c8`.
- Invalid-run original authoritative report SHA-256: `d2a8b05b3fdaf8f43a5a72a2cd443780ad125396587f8750c9fe7612cdfcf789`.

## Replay ledger

All candidate packs passed source hash, bounds, UTF-8, exact content, coordinate, gap, overlap, 24,576-byte, and 64-item checks. There were zero pool-integrity and zero chosen-fragment-integrity errors.

| Case | Pack changed | Policy result | Selected symbol | Rank | Candidate exact | All-gold | Tokens C0→candidate |
|---|---|---|---|---:|---:|---|---:|
| D01 | yes | exact_symbol_fragment_prefix | Form | 591 | 0/2 | no | 6589→6587 |
| D02 | no | no_exact_stored_symbol_match | — | — | 0/6 | no | 6452→6452 |
| D03 | yes | exact_symbol_fragment_prefix | Keyword | 201 | 0/1 | no | 7185→7164 |
| D04 | yes | exact_symbol_fragment_prefix | EmployeeUpdateInfo | 119 | 1/1 | yes | 6303→6143 |
| D05 | no | chosen_fragment_fully_covered_by_C0 | Detail | 50 | 0/1 | no | 6195→6195 |
| D06 | no | no_exact_stored_symbol_match | — | — | 0/3 | no | 7160→7160 |
| D07 | no | chosen_fragment_fully_covered_by_C0 | UpdateOrgTotalEmployee | 10 | 1/3 | no | 6811→6811 |
| D08 | no | chosen_fragment_fully_covered_by_C0 | DeleteEmployeeByIds | 4 | 1/2 | no | 6824→6824 |
| D09 | no | chosen_fragment_fully_covered_by_C0 | EmployeeBaseViews | 2 | 1/1 | yes | 7292→7292 |
| D10 | no | chosen_fragment_fully_covered_by_C0 | CoreService | 1 | 0/2 | no | 5636→5636 |
| D11 | no | chosen_fragment_fully_covered_by_C0 | UpdateEmployeeAttr | 1 | 1/1 | yes | 6395→6395 |
| D12 | no | chosen_fragment_fully_covered_by_C0 | UpdateOrgTotalEmployee | 1 | 1/2 | no | 6470→6470 |

Changed packs are **D01, D03, and D04 only**. D02/D06 had no exact stored-symbol match. D05/D07/D08/D09/D10/D11/D12 selected fragments already fully covered by C0 and returned byte-identical packs.

### D01 — `Form`

- Entity: `0000014118a55836b1f9c050c8c3cfd0`
- Fragment: `0000014118a55836b1f9c050c8c3cfd000000000`, original rank `591`
- Exact matched question identifier: `form`
- Path: `Services/HRIS/Service.Core/Executes/Employees/Employees/EmployeeModels.cs`
- Source SHA-256: `37ec5c3d66627ee6c87c74b4fa6ceef4fb08774c1efff99d6468e3346e3f1896`
- Original fragment range: bytes `[10624,10656)`, lines `248-248`
- Accepted uncovered prefix pieces after same-`(path,SHA256)` C0 clipping: `[10624,10656)`
- Pack SHA-256: C0 `a292beb1bcff372b90dcc4f93cafd8ed85ece192aa4b5a26679e48e40873419b` → candidate `dc9b40357e8182ca6c6bf9ef3a151f1525cf1ee76413efdc239cdeb06ae064ef`
- Bytes/items: `24552/23` → `24544/23`; deduplicated increment `1`
- Quality: exact `0→0`, all-gold `False→False`, precision `0.000000000000→0.000000000000`, full tokens `6589→6587`

### D03 — `Keyword`

- Entity: `000000080192fd921aa31f6a7ea4013d`
- Fragment: `000000080192fd921aa31f6a7ea4013d00000000`, original rank `201`
- Exact matched question identifier: `keyword`
- Path: `DBContexts/HRIS/DBContext.Core/Entities/Employee/ContractLabor.cs`
- Source SHA-256: `24b20482aef1770634910d519622edbbbd0610b3a5fee1854bba06a8f7ba748d`
- Original fragment range: bytes `[4290,4325)`, lines `95-95`
- Accepted uncovered prefix pieces after same-`(path,SHA256)` C0 clipping: `[4290,4325)`
- Pack SHA-256: C0 `f33f0be26e8c9b8e127017b0858304ab4adb3b857eb8df1f125cea154de5b625` → candidate `5bf20d4923820a3a78de761ab796a7f3ac13e65e8cfa54030e238c828f3c1b45`
- Bytes/items: `24575/26` → `24558/26`; deduplicated increment `1`
- Quality: exact `0→0`, all-gold `False→False`, precision `0.000000000000→0.000000000000`, full tokens `7185→7164`

### D04 — `EmployeeUpdateInfo`

- Entity: `0000013ea49089b8bd16d79b7d3f2b3f`
- Fragment: `0000013ea49089b8bd16d79b7d3f2b3f00000000`, original rank `119`
- Exact matched question identifier: `employeeupdateinfo`
- Path: `Services/HRIS/Service.Core/Executes/Employees/Employees/EmployeeCommand.cs`
- Source SHA-256: `9e773b9904d87877f6898abe551171f2549c8b89afc9545842662b9b79615fe5`
- Original fragment range: bytes `[24119,24525)`, lines `562-573`
- Accepted uncovered prefix pieces after same-`(path,SHA256)` C0 clipping: `[24119,24525)`
- Pack SHA-256: C0 `a0e3620f8c81d31550ba3996126dc57875005dec7213a8db4c36231d419542c3` → candidate `7d458e17f4ef3e264aea4264a30300fc5ab24ca3e4a2409337ab62edbde0fd18`
- Bytes/items: `24556/24` → `23864/24`; deduplicated increment `1`
- Quality: exact `0→1`, all-gold `False→True`, precision `0.000000000000→0.017013074086`, full tokens `6303→6143`

## Scoring and frozen gates

Gold was read only by the separate scorer after all replay outputs were fixed. Fresh C0 scoring exactly reproduces Phase 3: 5/25 exact spans, 2 all-gold cases, macro precision `0.01582275149517105`, mean full tokens `6609.333333333333`.

| Metric | C0 | Candidate | Delta / ratio |
|---|---:|---:|---:|
| All-gold cases | 2 | 3 | +1 (D04) |
| Exact spans | 5 | 6 | +1 |
| Macro precision | 0.01582275149517105 | 0.017240507669045228 | +0.0014177561738741781 |
| Mean full tokens | 6609.333333333333 | 6594.083333333333 | 0.9976926568489005x |
| Total tokens | 79312 | 79129 | -183 |
| Total bytes | 294760 | 294043 | -717 |
| Integrity errors | 0 | 0 | 0 |

| Frozen gate | Result |
|---|---|
| `D04_all_gold` | PASS |
| `D11_all_gold` | PASS |
| `no_C0_all_gold_loss` | PASS |
| `total_exact_non_regression` | PASS |
| `macro_precision_non_regression` | PASS |
| `mean_tokens_le_1_10x` | PASS |
| `zero_hash_range_utf8_content_cap_gap_errors` | PASS |
| `zero_metadata_pool_identity_errors` | PASS |
| `no_source_index_model_mutation_outside_documented_private_caches` | PASS |
| `git_unchanged_and_no_staged_files` | PASS |

D04's single gold span `[24119,24525)` is exactly covered by the selected `EmployeeUpdateInfo` fragment prefix. D11 remains byte-identical and all-gold. No C0 all-gold case was lost. D01 and D03 changed under the same generic policy but did not alter exact coverage; both reduced bytes/tokens.

## Invalid-run preservation

`invalid-run-1/` contains the complete first packs, ledgers, `RUN-D04.json`, `SCORES.json`, `GATES.json`, `RESULT.json`, `REPORT.md`, logs, input seal, corrected-code comparison inputs, and original `ARTIFACTS.sha256`/hash. `INVALID-LABEL.json` and `INVALID_IMPLEMENTATION.md` explicitly classify it as **INVALID_IMPLEMENTATION** with `quality_evidence: false`. The original external report is copied to `invalid-run-1/AUTHORITATIVE-REPORT.md`; its hash and the original artifact manifest were verified at preservation time.

## Mutation, resources, and scorer operation

- Protected payload/stat snapshots before and after the corrected replay are preserved under `audit/`.
- Zero payload additions/removals/changes in the Phase 3 private corpus/index, Phase 3 private model, original v2 corpus/index/model, frozen cases, C0 packs/traces, reviewed binary bundle, or metadata exporter directory. No private-cache exception was needed.
- Git worktree snapshots are unchanged and no files are staged. The research worktree's pre-existing uncommitted direct-file changes remain untouched.
- The unchanged sealed scorer expects legacy snapshot filenames. Before its only invocation, byte-identical corrected snapshots were copied to `audit/protected-before-metadata.json` and `audit/protected-final.json`; `audit/SCORER-PATH-ALIGNMENT.json` records this operational path alignment. No scorer code, metric, constant, or gate changed, and no failed score attempt occurred.
- Corrected replay: wall `0.56 s`, user `0.51 s`, system `0.05 s`, peak RSS `50,392 KiB`, exit 0.
- Corrected score: wall `4.25 s`, user `4.11 s`, system `0.27 s`, peak RSS `46,860 KiB`, exit 0.
- Host load/memory/pressure/process receipt: `audit/host-before-corrected-replay.txt`. No model download or index build occurred.

## Artifacts and next action

Key evidence: `INPUTS.sha256`, `SEALED-INPUTS.json`, `metadata/stored-metadata.jsonl`, `RUN-D04.json`, `packs/C0/`, `ledgers/`, `SCORES.json`, `GATES.json`, `RESULT.json`, `scores/token-chunks/`, `audit/`, `logs/`, and `ARTIFACTS.sha256`. The invalid first run remains separately readable under `invalid-run-1/`.

This is an offline KEEP for the single frozen arm only. It does not authorize production port, promotion, deployment, Phase 5/6, or any further arm. The parent may review the preserved evidence and decide the next project-level checkpoint.
