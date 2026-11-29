# C# RAG benchmark v2 — frozen SQL/BOM baseline

Date: 2026-11-26. Workspace: `/home/masis/.cache/zvec-grep/csharp-sql-benchmark-v2-20261126`.

## Verdict

**Baseline valid. All 18 baseline-validity gates pass.** This is not a quality-promotion gate.

The self-contained v2 package contains the SQL-inclusive copied index, 822 corpus source files, the frozen 12-case benchmark with 25 explicit byte-gold spans, the model, binary/runtime bundle, all 12 C0 packs/traces/timings, and reproducible scores.

Actual unchanged-C0 result:

| Metric | Frozen C# v1 C0 | Benchmark v2 C0 |
|---|---:|---:|
| All-gold cases | 1/12 | **2/12** |
| Exact gold spans, union by path/hash | 2/25 | **3/25** |
| Macro precision | .0094574071 | .0123562529 |
| Mean tokens | 6,596.50 | 6,590.42 |
| Delivered bytes | 294,768 | 294,747 |

D09 changes from 0/1 exact and not-all-gold to 1/1 exact and all-gold. D11 remains all-gold. No case regresses. The same v2 packs scored with v1 gold remain at 1/12 all-gold and 2/25 exact, isolating the score change to the BOM erratum.

No ranking, recall, query route, selector, cap, model, production index, daemon, installed binary, or repository was changed. No ranking/recall variant was run.

## Frozen inputs and copy verification

- Frozen v1 cases: `input-v1/csharp-cases.json`, SHA-256 `27626109fe4d2bf02beec474809424bbd58dd5a2b709263c6dde0926a4a9c311`.
- Benchmark v2 cases: `frozen/csharp-cases-v2.json`, SHA-256 `e4013b880a5c9f8ef350d9287bcd209d74d2f8e788ba22a59e8e07ad6a628247`.
- Copied index manifest: `corpus/.zvec-grep/manifest.json`, SHA-256 `43c40bc595562d2b72c7767009d77e20f8735ef76a00ee8806262de209185098`.
- Index generation: `d9bc5400-05b9-404e-a0cc-0fbf167872e9`; formats `["csharp","sql"]`; model `local/potion-code-16m-v2`; device CPU.
- Binary: `bin/zg-6b6f294`, SHA-256 `c09061e08de538904cbdb610c13918175affbea114b621e8aa51dd6f0d34056c`.
- Model weights: `model.safetensors`, SHA-256 `75cf7a6c2171b230ad19b1e7d8e0b1aee86da5a02af8e7cacedd9921d227623c`.
- All 822 corpus source files match the supplied SQL-inclusive corpus byte-for-byte.
- All 990 copied index files matched the supplied index before C0. No rebuild was needed or performed.
- Runtime libraries are staged under `lib/` beside `bin/`, matching the binary's `$ORIGIN/../lib` runpath. No `LD_LIBRARY_PATH` is required.
- The frozen v1 corpus symlink already resolves to a tree containing the two SQL source files; the v1 index excluded them through its format configuration. Thus the v1/v2 source-file sets are identical, while index coverage differs.

`FREEZE-MANIFEST.json` records categorized hashes and sizes. `MANIFEST.sha256` contains 843 frozen entries and verifies with zero failures. `audit/V1-INPUT-HASHES.sha256` preserves v1 hashes separately.

## Gold v2 and errata

`csharp-cases-v2.json` preserves every question, fact, condition, candidate, gap, reviewer field, and source_ref for D01-D12. Each original line span is retained and receives one explicit half-open UTF-8 byte span. The conversion uses physical line starts, moves line 1 past a leading UTF-8 BOM, excludes indentation, and excludes trailing spaces/tabs/CR/LF, matching the existing content-byte grading convention.

The audit found exactly two changed gold ranges versus v1:

| Case | Source | Lines | v1 bytes | v2 bytes | Reason |
|---|---|---:|---:|---:|---|
| D09 | `DB/Views/EmployeeBaseViews.sql` | 1..10 | `[0,857)` | `[3,857)` | `D09-BOM-001`: exclude 3-byte BOM |
| D12 | `DB/Store/sp_UpdateOrgTotalEmployee.sql` | 1..95 | `[0,2980)` | `[3,2980)` | `D12-BOM-001`: exclude 3-byte BOM |

The parent explicitly approved the second D12 erratum after the audit discovered its first-line BOM. All other 23 gold spans are unchanged. The source bytes and source_ref hashes are unchanged. `audit/gold-audit.json` records the exact two-item diff and confirms non-gold case content preservation.

Synthetic negative cases D13-D16 are outside the 12-case C# RAG baseline and have no corpus source bytes from which to compute explicit gold. They remain untouched in `input-v1/csharp-cases.json`; v2 contains D01-D12 only.

## Unchanged G1K4 C0

Each case used the same CLI and policy environment as the supplied SQL-index-v2 replay script:

```text
zg <question> --fuse --limit 50 --preview short --trace --mode direct --refresh off --color never
```

```text
ZVEC_RAG_FRAGMENT_FLOW=1
ZVEC_RAG_FRAGMENT_RELEVANCE=1
ZVEC_RAG_RANK_RRF_ONLY=1
ZVEC_RAG_FRAGMENT_SELECT_RANK_ONLY=1
ZVEC_RAG_BYTE_BUDGET=24576
ZVEC_RAG_ITEM_BUDGET=64
ZVEC_RAG_BUDGET_SELECT=1
ZVEC_GREP_MODEL_CACHE=<workspace>/model-cache
ZVEC_GREP_DEVICE=cpu
```

Inherited `ZVEC_RAG_*`, `ZVEC_GREP_OBSERVABILITY*`, and `LD_LIBRARY_PATH` were removed before applying the policy environment, exactly as in the supplied runner. The working directory was the copied `corpus/`. Full per-case command arrays and timings are in `RUN-C0.json`.

## Pack validation and no-drift evidence

All 12 packs pass:

- `status == "ok"`;
- zero gaps;
- valid source SHA-256, byte bounds, UTF-8, and exact source/content equality for every item;
- at most 64 items;
- at most 24,576 delivered content bytes.

Totals: 304 items and 294,747 bytes. Per-case details are in `audit/pack-validation.json`.

Every v2 pack is **byte-identical** to the prior SQL-index-v2 C0 pack. Trace JSONL emission order differs on tied scores, but the sorted JSONL rows are identical for all 12 cases. See `audit/pack-parity.json` and `audit/trace-comparison.json`.

D09's delivered SQL item is exactly bytes `[3,857)`, 854 content bytes, matching v2 gold. Scoring uses the existing `score_arms.score_pack` union-by-`(relative_path, source_sha256)` exact-containment method without modification. Recomputed v1 scores and the prior v2-with-v1-gold scores are identical to the prior receipts.

## Per-case result

| Case | v1 exact | v2 exact | v1 all-gold | v2 all-gold |
|---|---:|---:|---|---|
| D01 | 0 | 0 | no | no |
| D02 | 0 | 0 | no | no |
| D03 | 0 | 0 | no | no |
| D04 | 0 | 0 | no | no |
| D05 | 0 | 0 | no | no |
| D06 | 0 | 0 | no | no |
| D07 | 0 | 0 | no | no |
| D08 | 1 | 1 | no | no |
| D09 | 0 | **1** | no | **yes** |
| D10 | 0 | 0 | no | no |
| D11 | 1 | 1 | **yes** | **yes** |
| D12 | 0 | 0 | no | no |

## Resource context

One C0 measurement run was performed. Summed per-case time: 41.17 s wall, 33.98 s user, 7.85 s system. Maximum per-process RSS: 434,764 KiB. The host was loaded (load average about 2.0-3.1) and swap was effectively full before and after (23 GiB used; free swap 5.4 MiB before and 62 MiB after). Memory availability remained about 5 GiB. CPU/memory/IO pressure, affinity, load, free memory, disk, vmstat, and top processes are retained in `audit/host-before-c0.{json,txt}` and `audit/host-after-c0.{json,txt}`. Single-run timing uncertainty is therefore explicit.

## Failures, limitations, and resolutions

1. **Initial copied-binary packaging failure:** the lone binary could not resolve `libzvec_c_api.so`. Resolved by staging `libzvec_c_api.so` and `libonnxruntime.so.1` in `lib/` beside `bin/`. The copied binary then reported `0.3.0-rc.3`; no `LD_LIBRARY_PATH` was used.
2. **D12 gold conflict:** actual bytes revealed a second first-line BOM. The parent approved `D12-BOM-001`; exactly two gold start offsets change, both `0 -> 3`.
3. **Internal Proxima cache mutation:** reading the copied index changed `index/fragments_bf8b/0/embedding.index.5.proxima`. The pre-run 990-file hash proof is retained in `evidence/pre-run-copy-verification.json` and `evidence/index-files-before-c0.sha256`. The manifest and all 822 sources are unchanged; all packs remain byte-identical. No rebuild was performed.
4. **Model marker metadata mutation:** model loading rewrote ctime values in the copied `.zvec-grep-artifacts-*.complete` marker. The post-run marker is retained as `evidence/model-artifact-marker-after-c0.complete`; the frozen copy was restored byte-for-byte, with a restore source at `evidence/model-artifact-marker-frozen.complete`. Model weights and tokenizer payload hashes never changed.
5. **Trace ordering:** raw trace bytes differ because tied rows are emitted in a different order. Sorted rows are identical for every case; pack bytes are identical.
6. **Manifest provenance path:** the copied index manifest retains the original build `recordedPath`. Runtime used only the workspace copy; this is provenance, not a runtime dependency.
7. **Quality remains low:** 2/12 all-gold and 3/25 exact establish a valid baseline only. D04, D07, D10, and D12 are not all-gold. No promotion claim is made.

## Exact reproduction

Run from the frozen workspace. Input verification occurs before the binary is executed because the runtime may rewrite the model marker and one internal index cache file.

```bash
WS=/home/masis/.cache/zvec-grep/csharp-sql-benchmark-v2-20261126
cd "$WS"

# Verify the frozen package before runtime mutation.
sha256sum -c MANIFEST.sha256

# One unchanged C0 run; overwrites packs/traces/logs with a fresh reproduction.
python3 scripts/run_c0.py

# Offline scoring with explicit v2 gold and v1 comparisons.
python3 scripts/score_c0.py

# Pack/input/no-drift validation and baseline-validity gates.
python3 scripts/validate_baseline.py

# Restore only mutable model metadata, then re-check the frozen package.
REL=model2vec/minishlab--potion-code-16M-v2/e9d2a44ca6a05ac6685f3b23709ea57eb7352d5b/.zvec-grep-artifacts-7db565dd4d3a5969b4c61568.complete
cp "evidence/model-artifact-marker-frozen.complete" "model-cache/$REL"
sha256sum -c MANIFEST.sha256
```

Expected score summary: v1 `1/12` all-gold and `2/25` exact; v2 `2/12` all-gold and `3/25` exact; D09 and D11 all-gold; zero integrity errors. `GATES.json` must have `"pass": true`.

## Artifact map

- `frozen/csharp-cases-v2.json` — frozen v2 cases and explicit byte gold.
- `FREEZE-MANIFEST.json`, `MANIFEST.sha256` — categorized input/model/binary/script hashes.
- `corpus/`, `model-cache/`, `bin/`, `lib/` — self-contained runtime inputs.
- `packs/csharp/C0/`, `traces/csharp/C0/`, `logs/`, `RUN-C0.json` — C0 evidence.
- `scores/SUMMARY.json`, `scores/c0-v1.json`, `scores/c0-v2-explicit-gold.json`, `scores/c0-v2-v1-gold-counterfactual.json` — scores.
- `GATES.json` — baseline-validity verdict, not quality promotion.
- `audit/` — gold, copy, pack, trace, post-run input, host, and manifest checks.
- `evidence/` — preserved v1 packs/scores, prior C0 replay, and pre-run hash proofs.
- `SUBAGENT-RESULT.md` — authoritative worker result and acceptance report.
