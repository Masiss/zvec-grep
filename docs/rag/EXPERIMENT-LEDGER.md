# Experiment ledger (zvec-grep RAG)

Every experiment that produced a decision, where its prereg and receipt live, and what it concluded.
Receipts live outside the repo (cache dirs are prunable): **copy any path marked ⚠ to durable storage
before pruning**. A row without a verdict means the receipt exists but no decision was ever written down —
that is the debt this file exists to expose.

Binary identity is not reproducible on this host (`sha256(zg)` differs across builds of the same commit),
so provenance rests on **pack bytes**, never on the binary hash.

## Round 2026-11-26 → 11-29 (branch `work/recover-rag-evidence-20261126`)

| id | date | hypothesis | change (opt-in flag / commit) | prereg | receipt | verdict |
|---|---|---|---|---|---|---|
| E1a | 11-27 | anchored file path works for C# | existing code path | — | `fragment-coordinate-repair-20261126/` | defect: `X.cs` compared to bare stems → unreachable |
| E1b | 11-27 | fixing the anchor form improves delivery | `file_anchor_stem` | — | `~/.cache/zvec-grep/rag-arch-20261128/REPORT.md` ⚠ | +20/−1 = **+19** (240 exposed); **0 transfer** on L2 |
| 2a | 11-27 | headers for anchored files | `DIRECT_FILE_HEADERS=1` | `direct-file-header-v1-20261126/PREREGISTRATION.md` | same dir, `REPORT.md` | kept as research default |
| E2 | 11-28 | densest identifier window inside the anchored file | `ZVEC_RAG_ANCHOR_DENSEST` | `e2-window/PREREG.md` | `e2-window/` | **0/240 changed** (rule never fired), reverted |
| E3 | 11-28 | wider anchored window 2 KiB | `ZVEC_RAG_ANCHOR_WINDOW=2048` | `e2-window/PREREG-E3.md` | `e2-window/RESULTS-E3.md` | +16/−0 exposed; **0 transfer** on L2 |
| E4 | 11-28 | wider anchored window 4 KiB + guard | `ZVEC_RAG_ANCHOR_WINDOW=4096` | same | same | +36/−5; guard variant worse; reverted |
| E5 | 11-29 | definition/aspect rank bonus moves gold into the head | `ZVEC_RAG_DEFINITION_ANCHOR` | `holdout-l2-20261128/E5-PREREG.md` | same file (result section) ⚠, patch `/tmp/e5-anchor.patch` | **T19 0 change**; whole set +14/−10; NEGATIVE, reverted |
| E6 | 11-29 | deliver the declaration body of the named symbol | `ZVEC_RAG_SYMBOL_ANCHOR` | `e6-symbol-anchor-20261128/RECEIPT.md` §1 | same file §2–3 ⚠, patch `/tmp/e6-symbol-anchor.patch` | **T19 0 change**; +9/−8; **0 anchors delivered** (identifiers defined in >5 files), reverted |
| E7 | 11-29 | entity bodies instead of sub-entity fragments | `ZVEC_RAG_ENTITY_UNIT` | `E7` receipt (agent) | `~/.cache/zvec-grep/e7-entity-unit-20261129/` ⚠ | in flight |
| E8 | 11-29 | 32/48 KiB budget | `ZVEC_RAG_BYTE_BUDGET` + `ITEM_BUDGET` | `docs/rag/17-…md` §E8 (written after, both arms same binary) | `e2-window/runs-e8-{32k,48k}` ⚠ | 32k: −2 net, T19 **+4/−0**; 48k: +9 net, T19 **+6/−0**; assertions/MiB 133.7 → 100.0 → 67.6 |
| P1-6 | 11-28 | minimum useful reserve piece 32 B | `—` | `p17-accounting/RESULTS.md` | same | broke 3 fixtures, gain < 500 B; reverted |
| P1-7a | 11-28 | displacement accounting (sum + overlap credit) | `—` | same | same ⚠ | −10 on 4 cases; reverted |
| P1-7b | 11-28 | displacement accounting (`max` + clip credit) | `—` | same | same ⚠ | −2; reverted |
| 2c | 11-28 | one shared tokeniser | branch `experiment/rag-single-tokenizer` `3b79c87`→`d763b2d` | — | `~/.cache/zvec-grep/rag-arch-20261128/REPORT.md` | packs byte-identical (128 off / 240 on), 773 = 773, 0/240 vectors changed → **quality-neutral** |
| L2 | 11-28 | do exposed-cohort gains transfer? | holdout corpus `zvec-grep@7a2d1ba`, 60 cases | `holdout-l2-20261128/FREEZE.json` | `EVAL-RESULTS.md`, `RECEIPT.md` ⚠ | base 124/132; stack 120 → **124 after the ambiguity fix** ⇒ stack **neutral**, no transfer; reserve (20 cases) still unopened |
| P2-2/P2-3 | 11-29 | excluded ≠ absent; file format/language on the record | commit `8529570` | — | `p22-ledger-20261128/` | feature, compiles + unit-tested; **not** verified against a pre-existing index |

## Earlier rounds present in the cache, verdict never written into the repo

These have prereg/report artefacts but no recorded conclusion here — **not** because they failed, but
because the decision was never filed. Read the path before relying on or re-running them.

| dir | what it looks like it was |
|---|---|
| `entity-anchored-span-replay-20261126/` | entity scheduler + oracle anchor replay (`*-REPORT.md`) |
| `fragment-flow-20261126/`, `fragment-ranking-20261126/`, `fragment-coordinate-repair-20261126/` | fragment flow / ranking / coordinate repair rounds |
| `discovery-selection-20261126/`, `file-facet-discovery-20261126/` | discovery + facet selection |
| `csharp-sql-benchmark-v2-20261126/`, `csharp-sql-index-v2-20261126/` | C# corpus freeze and index |
| `api-optimize-ablation-20261127/`, `api-optimize-ablation-v2-20261127/` | API surface ablations |
| `e2-20261111/`…`e8p2-20261115/` | earlier experiment series (receipts only) |
| `rag-narrow-recall-20261127/`, `p03-freshness-20261128/`, `rag-overnight-review-*.md` | narrow recall, freshness ablation, review passes |

## Rules this ledger encodes

1. A row is added **before** the run: hypothesis, arm, gate, receipt path.
2. A verdict is written **after** the run, in the same file, even when the answer is "unknown".
3. A change that does not reproduce on a population other than the exposed 240 is marked **non-transferable**
   and is not promoted, regardless of its exposed-cohort number.
4. Patches for rejected experiments are kept (`/tmp/*.patch` today — move them under
   `~/.cache/zvec-grep/patches/` if `/tmp` is not durable on this host).
