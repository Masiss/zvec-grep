# Experiment ledger (zvec-grep RAG)

Receipts are mirrored under docs/rag/receipts/ (see INDEX.md).

Every experiment that produced a decision, where its prereg and receipt live, and what it concluded.
Receipts were written outside the repo (cache dirs are prunable) and are now mirrored in-repo; a ⚠ marks a
path that still has **no** in-repo copy. A row without a verdict means the receipt exists but no decision
was ever written down — that is the debt this file exists to expose.

Binary identity is not reproducible on this host (`sha256(zg)` differs across builds of the same commit),
so provenance rests on **pack bytes**, never on the binary hash.

## Round 2026-11-26 → 11-29 (branch `work/recover-rag-evidence-20261126`)

| id | date | hypothesis | change (opt-in flag / commit) | prereg | receipt | verdict |
|---|---|---|---|---|---|---|
| E1a | 11-27 | anchored file path works for C# | existing code path | — | `fragment-coordinate-repair-20261126/` | defect: `X.cs` compared to bare stems → unreachable |
| E1b | 11-27 | fixing the anchor form improves delivery | `file_anchor_stem` | — | `docs/rag/receipts/rag-arch-20261128/REPORT.md` (origin: `~/.cache/zvec-grep/rag-arch-20261128/REPORT.md`) | +20/−1 = **+19** (240 exposed); **0 transfer** on L2 |
| 2a | 11-27 | headers for anchored files | `DIRECT_FILE_HEADERS=1` | `docs/rag/receipts/direct-file-header-v1-20261126/PREREGISTRATION.md` (origin: `~/.cache/zvec-grep/direct-file-header-v1-20261126/PREREGISTRATION.md`) | `docs/rag/receipts/direct-file-header-v1-20261126/REPORT.md` (origin: `~/.cache/zvec-grep/direct-file-header-v1-20261126/REPORT.md`) | kept as research default |
| E2 | 11-28 | densest identifier window inside the anchored file | `ZVEC_RAG_ANCHOR_DENSEST` | `docs/rag/receipts/rag-arch-20261128/e2-window/PREREG.md` (origin: `~/.cache/zvec-grep/rag-arch-20261128/e2-window/PREREG.md`) | `docs/rag/receipts/rag-arch-20261128/e2-window/` (origin: `~/.cache/zvec-grep/rag-arch-20261128/e2-window/`) | **0/240 changed** (rule never fired), reverted |
| E3 | 11-28 | wider anchored window 2 KiB | `ZVEC_RAG_ANCHOR_WINDOW=2048` | `docs/rag/receipts/rag-arch-20261128/e2-window/PREREG-E3.md` (origin: `~/.cache/zvec-grep/rag-arch-20261128/e2-window/PREREG-E3.md`) | `docs/rag/receipts/rag-arch-20261128/e2-window/RESULTS-E3.md` (origin: `~/.cache/zvec-grep/rag-arch-20261128/e2-window/RESULTS-E3.md`) | +16/−0 exposed; **0 transfer** on L2 |
| E4 | 11-28 | wider anchored window 4 KiB + guard | `ZVEC_RAG_ANCHOR_WINDOW=4096` | same | same | +36/−5; guard variant worse; reverted |
| E5 | 11-29 | definition/aspect rank bonus moves gold into the head | `ZVEC_RAG_DEFINITION_ANCHOR` | `docs/rag/receipts/holdout-l2-20261128/E5-PREREG.md` (origin: `~/.cache/zvec-grep/holdout-l2-20261128/E5-PREREG.md`) | same file (result section), patch `docs/rag/receipts/patches/e5-anchor.patch` (origin: `/tmp/e5-anchor.patch`) | **T19 0 change**; whole set +14/−10; NEGATIVE, reverted |
| E6 | 11-29 | deliver the declaration body of the named symbol | `ZVEC_RAG_SYMBOL_ANCHOR` | `docs/rag/receipts/e6-symbol-anchor-20261128/RECEIPT.md` §1 (origin: `~/.cache/zvec-grep/e6-symbol-anchor-20261128/RECEIPT.md`) | same file §2–3, patch `docs/rag/receipts/patches/e6-symbol-anchor.patch` (origin: `/tmp/e6-symbol-anchor.patch`) | **T19 0 change**; +9/−8; **0 anchors delivered** (identifiers defined in >5 files), reverted |
| E7 | 11-29 | entity bodies instead of sub-entity fragments | `ZVEC_RAG_ENTITY_UNIT` | receipt §gates | `e7-entity-unit-20261129/RECEIPT.md` + patch, reverted | **NEGATIVE**: 770 = 770, T19 +0/−0; the index entity is the whole impl/file (10–29 KB), so coalescing either exceeded the 4 KiB cap (1,061 groups) or re-delivered what was already whole; `NODRIFT_OK` |
| E8 | 11-29 | 32/48 KiB budget | `ZVEC_RAG_BYTE_BUDGET` + `ITEM_BUDGET` | `docs/rag/17-…md` §E8 (written after, both arms same binary) | `e2-window/runs-e8-{32k,48k}` ⚠ | 32k: −2 net, T19 **+4/−0**; 48k: +9 net, T19 **+6/−0**; assertions/MiB 133.7 → 100.0 → 67.6 |
| P1-6 | 11-28 | minimum useful reserve piece 32 B | `—` | `docs/rag/receipts/rag-arch-20261128/p17-accounting/RESULTS.md` (origin: `~/.cache/zvec-grep/rag-arch-20261128/p17-accounting/RESULTS.md`) | same | broke 3 fixtures, gain < 500 B; reverted |
| E9c | 11-29 | the existing utility selector (score + 0.25 cov − 0.35 overlap − 0.05 size) beats rank prefix | `ZVEC_RAG_FRAGMENT_SELECT_RANK_ONLY=0` (env only, binary `83acf243`, pre-2c base `8529570`) | gates in ADR 0002 amendment | `e2-window/runs-e9c-utility` | 769 vs 770 (net −1, +10/−11); **T19 +2/−0** ⇒ the objective, not the switch, is the problem |
| E9a | 11-29 | deliver the largest prefix that fits instead of skipping the piece | `ZVEC_RAG_FIT_BY_CLIP` | gates in ADR 0002 amendment | `e9a-fit-by-clip-20261129/RECEIPT.md` + patch | INCONCLUSIVE by gate (T19 9→11, +2/−0 from a reserve reshuffle, not from clipping), **mechanism NEGATIVE**: 267 clips in 174/240 cases delivered 63 % of refused bytes, **0/267 contained gold**, 0 prefixes kept a gold span; room at skip is p50 7 B / p90 44 B, only 1.19 % of 80,606 skips had ≥384 B |
| P1-7a | 11-28 | displacement accounting (sum + overlap credit) | `—` | same | same | −10 on 4 cases; reverted |
| P1-7b | 11-28 | displacement accounting (`max` + clip credit) | `—` | same | same | −2; reverted |
| 2c | 11-28/29 | one shared tokeniser | branch `experiment/rag-single-tokenizer`, rebased `3b79c87`→`d763b2d`, **merged** into base as `d763b2dd` (+fmt `a11a28d6`) | — | `docs/rag/receipts/rag-arch-20261128/REPORT.md` (origin: `~/.cache/zvec-grep/rag-arch-20261128/REPORT.md`) | packs byte-identical (128 off / 240 on), 773 = 773, 0/240 vectors changed → **quality-neutral** |
| L2 | 11-28 | do exposed-cohort gains transfer? | holdout corpus `zvec-grep@7a2d1ba`, 60 cases | `docs/rag/receipts/holdout-l2-20261128/FREEZE.json` (origin: `~/.cache/zvec-grep/holdout-l2-20261128/FREEZE.json`) | `docs/rag/receipts/holdout-l2-20261128/EVAL-RESULTS.md`, `docs/rag/receipts/holdout-l2-20261128/RECEIPT.md` (origin: `~/.cache/zvec-grep/holdout-l2-20261128/`) | base 124/132; stack 120 → **124 after the ambiguity fix** ⇒ stack **neutral**, no transfer; reserve (20 cases) still unopened |
| P2-2/P2-3 | 11-29 | excluded ≠ absent; file format/language on the record | commit `8529570` (fmt `a11a28d6`) | — | `docs/rag/receipts/p22-ledger-20261128/` + `p22-verify-20261129/RECEIPT.md` | verified: old index opens `compatible v3` and reproduces its pack byte-identically (337 records, no new fields); new index writes `format`/`language`; ledger reasons `default_ignored/binary/too_large/empty/unsupported`; deterministic; cap 5,000 sorted prefix. **No format break.** See ADR 0007 |
| E11 | 11-29 | the window a selected entity delivers should be chosen by local density inside the entity, not by global rank | `ZVEC_RAG_ENTITY_ALLOC` (v3: 1:1, incoming window denser **and** not larger, at most one per entity) | `docs/rag/receipts/e11-entity-alloc-20261129/E11-PREREG.md` (v3 `0994eff2…`; v1/v2 withdrawn before any code) | `docs/rag/receipts/e11-entity-alloc-20261129/RECEIPT.md` + `patches/e11-entity-alloc.patch`, arm `c6181e0a`, reverted `893832e3` | **no detectable effect** (not "negative"): net(T19) 0, loss(221) 1 (B64/rust29 2→0), total −2 hits; paired bootstrap mean Δ −0.008/case, CI [−0.025, +0.000], 1 case moved, MDE ≈ 5.6 hits, so the effect is below its own detection floor. Dose is real (8,147 entities, 1,305 density-eligible, 84 swaps in 68/240 cases) but **1,221/1,305 eligible swaps were refused by the no-growth invariant**, so this falsifies *byte-neutral* local choice, not local choice when bytes may trade |
| E10 | 11-29 | a per-file delivered-window cap, with the freed bytes refilled from the pool (constant bytes), spreads evidence onto more distinct files and improves hits | `ZVEC_RAG_PER_FILE_CAP=2` + rank-order refill | `docs/rag/receipts/e10-per-file-cap-20261129/E10-PREREG.md` (`8145bdae…`) | `docs/rag/receipts/e10-per-file-cap-20261129/RECEIPT.md` + `patches/e10-per-file-cap.patch`, arm `9dee324c`, reverted `e323de2c` | **NO-GO / NEGATIVE** on the composite gate: hits **770 → 528 (−242, −31 %)**, 75 other cases down (−247), 1 up (+1), T19 **net +4** (rust14, rust22 0→2, 0 losses). Cap bound 240/240, refill kept bytes at 100.28 % (median 24,569 B), so it is not under-fill: allocation itself was tested and it destroys head quality. The prereg's `+1..+4 ⇒ INCONCLUSIVE` band is a defect (rule 5) |
| E9b | 11-29 | inside one selected entity, trade its two signal-free windows for one declaration-bearing window of the same entity (2:1, byte-neutral) recovers the wrong-span class without cross-file churn | `ZVEC_RAG_ENTITY_EXCHANGE=1` | `docs/rag/receipts/e9b-entity-exchange-20261129/E9B-PREREG.md` (`88adce8a…`) | `docs/rag/receipts/e9b-entity-exchange-20261129/RECEIPT.md` + `patches/e9b-entity-exchange.patch`, arm `cdb407d5`, reverted `adb91bed` | **DOSE_NULL by threshold, NO-GO in practice**: 57 exchanges landed in 51/240 cases (21.25 % vs the frozen 60-case dose floor), `net(19) = 0`, 5 other cases down (−12, 0 up), total 770 → 758; bytes/items invariants intact. Paired bootstrap mean Δ −0.050/case, CI [−0.104, −0.008], 5 cases down, MDE ≈ 17 hits ⇒ the regression is real but *below the gate's detection floor*; it is not "untested" |
| E14 | 11-29 | the pack wastes its byte budget on **overlapping windows of the same file**; deferring a candidate whose range is ≥80 % already covered by a delivered window of that file (backfilled only if budget remains) should raise span coverage without moving bytes between files | `ZVEC_RAG_WINDOW_COVERAGE=1` (fit loop only; no cap, no cross-file refill, no density swap, no clipping, no coalescing) | `docs/rag/receipts/e14-window-coverage-20261129/E14-PREREG.md` (`91f7eda7…`) | `docs/rag/receipts/e14-window-coverage-20261129/RECEIPT.md` + `e14-window-coverage.patch` (`46d7149a…`) | **NEGATIVE** (rule 5, and the prereg's own falsifier): 770 → **766**, **net(T19) 0** (needs +5), gains 0 < losses 1 (`v31/H3R10` 5→1, −4), `total −4`, CI95 per-case `[−0.050, 0.000]`, σ 0.258, MDE ≈ **11.2**; dose **97.5 %** (2 409 deferrals over 234/240 requests, median 9, max 49, only 78 admitted after deferral), 140/240 packs differ, median bytes 24 480 vs 24 500 (99.9 %, so not ARM_INVALID). Code `dd4c40df` reverted by `f5a895f3`; NODRIFT/L2 skipped because gate 1 failed. Read with E11 (0) and E9c (−12): **local window choice inside a delivered file is closed** — the budget is not being spent on overlap that a deferral rule can reclaim |
| E12 | 11-29 | widening the candidate list (recall depth 50→200 per group) at the unchanged 24 KiB delivers better evidence for the same tokens | `--limit 200` — a request parameter, **no code change** | `docs/rag/receipts/e12-recall-depth-20261129/E12-PREREG.md` (`11112f29…`) | `docs/rag/receipts/e12-recall-depth-20261129/RECEIPT.md` + `arm-on/RESULTS-scored.json` | **GATE_MISSED_ON_LOSS** (new class, rule 7): 770 → **800** (+30), **net(T19) +15** (HR07/HC20/TR17 0→4, rust23 +2, rust31 +1; 0 T19 loss), other 221 **9 gains (+26) / 4 losses (−11)**, CI [+0.021, +0.233], σ 0.84, MDE 36 ⇒ direction positive, total just under its MDE; `loss 4 > 3` so not POSITIVE. Cost: ≈ +82 % CPU, **0 extra tokens**; `items_cap_bound` fired in 8/240. **L2 gate partition (40 cases): 124 → 124, 1 gain / 1 loss ⇒ non-transferable (rule 3), default stays 50** |

## Earlier rounds present in the cache, verdict never written into the repo

These have prereg/report artefacts but no recorded conclusion here — **not** because they failed, but
because the decision was never filed. Read the path before relying on or re-running them.

| dir | what it looks like it was |
|---|---|
| `docs/rag/receipts/entity-anchored-span-replay-20261126/` (origin: `~/.cache/zvec-grep/entity-anchored-span-replay-20261126/`) | entity scheduler + oracle anchor replay (`*-REPORT.md`) |
| `fragment-flow-20261126/`, `fragment-ranking-20261126/`, `fragment-coordinate-repair-20261126/` | fragment flow / ranking / coordinate repair rounds (no receipt document in the cache — see `receipts/INDEX.md`) |
| `discovery-selection-20261126/`, `docs/rag/receipts/file-facet-discovery-20261126/` (origin: `~/.cache/zvec-grep/file-facet-discovery-20261126/`) | discovery + facet selection |
| `docs/rag/receipts/csharp-sql-benchmark-v2-20261126/`, `docs/rag/receipts/csharp-sql-index-v2-20261126/` (origin: `~/.cache/zvec-grep/` same dirs) | C# corpus freeze and index |
| `api-optimize-ablation-20261127/` (no receipt document), `docs/rag/receipts/api-optimize-ablation-v2-20261127/` (origin: `~/.cache/zvec-grep/api-optimize-ablation-v2-20261127/`) | API surface ablations |
| `docs/rag/receipts/e2-20261111/`…`e4-20261113/` (origin: `~/.cache/zvec-grep/` same dirs) and `e5-20261114/`…`e8p2-20261115/` (JSON/log receipts only, nothing mirrored) | earlier experiment series (receipts only) |
| `docs/rag/receipts/rag-narrow-recall-20261127/`, `docs/rag/receipts/p03-freshness-20261128/` (origin: `~/.cache/zvec-grep/` same dirs), `rag-overnight-review-*.md` (no such file in the cache) | narrow recall, freshness ablation, review passes |

## Rules this ledger encodes

1. A row is added **before** the run: hypothesis, arm, gate, receipt path.
2. A verdict is written **after** the run, in the same file, even when the answer is "unknown".
3. A change that does not reproduce on a population other than the exposed 240 is marked **non-transferable**
   and is not promoted, regardless of its exposed-cohort number.
4. Patches for rejected experiments are kept in-repo under `docs/rag/receipts/patches/` (they were
   originally written to `/tmp/*.patch`, which is not durable).
5. A verdict ladder must not rest on a net alone. Require `loss(cases) <= 3` **and**
   `gains(cases) >= losses(cases)` **and** `total hits >= 0`; E10 passed `net19 = +4` while collapsing
   770 → 528 (−31 %) over 75 cases, and a `+1..+4` band would have filed that as "inconclusive".
6. Report statistics, not just a gate. Every arm carries per-case mean Δ with a paired bootstrap 95 % CI,
   the down/up and any-hit transition counts, and `σ_diff` with the implied MDE over 240 cases
   (`≈ 43.4·σ_diff` hits). A result below its own MDE is **"no detectable effect"**, never "negative"; a CI
   that includes 0 may not be cited in either direction. Measured: E10 σ 1.71 (MDE 74, effect −242 ⇒
   decisively negative), E11 σ 0.13 (MDE 5.6, effect −2 ⇒ no detectable effect), E9b σ 0.39 (MDE 17,
   effect −12 ⇒ real but small). See `docs/rag/receipts/statistics-20261129.md`.
7. A ladder must name the **GATE_MISSED** outcome: every gain criterion met but one loss/guard criterion exceeded.
   E12 met `net(T19) ≥ +5` (15), `gains ≥ losses` (9 vs 4) and `total ≥ 0` (+30) yet missed `loss ≤ 3` by one
   case, and the old ladder had no cell for it — it would have been filed as "inconclusive" or "negative".
   Record it as its own class with the criterion that failed, then decide by an explicitly labelled transfer
   check, never by re-reading the same cohort.
