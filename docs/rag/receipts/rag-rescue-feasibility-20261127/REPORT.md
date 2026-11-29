# Offline pack-rescue feasibility on benchmark v3.1 (2026-11-27)

Scope: read-only offline analysis on rag worktree `work/recover-rag-evidence-20261126` @ `3178c8f`.
No source, index, model, default, daemon, commit or deployment change.

## Inputs

- Benchmark `benchmark-v3.1.json`, SHA-256 `d4c7362b0e0d852d2c56ba2b61a3b478e542b07c9682c5a369b385ac69e19ae2`.
- Baseline `v31-quality/RESULTS.json`, SHA-256 `c9c4f793106de8467a9e0fb1f19f994ce6e46c60e960cb5df4a2c90dce132951`.
- Baseline packs `v31-quality/<case>/TES.json`, gold `semantic_assertions`/`source_refs` from benchmark, candidate pool = every `context_group_items`/`context_selected` fragment recorded in `v31-quality/<case>/TES.trace.jsonl`.
- Caps and scoring semantics reused verbatim from frozen `run_quality.py`: 64 items, 24576 delivered union bytes, assertion hit = literal inside a gold span and fully covered by the pack union.
- Solver `solver.py` SHA-256 `610ccf39014c3f396bc144bf68d7a05db4ef1b382cad06924cb9ace1d809217d`; verifier `verify.py` SHA-256 `d97608a70439be784ec9026ef73f68bdb2510d840823d410ddc4c8817a91ca00`.
- All 9 under-evidenced v3.1 TES cases; 32 missing assertions total, not 13.

## Method

1. Parse each trace's complete fused candidate pool; every baseline pack item was found in its trace pool.
2. Compute, for each candidate fragment, the set of gold assertions whose literal occurrence lies inside that fragment's recorded `content_range` (no re-windowing, no new fragments).
3. Enumerate candidate subsets that cover all missing assertions (or the maximal recoverable subset); require the final pack to cover at least every assertion hit by TES baseline.
4. Keep the minimum baseline items needed for previously hit assertions; drop the fewest remaining baseline items needed to satisfy caps. Choose the feasible solution with smallest resulting delivered bytes.
5. Rescore every constructed pack with the frozen `run_quality.score(..., version='v3.1')`; all 9 packs had zero integrity errors and the predicted hit vectors.

## Result table

Legend: FULL = all missing assertions recovered; PARTIAL = some recovered; NONE = none recoverable from the recorded pool. Byte costs are delivered union bytes (raw added/dropped fragment sizes in parentheses).

| Case | Baseline hits | Class | Restored assertion indices | Add (path:byte range) | Drop baseline (path:byte range) | Final bytes (delta) | Items | Verified hits |
|---|---:|---|---|---|---|---:|---:|---:|
| H3R03 | 3/5 | FULL | 3,4 | `help_template.rs:8662-9235` (573B) | `usage.rs:6126-7954` (1828B) | 23300 (-1255) | 41 | 5/5 |
| H3R09 | 3/5 | FULL | 0,1 | `doc_comments.rs:290-1719` (1429B) | `src/_faq.rs:0-1861` (1861B) | 24120 (-432) | 38 | 5/5 |
| H3R10 | 1/7 | FULL | 1,2,3,4,5,6 | `env/mod.rs:6088-7599` (1511B); `env/shells.rs:2040-3175` (1135B) | `env/mod.rs:3202-4989` (1787B); `src/_concepts.rs:0-1888` (1888B) | 22803 (-1773) | 37 | 7/7 |
| H3R15 | 3/5 | NONE | — | none | none | 24532 (0) | 34 | 3/5 |
| H3R16 | 2/5 | NONE | — | none | none | 24575 (0) | 35 | 2/5 |
| H3C03 | 0/6 | PARTIAL | 0,4,5 | `Employee04Many.cs:44052-44736` (684B); `Employee04Many.cs:39810-41600` (1790B) | `ReportController.cs:28097-29938` (1841B); `Employee04Many.cs:51819-53643` (1824B) | 23081 (-1484) | 30 | 3/6 |
| H3C05 | 3/6 | FULL | 0,1,2 | `ContractLaborCommand.cs:3395-5243` (1848B) | `Employee04Many.cs:59310-61132` (1822B) | 23286 (-341) | 46 | 6/6 |
| H3C09 | 3/5 | FULL | 0,1 | `CandidateController.cs:7371-7668` (297B) | `ContractLabor.2.2Controller.cs:8672-10512` (1840B) | 23007 (-1543) | 33 | 5/5 |
| H3C11 | 3/9 | FULL | 0,1,2,3,4,5 | `ContractResignController.cs:2810-4552` (1742B); `ContractResignController.cs:4254-6037` (1783B) | `Employee04Many.cs:51819-53643` (1824B); `04_func_EmployeeForSyncHistory.sql:1575-3455` (1880B) | 23205 (-477) | 38 | 9/9 |

Totals across the 7 rescued cases: 24 of 32 missing assertions recoverable (21 full + 3 partial), raw added 12792B, raw dropped 18395B, delivered bytes 219214 -> 211909 (delta -7305). 8 assertions remain unrecoverable: H3R15 2, H3R16 3, H3C03 3.

No case is marked "chưa xác định": the trace records all fused candidates (328-393 per case), all baseline fragments are present in that pool, and the fixed fragment `content_range` rule leaves no hidden deliverable candidate. H3C03's whole-file `range:460-78506` entity is not a deliverable fragment; its recorded `content_range` windows never cover missing indices 1,2,3. Absence therefore means "not recoverable from this pool", not "insufficient trace" under the stated rules.

## Limitations

- Offline/oracle use of gold answers only; no selector, no engine flag, no latency measurement, no production rerun.
- Minimal-drop solution keeps as much baseline context as caps allow; alternative valid swaps with larger drops exist.
- Byte costs are delivered union bytes from the frozen scorer, not token or wall-time costs.
- Single frozen v3.1 run; no repeated measurement claimed.
