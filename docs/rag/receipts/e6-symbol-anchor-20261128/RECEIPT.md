# E6 — symbol-anchored acquisition (receipt)

Worktree `/home/masis/src/zvec-grep-rust-rag-20261126`, branch
`work/recover-rag-evidence-20261126`, base commit `fcb9d6f` (+ uncommitted work of other
agents in `domain/**`, `pipelines/indexing/**`, `storage/files/codec.rs`,
`workspace/manifest.rs`; none of it is edited here and none of it runs under
`--refresh off`).

This file was started **before any measurement**. The prereg section below is frozen as
written at 2026-11-29T00:53+07:00.

## 1. Prereg (frozen before measuring)

**Question.** For a question that names an identifier, does delivering the *declaration
body* of that symbol (exact-name metadata lookup, not term ranking) convert the 19
all-or-nothing targets without a regression on the exposed 240-case set?

**Change under test (opt-in only).** `ZVEC_RAG_SYMBOL_ANCHOR=1` (default off; unset
behaviour is byte-identical to the current branch).

**Arms.** Same binary for both arms, so the only difference is the flag:
- `OFF` = `/tmp/zg-e6` with the flag unset.
- `ON` = `/tmp/zg-e6` with `ZVEC_RAG_SYMBOL_ANCHOR=1`.

Harness: `python3 ~/.cache/zvec-grep/rag-arch-20261128/e2-window/run_arm.py <BINARY>
<OUTDIR> <extra-env>`. Frozen base env of `PREFLIGHT-v3.1.json` (`ZVEC_RAG_FRAGMENT_FLOW=1`,
`FRAGMENT_RELEVANCE=1`, `RANK_RRF_ONLY=1`, `FRAGMENT_SELECT_RANK_ONLY=1`,
`BYTE_BUDGET=24576`, `ITEM_BUDGET=64`, `BUDGET_SELECT=1`) plus the harness defaults
(`TARGETED_EVIDENCE=1`, `ANSWERABILITY_RESERVE=1`, `DIRECT_FILE_HEADERS=1`), `--limit 50
--fuse --mode direct --refresh off`. Corpora: the frozen rust (`corpus-v2`) and csharp
corpora. `summary.hits` / `summary.assertions` come from `run_quality.score(...,'v3.1')`.

**Sets.**
- `T19` = the 19 ids in `~/.cache/zvec-grep/rag-arch-20261128/wrongfile.json`
  (`B64/rust14,18,20,22,23,25,30,31`, `H1/HR07,HR20,HR23,HC20,HC22`,
  `H2/SR16,SC23,SC24`, `H3/TR09,TR17,TC15`). Scored under this harness the OFF baseline is
  **9 / 62** assertions (measured 2026-11-29 from the coexistig `runs-e5-off` receipt; E5
  moved 0 of these 19 cases).
- `R221` = the other 221 cases of the same 240-case run (the "exposed" regression set).
- The frozen E5 off-arm receipt (`runs-e5-off`, binary `a19ac3d8`, 770 / 927) is used only
  as a **sanity check that the OFF arm reproduces the current baseline**; the scored
  comparison is ON − OFF from the same binary.

**Gates (frozen).**
- **POSITIVE** iff `net(T19) >= +5` assertions *and* `R221` loses at most 3 cases
  (a case "loses" when its hit count decreases by >= 1) and `net(R221) >= -3`.
- **NEGATIVE** iff `net(T19) <= +1`.
- **INCONCLUSIVE** otherwise.
- Invariant that must hold in both arms: every pack stays inside the 24,576 B / 64 item
  bound (`run_quality` integrity `byte cap` / `item cap` count = 0).

**Reporting rule.** Per-case gains/losses with case ids, raw hit vectors, never only the
net. No L2 holdout (`~/.cache/zvec-grep/holdout-l2-20261128/`) is read or run. No default
change, no reindex, no commit/push.

## 2. Design as implemented

(filled after implementation)

## 3. Commands

(filled after running)

## 4. Numbers

(filled after running)

## 2. Result (measured by the parent after the agent timed out)

Same binary `83acf243` for both arms, 240 exposed cases / 927 assertions, 0 errors:

| Arm | Hits |
|---|---:|
| OFF | 770 |
| ON (`ZVEC_RAG_SYMBOL_ANCHOR=1`) | 771 |

- **T19 (the 19 all-or-nothing targets): 0 gained, 0 lost — no target moved.** Gate NEGATIVE.
- Whole set: +9 / −8 across 8 cases (`H2-SR07` +4, `B64-rust10/27/csharp15/csharp30/csharp31` +1 each;
  losses `v31-H3R13` −3, `v31-H3C04` −5). Net +1, i.e. noise plus the familiar displacement losses.
- **Mechanism diagnosis:** a `--trace` run on `B64/rust14` ("How do `unwrap` and `fmt` …") shows **zero**
  `symbol-anchor` items; the same for all 259 packs. The anchors were rejected by the mandated
  ambiguity rule: `unwrap`/`fmt`/`main`/`arg`/`of` are defined in far more than 5 files, so the lookup
  that would have helped is exactly the lookup that cannot be disambiguated from the question text.
- Where it did fire (other cases), it displaced better evidence — the same failure mode as `v31/H3C04`
  under a widened anchored window.
- Code reverted (`/tmp/e6-symbol-anchor.patch`). The tests it added passed (10), and the full engine
  suite was green (879/0/28) before the revert, so the patch is reusable for a future round with a
  better disambiguator.

## 3. What this establishes

Symbol anchoring is not blocked by API or cost; it is blocked by **question ambiguity**. Any future
attempt needs either (a) a disambiguation signal the question does not carry (ask, or use surrounding
conversation), or (b) a scoring rule that can rank multiple candidate definitions instead of requiring
uniqueness. Neither is a bounded knob on the current ranker.
