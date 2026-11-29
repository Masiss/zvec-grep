# Anchorless RAG cases — why the 24 KiB pack carries no answering bytes

Read-only evidence for zvec-grep. No file under `/home/masis/src` was modified,
nothing was rebuilt or reindexed, no default changed, no commit/push/deploy.
All artifacts are under `/home/masis/.cache/zvec-grep/anchorless-analysis-20261128/`.

- Binary: `/home/masis/.cache/zvec-grep/rag-arch-20261128/target/release/zg`
  (zg 0.3.0-rc.3), **sha256 `266426e18f379bf51575befcabe6fd0d29cbe527580abbb6a4bc1917b5726871`**
- Corpora (frozen, untouched):
  - rust `/home/masis/.cache/zvec-grep/h3r10-index-fix-20261127/corpus-v2`
    (manifest sha256 `2e288c8c5e414fbe5f2adac06d47ba7bbb017b123a0fd27329403dd18212e15a`)
  - csharp `/home/masis/.cache/zvec-grep/rag-phase5-heldout-eval-20261127/work/csharp-corpus`
    (manifest sha256 `a58497c5870f6a4bfa1d6516da0b4774a7da8eb1389842a38f90e92d27f14ace`)
- Interpreter/scorer: `/home/masis/.cache/zvec-grep/h3r10-index-fix-20261127/run_quality.py`
  (`score(case, pack, corpus_root, 'v3.1')`, EXPECTED v3.1 `d4c7362b…`)
- `/home/masis/.cache/zvec-grep/holdout-l2-20261128` was not read, written or referenced.

## Environment (identical for all 19 runs)

Frozen `configuration.base_environment` from `PREFLIGHT-v3.1.json`:
`ZVEC_GREP_DEVICE=cpu`, `ZVEC_RAG_FRAGMENT_FLOW=1`, `ZVEC_RAG_FRAGMENT_RELEVANCE=1`,
`ZVEC_RAG_RANK_RRF_ONLY=1`, `ZVEC_RAG_FRAGMENT_SELECT_RANK_ONLY=1`,
`ZVEC_RAG_BYTE_BUDGET=24576`, `ZVEC_RAG_ITEM_BUDGET=64`, `ZVEC_RAG_BUDGET_SELECT=1`,
plus the requested `ZVEC_RAG_TARGETED_EVIDENCE=1` and `ZVEC_RAG_ANSWERABILITY_RESERVE=1`,
plus `ORT_DYLIB_PATH=/home/masis/.local/lib/libonnxruntime.so.1`,
`LD_LIBRARY_PATH=/home/masis/.cache/zvec-grep/rag-answerability-20261128/port/lib`,
`ZVEC_GREP_OBSERVABILITY=1`, the per-split `ZVEC_GREP_MODEL_CACHE` from the preflight,
and a per-case isolated `HOME`/`TMPDIR`/`ZVEC_GREP_HOME` under
`runs/<cohort>/<case>/`. Each run reused the existing index (`--refresh off`, `--mode direct`).
Both corpus manifests are byte-identical to the preflight hashes above, no
reindex was performed and no model file was written. Operational side effect
(disclosed, not a semantic change): the engine touched the existing Proxima
embedding cache `…/.zvec-grep/index/fragments_bf8b/0/embedding.index.5.proxima`
in each corpus (mtime; 2 files). This is the operational cache noted in earlier
sessions; its bytes were not compared before/after.

## Method

Per case, one run:

```
zg --hybrid "<question>" --fuse --limit 200 --preview short --trace \
   --mode direct --refresh off --color never
```

with `ZVEC_RAG_EVIDENCE_PACK_FILE=<case>/pack.json` (the 24 KiB pack) and
`ZVEC_DISCOVERY_TRACE_FILE=<case>/trace.jsonl` (the per-stage candidate dump).

- `pack_bytes` = sum of delivered item content bytes from `run_quality.score()`
  (`raw_bytes`; `delivered_union_bytes` equals it for this fragment surface).
- "gold delivered" = any pack item `relative_path ∈ source_refs[].path`.
- **Pool rank:** stdout `trace:` lines are emitted only for delivered items
  (verified: 23–64 trace lines = 23–64 printed items), so the candidate pool
  cannot be enumerated from stdout under the byte budget. The same per-candidate
  `trace` JSON is emitted for every ranked fragment by the engine's stage
  dumper (`ZVEC_DISCOVERY_TRACE_FILE`, `stage=ranked`), which is what is parsed
  here. Two ranks are recorded per case:
  - **best pool rank** = the `rank` field = position in the fragment-ranked pool
    (this is the order the selector consumes: `ZVEC_RAG_FRAGMENT_SELECT_RANK_ONLY=1`);
  - **best fusion rank** = `trace.fusion.rank` = RRF fusion position before
    fragment ranking.
  `--limit 200` produced pools of 1291–2785 fragments over 192–597 distinct
  paths per case, so "the pool" is the whole ranked fragment list of that run;
  "top-200" below means pool rank ≤ 200, a stricter reading.
- Denominator for assertions is the case's `semantic_assertions` from the
  frozen case object (B64 cases from `cases-cache.json`, H1/H2/H3 from
  `benchmark-holdout{,2,3}.json`); the scorer used the source_refs spans.
- All 19 runs exited `rc=0`, every pack scored with **no integrity errors**
  (byte bounds, content and SHA checks all clean).

## Cohort

"Anchorless" = the question contains no `*.rs`/`*.cs` file name (regex on the
question text). 8 of the 19 `wrongfile.json` entries qualify:

- `B64/rust14` (rust) — gold `clap_builder/src/parser/error.rs` — "How do unwrap and fmt each implement their behavior? Describe the key operations in each method."
- `B64/rust18` (rust) — gold `examples/typed-derive/foreign_crate.rs` — "How does fmt work? Explain the key operations in its implementation."
- `B64/rust20` (rust) — gold `clap_complete/examples/dynamic.rs` — "How does command work? Explain the key operations in its implementation."
- `B64/rust22` (rust) — gold `examples/tutorial_builder/04_02_validate.rs` — "For the examples/tutorial_builder/04 02 validate example, how does main work? Explain the key operations in its implementation."
- `B64/rust30` (rust) — gold `examples/escaped-positional.rs` — "For the examples/escaped-positional example, how does main work? Explain the key operations in its implementation."
- `H2/SR16` (rust) — gold `clap_builder/src/builder/arg_group.rs` — "How does arg handle its inputs and produce its result?"
- `H3/TR09` (rust) — gold `clap_builder/src/util/any_value.rs` — "How does of handle its inputs and produce its result?"
- `H3/TC15` (csharp) — gold `Webs/HRM/Controllers/Setting/CbController.cs` — "How does Cb handle its inputs and produce its result?"

The other 11 entries (rust23, rust25, rust31, HR07, HR20, HR23, HC20, HC22,
SC23, SC24, TR17) are the anchor-bearing control.

## Per-case result (24 KiB pack, `--limit 200`)

| cohort | case | split | anchorless | pack_bytes | pack_items | gold delivered | delivered gold path | best pool rank | best fusion rank | gold in pool (frags) | assertions | class |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| B64 | rust14 | rust | yes | 24528 | 34 | no | — | 38 | 38 | yes (5) | 0/4 | pool-but-not-delivered |
| B64 | rust18 | rust | yes | 24552 | 40 | no | — | 433 | 436 | yes (2) | 0/2 | pool-but-not-delivered |
| B64 | rust20 | rust | yes | 24544 | 35 | no | — | — | — | no (0) | 0/2 | no-pool |
| B64 | rust22 | rust | yes | 23988 | 23 | no | — | 67 | 67 | yes (1) | 0/2 | pool-but-not-delivered |
| B64 | rust23 | rust | no | 24572 | 33 | yes | examples/tutorial_derive/04_02_parse.rs | 262 | 261 | yes (1) | 2/2 | delivered-and-scored |
| B64 | rust25 | rust | no | 24478 | 32 | no | — | 180 | 184 | yes (1) | 0/2 | pool-but-not-delivered |
| B64 | rust30 | rust | yes | 24538 | 29 | no | — | 630 | 629 | yes (1) | 0/2 | pool-but-not-delivered |
| B64 | rust31 | rust | no | 24489 | 38 | yes | clap_complete_nushell/examples/sub_subcommands.rs | 315 | 323 | yes (1) | 2/2 | delivered-and-scored |
| H1 | HR07 | rust | no | 24415 | 28 | yes | clap_derive/src/derives/into_app.rs | 1266 | 1243 | yes (1) | 4/4 | delivered-and-scored |
| H1 | HR20 | rust | no | 24377 | 32 | yes | clap_derive/src/dummies.rs | 628 | 633 | yes (2) | 0/4 | delivered-but-wrong-span |
| H1 | HR23 | rust | no | 24131 | 64 | yes | clap_builder/src/error/mod.rs | 57 | 57 | yes (51) | 0/4 | delivered-but-wrong-span |
| H1 | HC20 | csharp | no | 24549 | 52 | yes | Services/HRIS/Service.Core/Executes/General/Organizations/OrganizationManyTree.cs | 449 | 443 | yes (7) | 4/4 | delivered-and-scored |
| H1 | HC22 | csharp | no | 24331 | 30 | yes | Services/HRIS/Service.Core/Executes/General/Warehouses/WarehouseCommand.cs | 460 | 452 | yes (3) | 4/4 | delivered-and-scored |
| H2 | SR16 | rust | yes | 24234 | 38 | no | — | 232 | 227 | yes (20) | 0/4 | pool-but-not-delivered |
| H2 | SC23 | csharp | no | 24570 | 39 | yes | Services/HRIS/Service.Core/Executes/General/CbGlones/CbGloneMany.cs | 848 | 851 | yes (3) | 0/4 | delivered-but-wrong-span |
| H2 | SC24 | csharp | no | 24261 | 35 | yes | Services/HRIS/Service.Core/Executes/General/Procedures/ProcedureCommand.cs | 558 | 556 | yes (2) | 4/4 | delivered-and-scored |
| H3 | TR09 | rust | yes | 24572 | 39 | no | — | 698 | 675 | yes (13) | 0/4 | pool-but-not-delivered |
| H3 | TR17 | rust | no | 24377 | 32 | yes | clap_derive/src/dummies.rs | 628 | 633 | yes (2) | 4/4 | delivered-and-scored |
| H3 | TC15 | csharp | yes | 24576 | 61 | no | — | 71 | 70 | yes (4) | 0/4 | pool-but-not-delivered |

Class counts:

| group | n | no-pool | pool-but-not-delivered | delivered-but-wrong-span | delivered-and-scored | assertions |
|---|---|---|---|---|---|---|
| anchorless | 8 | 1 | 7 | 0 | 0 | 0/24 |
| control | 11 | 0 | 1 | 3 | 7 | 24/38 |

Pack sizes stay inside the caps in every case (`pack_bytes` 23988–24576, items
23–64; `run_quality` reports no `item cap`/`byte cap` error).

## Answers

### 1. Acquisition or selection?

By the question's own definition (gold absent from the depth-200 pool =
acquisition; present but not delivered = selection):

- **7/8 anchorless cases are a selection/budget failure, not an admission
  failure.** A gold-path fragment is in the candidate pool for rust14 (rank 38),
  rust18 (433), rust22 (67), rust30 (630), SR16 (232), TR09 (698), TC15 (71),
  and none of those seven is delivered.
- **1/8 is a genuine acquisition hole at depth 200:** rust20
  (`clap_complete/examples/dynamic.rs`) has 0 gold-path fragments in a
  1340-fragment / 192-path pool. Re-run at `--limit 800` with this binary
  (`runs/B64/rust20-deep800/`): pool 2819 fragments / 277 paths, gold first
  appears at pool rank 1297 (fusion rank 1287), still not in the pack —
  consistent with the earlier phase-4a deep check (1297 at limit 800). The file
  is therefore indexed and retrievable, but not at depth 200.

Important qualification: "present in the pool" is not the same as "reachable
inside the 24 KiB budget". See §3: a rank-prefix replay shows the budget is
consumed before the gold fragment in 7/7 pool cases, and only **3/8**
anchorless gold fragments (rust14 38, rust22 67, TC15 71) are inside the
top 200 fragments (SR16 at 232 is just outside; rust18/rust30/TR09 at 433/630/698).
So the operative cause is *rank position under a 24 KiB budget*, not a selector
that ignores an available candidate, and not pool absence.

### 2. Which question signals correlate with the anchorless failures?

Mechanical counts over the frozen questions (details in `analysis.json`):

| signal | anchorless (n=8) | control (n=11) |
|---|---|---|
| explicit `*.rs`/`*.cs` file name | 0 / 8 | 11 / 11 |
| path-like token (`…/…`) | 2 / 8 | 2 / 11 |
| backticked identifier | 0 / 8 | 0 / 11 |
| camelCase or snake_case token | 1 / 8 *(the `_` in `tutorial_builder`)* | 9 / 11 |
| implementation verb (implement/handle/produce/explain/describe/work) | 8 / 8 | 10 / 11 |
| multi-hop wording (` and ` / ` each ` / two `?`) | 4 / 8 | 0 / 11 |
| word "example" | 2 / 8 | 2 / 11 |
| has a subject word after does/do/is/are | 8 / 8 | 9 / 11 |
| mean chars / words / engine query terms | 79.6 / 12.5 / 11.0 | 79.4 / 11.8 / 9.4 |

Read literally: the anchorless group is not longer or vaguer. Its
non-tautological differences are (a) **no file token at all**, (b) **more
multi-clause phrasing** (4/8 vs 0/11), and (c) **bare lowercase symbol subjects**
(`unwrap`, `fmt`, `command`, `main`, `arg`, `of`) instead of a camel/snake
identifier (1/8 vs 9/11). The control group shows the current targeted-evidence
selection works when the question carries a file name (7/11 fully answered).

### 3. How much budget is left when the gold fragment's turn comes?

Replay of the baseline selector the engine actually uses under
`ZVEC_RAG_FRAGMENT_SELECT_RANK_ONLY=1` (rank order, 24 KiB cap, same-file
overlap clipping; no targeted/answerability layers), over the same `ranked`
pool (`accounting.py`, `accounting.json`):

| case | gold pool rank | bytes used by fragments ranked before gold | gold fragment bytes | room left | rank-prefix would fit? |
|---|---|---|---|---|---|
| rust14 | 38 | 24491 | 272 | 85 | no |
| rust18 | 433 | 24570 | 307 | 6 | no |
| rust20 | — (not in pool) | — | — | — | — |
| rust22 | 67 | 24562 | 471 | 14 | no |
| rust30 | 630 | 24576 | 1006 | 0 | no |
| SR16 | 232 | 24574 | 268 | 2 | no |
| TR09 | 698 | 24572 | 93 | 4 | no |
| TC15 | 71 | 24567 | 226 | 9 | no |

The gold fragment is not skipped by a policy quirk: in every pool case the
24 KiB budget is exhausted by higher-ranked fragments before its rank is
reached. This also rules out "the answerability reserve is the culprit" as a
sufficient explanation; an ablation with `ZVEC_RAG_ANSWERABILITY_RESERVE`
removed (`ablation-no-reserve.json`) still delivered no gold path in the four
cases tested (rust14, rust22, SR16, TC15), and the replay agrees.

The lever therefore has to move the gold fragment **up in rank** (to roughly
the first ~20–60 fragments that the 24 KiB budget holds) or enlarge the
budget/recall depth. `rust14` (rank 38), `rust22` (67) and `TC15` (71) are
closest; `rust18`, `rust30`, `TR09` are hundreds of ranks away.

### 4. Smallest engine-side signal that would have admitted the gold fragment

All counts below are **presence on a gold-path fragment in this run**, not a
tested admission policy. Coverage ≠ correctness: none of these signals was
implemented, none was measured for precision or regressions, and a signal that
fires on the gold file may fire on many others.

| candidate signal | anchorless cases covered | detail |
|---|---|---|
| "question names an identifier that occurs only in file X" — literal whole-word occurrence | **0 / 8** | every subject word occurs in 8–203 corpus files (TC15 `Cb` 8, rust14 `unwrap` 115, rust22/rust30 `main` 122, SR16 `arg` 203) |
| …restricted to **definition sites**, unique in corpus | **2 / 8** | rust14 (`fn unwrap` only in `parser/error.rs`), TC15 (`Cb` defined only in `CbController.cs`) |
| …definition site in ≤5 corpus files including gold | **3 / 8** | + SR16 (`arg`, 5 files) |
| "gold file carries ≥2 of the question's terms in one function body" | **4 / 8** | rust14 3/13, rust22 4/15, SR16 4/9, TC15 2/8 matched terms in the best gold fragment |
| "a gold-path token (≥3 chars) appears in the question" | **3 / 8** | rust22 (`examples`,`builder`,`tutorial`,`validate`), rust30 (`examples`,`escaped`,`positional`), SR16 (`arg`) |
| union of the two term/path signals | **5 / 8** | misses rust18, rust20, TR09 |
| "question subject is a definition-site symbol in the gold file" | **8 / 8 present, weakly discriminating** | `main` is defined in 108 files, `fmt` 28, `command` 7, `of` 7 → not an identifier of file X |
| engine's existing symbol/definition bonus fires on a gold fragment | **5 / 8** | measured with `ZVEC_RAG_RANK_RRF_ONLY` off (aux run): symbol_match `tokens`, bonus 0.029–0.041, `definition_bonus` 0 in all 19+8 runs; misses rust20, TR09 (`of` is 2 chars, below the engine's `informative()` ≥3 filter), TC15 |

The engine already computes the closest cheap signal — a definition/symbol
match in `QueryFeatures::symbol_bonus_with` — but (a) the frozen base
environment sets `ZVEC_RAG_RANK_RRF_ONLY=1`, which zeroes symbol and definition
bonuses, (b) even when enabled it fires on only 5/8 gold fragments and yields
≤0.041 score, (c) the selector is rank-only, so the bonus can only help by
changing the upstream rank, and (d) it cannot separate `main`/`fmt`/`of` from
their many other occurrences. A definition-site signal phrased as "the question
subject is a symbol defined here" is present in 8/8 but is only file-unique in
2/8.

Nothing measured here supports a single cheap signal as sufficient. The
best-supported, smallest-scope observation is the 4/8 term-coverage /
3/8 path-token pair (5/8 union), with the caveat above.

### 5. Diagnostic side-runs (not part of the official table)

- `aux-symbol.json` — same 8 anchorless runs with `ZVEC_RAG_RANK_RRF_ONLY`
  removed. This changes the whole relevance blend, not only the symbol bonus,
  so it is not a clean single-variable test. It delivered
  `CbController.cs` for TC15, but still **0/4 assertions** (wrong span), and
  delivered no gold path for the other seven. TC15's symbol signal did not fire
  (symbol_match `none`, coverage 0) because the question's only discriminative
  token is `Cb` (2 chars), which both the term list and `informative()` drop.
- `ablation-no-reserve.json` — the 4 "closest" cases with
  `ZVEC_RAG_ANSWERABILITY_RESERVE` removed: no gold path delivered, 0 assertions.

## Exact commands / scripts (kept here)

- `probe.py` — the 19 runs; writes `results.json` and
  `runs/<cohort>/<case>/{pack.json, trace.jsonl.gz, stdout.txt, stderr.txt}`.
- `analysis.py` — question signals and per-case candidate-signal coverage
  (`analysis.json`; corpus reads only).
- `accounting.py` — rank-prefix budget replay (`accounting.json`).
- `aux_symbol.py` — RRF_ONLY-off diagnostic (`aux-symbol.json`).
- `ablation_no_reserve.py` — answerability-reserve-off diagnostic
  (`ablation-no-reserve.json`).
- `run.sh` — environment + one representative invocation + script order.

Representative invocation (all runs use the frozen base environment, the two
extra flags, isolated HOME/TMPDIR/ZVEC_GREP_HOME and per-case pack/trace paths):

```
env -i PATH=/usr/local/bin:/usr/bin:/bin LANG=C.UTF-8 LC_ALL=C.UTF-8 \
  HOME=<case>/home TMPDIR=<case>/tmp ZVEC_GREP_HOME=<case>/zg-home \
  ORT_DYLIB_PATH=/home/masis/.local/lib/libonnxruntime.so.1 \
  LD_LIBRARY_PATH=/home/masis/.cache/zvec-grep/rag-answerability-20261128/port/lib \
  ZVEC_GREP_OBSERVABILITY=1 ZVEC_GREP_MODEL_CACHE=<preflight per-split cache> \
  ZVEC_GREP_DEVICE=cpu ZVEC_RAG_FRAGMENT_FLOW=1 ZVEC_RAG_FRAGMENT_RELEVANCE=1 \
  ZVEC_RAG_RANK_RRF_ONLY=1 ZVEC_RAG_FRAGMENT_SELECT_RANK_ONLY=1 \
  ZVEC_RAG_BYTE_BUDGET=24576 ZVEC_RAG_ITEM_BUDGET=64 ZVEC_RAG_BUDGET_SELECT=1 \
  ZVEC_RAG_TARGETED_EVIDENCE=1 ZVEC_RAG_ANSWERABILITY_RESERVE=1 \
  ZVEC_RAG_EVIDENCE_PACK_FILE=<case>/pack.json \
  ZVEC_DISCOVERY_TRACE_FILE=<case>/trace.jsonl \
  /home/masis/.cache/zvec-grep/rag-arch-20261128/target/release/zg \
  --hybrid "<question>" --fuse --limit 200 --preview short --trace \
  --mode direct --refresh off --color never
```

## Evidence files and hashes

| file | sha256 |
|---|---|
| results.json | `2c493c75d853dc8fad9c71b4605a1dd9fedbffdae86f39b72da2be29c0700a36` |
| analysis.json | `7a0cd02dd205a3ddd78b1c4d3d66a412f10b94794254dfa1049ab5d2592cb112` |
| accounting.json | `2225085934ec08f531475590a2d6236e819123f5e6d0730027a083d8219f030b` |
| aux-symbol.json | `78600e41909cb9fb47cdd039eac592cb7afd3319797145c34a5c9a1cd5ffe7bb` |
| ablation-no-reserve.json | `20c0a1a5e79ca976937b2bd9c97b73281f101816d331e520dffea0170e5c72e4` |
| probe.py | `f49b8a103e6c0ad78bae5235b7b9f0a511a08d34f3d4ee58b29f917551a431a8` |
| analysis.py | `58aa0b92a3d32dd7b232062dc4126d9987add2cd048f552fd4ef1464e45f2888` |
| accounting.py | `c08410426087c6ab8713a5c3fb6e66c949f2bfab7cf49fc55421529f73c10858` |
| aux_symbol.py | `002aa3e891a4645e9496e5a8d1599daa30e35d0ba1094ecbc12e2d3417a40e8b` |
| ablation_no_reserve.py | `13f27d23e8eaeec400482f5f751291f066182a62ebf20573ae157365f46824b1` |
| run.sh | `eda78340bdc51725b5bf4c8575bd4f2a717ebacbc392860254a1dbc28dcc6f18` |

Per-case pack sha256 and pool cardinality are in `results.json`
(`pack_sha256`, `pool_fragments`, `pool_paths`, `gold_pool_with_gold_span`).
Spot cross-check: HR20 and TR17 share the same question ("In dummies.rs, how
does the surrounding code produce its result?") and have the identical pack
sha256 `06ceafad…`.

## Errors

None. All 19 cases completed (`rc=0`), all packs were written, and
`run_quality.score` reported no integrity errors for any pack. No case was
dropped.

## What this does not establish

- **Not production behaviour.** This is a depth-200 probe with a 24 KiB pack,
  not the production/limit-50 surface; the earlier 19-case cohort was measured
  at depth 50 with different packs.
- **Pool ≠ reachable.** The "pool" is the whole fragment-ranked list of the
  `--limit 200` run (1291–2785 fragments); only 3/8 anchorless gold fragments
  are inside its top 200. Treating "present in the pool" as "retrievable" would
  overstate recall; the rank-prefix replay in §3 is the relevant budget test.
- **The rank-prefix replay is a simulation**, not an engine run: it replays
  rank order, the byte cap and same-file overlap clipping from the trace. It
  agrees with the four ablation runs (no gold delivered) but was not validated
  byte-for-byte against the engine.
- **Candidate-signal coverage is presence only.** No signal was implemented,
  scored for precision, or tested for regressions; the "definition-site present
  in gold" signal covers 8/8 but is file-unique in only 2/8.
- **Assertions are literal gold-span checks.** A pack can deliver useful file
  bytes and still score 0/4 (HR20, HR23, SC23, TC15 aux), and
  `SC24` scores 4/4 on 98.8 % gold byte coverage — the metric is not a general
  answer-quality measure.
- **One run per case**, no repeats; ANN/route non-determinism and cross-run
  rank stability were not measured.
- **No root-cause claim for the ranking itself.** Why `unwrap`/`fmt`/`main`
  fragments rank at 38–698 was not investigated; only the consequence (budget
  exhausted first) is established.
- **Binary provenance** rests on the recorded sha256; it was not rebuilt from a
  named commit in this session.
- `aux_symbol.py` removes `ZVEC_RAG_RANK_RRF_ONLY`, which changes the whole
  relevance blend, so it cannot attribute an outcome to the symbol bonus alone.
