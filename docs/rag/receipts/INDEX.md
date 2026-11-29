# Receipt index — mirror of `~/.cache/zvec-grep/`

Every receipt document that the RAG experiment ledger points at used to live only in the cache
(`~/.cache/zvec-grep/`), which is prunable. This tree is the durable copy: one directory per source
cache directory, same file names, same bytes — receipts are **not** edited here, including where they
contradict the ledger. Selection rule, exclusions and regeneration steps are in [README.md](README.md).

Reading the table:

- `n` — number of files copied from that cache directory; `bytes` — their sum.
- **verdict** — copied from [../EXPERIMENT-LEDGER.md](../EXPERIMENT-LEDGER.md), with the ledger row id
  in front. `unrecorded` means the ledger records no verdict for that directory (it is listed there as
  "verdict never written into the repo", or it is not mentioned at all). No verdict was inferred here.
- Every `unrecorded` directory is still worth reading before re-running anything: the artefacts exist,
  the decision was never filed.

Totals: **98 directories, 168 documents, 926,996 bytes** (plus 2 patches, 8,273 bytes → 935,269 bytes of
mirrored content). `README.md` and this index are the only files here that were not copied from the cache.

## Mirrored directories

| source dir (in `~/.cache/zvec-grep/`) | n | bytes | files | verdict | notes |
|---|---|---|---|---|---|
| `anchorless-analysis-20261128/` | 1 | 21638 | `RECEIPT.md` | unrecorded |  |
| `api-optimize-ablation-v2-20261127/` | 1 | 8889 | `summary.json` | unrecorded |  |
| `build-cleanup-20261127/` | 1 | 1776 | `CLEANUP-REPORT.md` | unrecorded |  |
| `csharp-sql-benchmark-v2-20261126/` | 2 | 197809 | `FREEZE-MANIFEST.json` `REPORT.md` | unrecorded | FREEZE-MANIFEST.json (187 KB) is the largest mirrored file; it is the corpus freeze, kept because the ledger treats pack bytes as provenance. |
| `csharp-sql-benchmark-v2-20261126/evidence/` | 1 | 2049 | `prior-index-v2-REPORT.md` | unrecorded | prior-index-v2-REPORT.md is byte-identical to csharp-sql-index-v2-20261126/REPORT.md (the evidence copy of the same report). |
| `csharp-sql-benchmark-v2-20261126/scores/` | 1 | 4127 | `SUMMARY.json` | unrecorded |  |
| `csharp-sql-index-v2-20261126/` | 2 | 4075 | `PREREGISTRATION.md` `REPORT.md` | unrecorded | REPORT.md is byte-identical to csharp-sql-benchmark-v2-20261126/evidence/prior-index-v2-REPORT.md. |
| `direct-file-engine-phase1-20261126/phase2/` | 1 | 5060 | `REPORT.md` | unrecorded |  |
| `direct-file-header-v1-20261126/` | 2 | 5328 | `PREREGISTRATION.md` `REPORT.md` | 2a: kept as research default |  |
| `e2-20261111/receipts/` | 1 | 3814 | `VERDICT-E2.md` | unrecorded |  |
| `e3-01/receipts/` | 3 | 1857 | `smoke-fts-report.md` `smoke-hybrid-report.md` `smoke-vector-report.md` | unrecorded | Three smoke reports; smoke-hybrid-report.md and smoke-vector-report.md have equal size but differ. |
| `e4-20261113/receipts/` | 2 | 1769 | `README.md` `workload-generation.md` | unrecorded |  |
| `e4-20261113/receipts/pilot/` | 1 | 626 | `README.md` | unrecorded |  |
| `e6-symbol-anchor-20261128/` | 1 | 4839 | `RECEIPT.md` | E6: T19 0 change; +9/−8; 0 anchors delivered (identifiers defined in >5 files), reverted | The patch itself is mirrored at ../receipts/patches/e6-symbol-anchor.patch. |
| `entity-anchored-span-replay-20261126/` | 6 | 38222 | `ENTITY-SCHEDULER-PREREGISTRATION.md` `ENTITY-SCHEDULER-REPORT.md` `ORACLE-ANCHOR-PREREGISTRATION.md` `ORACLE-ANCHOR-REPORT.md` `PREREGISTRATION.md` `REPORT.md` | unrecorded | ENTITY-SCHEDULER-*.md are byte-identical to the copies under rag-phase4-r11-20261127/evidence/. The ledger's earlier-rounds table lists this dir as verdict-never-written. |
| `entity-anchored-span-replay-20261126/hybrid-ranking-v1/` | 2 | 18220 | `PREREGISTRATION.md` `REPORT.md` | unrecorded |  |
| `entity-anchored-span-replay-20261126/multi-route-slate-v1/` | 2 | 24768 | `PREREGISTRATION.md` `REPORT.md` | unrecorded |  |
| `file-facet-discovery-20261126/` | 2 | 6451 | `PREREGISTRATION.md` `REPORT.md` | unrecorded |  |
| `h3r10-index-fix-20261127/` | 1 | 3538 | `FIX-REPORT.md` | unrecorded |  |
| `h3r10-index-rootcause-20261127/` | 1 | 5176 | `SUBAGENT-REPORT.md` | unrecorded |  |
| `holdout-l2-20261128/` | 4 | 16285 | `E5-PREREG.md` `EVAL-RESULTS.md` `FREEZE.json` `RECEIPT.md` | E5: T19 0 change; whole set +14/−10; NEGATIVE, reverted. L2: base 124/132, stack 120 → 124 after the ambiguity fix ⇒ neutral, no transfer | E5's result section is inside E5-PREREG.md, as the ledger says. RECEIPT.md / EVAL-RESULTS.md / FREEZE.json are the L2 holdout receipt. |
| `p03-freshness-20261128/` | 1 | 13890 | `RECEIPT.md` | unrecorded | RECEIPT.md; the ledger lists the dir as verdict-never-written. |
| `r4-benchmark-readiness-20261121/bundle/` | 1 | 1517 | `REVIEW-START-HERE.md` | unrecorded |  |
| `r4-benchmark-readiness-20261121/bundle/docs/` | 1 | 11491 | `r4-three-arm-preregistration-20261120.md` | unrecorded |  |
| `r4-external-agent-20261120/r4-adapter-review-20261120/` | 1 | 2224 | `REVIEW-START-HERE.md` | unrecorded |  |
| `r4-external-agent-20261120/r4-adapter-review-20261120/docs/` | 1 | 12525 | `PREREGISTRATION.md` | unrecorded |  |
| `r4-external-agent-20261120/r4-adapter-review-20261120/receipts/` | 1 | 781 | `README.md` | unrecorded |  |
| `r4-external-agent-20261120/r4-correction-delta-20261120/` | 1 | 2150 | `REVIEW-START-HERE.md` | unrecorded |  |
| `r4-external-agent-20261120/r4-correction-delta-20261120/docs/` | 1 | 8145 | `r4-three-arm-preregistration-20261120.md` | unrecorded | Byte-identical to r4-longrun-20261121/review-bundle/docs/. r4-benchmark-readiness-20261121/bundle/docs/ and r4-validity-corrections-20261121/bundle/docs/ differ. |
| `r4-external-agent-20261120/r4-correction-delta-20261120/receipts/` | 1 | 298 | `README.md` | unrecorded |  |
| `r4-integrity-gate-20261121/bundle/` | 1 | 1279 | `REVIEW-START-HERE.md` | unrecorded |  |
| `r4-integrity-gate-20261121/bundle2/` | 1 | 1267 | `REVIEW-START-HERE.md` | unrecorded |  |
| `r4-integrity-gate-20261121/bundle-final/` | 1 | 1883 | `REVIEW-START-HERE.md` | unrecorded |  |
| `r4-longrun-20261121/e2e/` | 1 | 15123 | `summary.json` | unrecorded |  |
| `r4-longrun-20261121/review-bundle/` | 1 | 1607 | `REVIEW-START-HERE.md` | unrecorded |  |
| `r4-longrun-20261121/review-bundle/docs/` | 1 | 8145 | `r4-three-arm-preregistration-20261120.md` | unrecorded |  |
| `r4-longrun-20261121/review-bundle/receipts/` | 1 | 310 | `README.md` | unrecorded |  |
| `r4-semantic-eval-20261121/bundle/` | 1 | 2428 | `REVIEW-START-HERE.md` | unrecorded |  |
| `r4-semantic-eval-20261121/bundle2/` | 1 | 2761 | `REVIEW-START-HERE.md` | unrecorded |  |
| `r4-semantic-eval-20261121/bundle-final/` | 1 | 2311 | `REVIEW-START-HERE.md` | unrecorded |  |
| `r4-semantic-eval-20261121/bundle-pilot/` | 1 | 2841 | `REVIEW-START-HERE.md` | unrecorded |  |
| `r4-semantic-eval-20261121/bundle-pilot-final/` | 1 | 1899 | `REVIEW-START-HERE.md` | unrecorded |  |
| `r4-validity-corrections-20261121/bundle/` | 1 | 1479 | `REVIEW-START-HERE.md` | unrecorded |  |
| `r4-validity-corrections-20261121/bundle/docs/` | 1 | 13746 | `r4-three-arm-preregistration-20261120.md` | unrecorded |  |
| `rag-answerability-20261128/` | 7 | 28071 | `FREEZE-holdout2.json` `FREEZE-holdout3.json` `FREEZE.json` `PREREG-holdout2.md` `PREREG-holdout3.md` `PREREG.md` `REPORT.md` | unrecorded |  |
| `rag-answer-evidence-audit-20261127/` | 1 | 10715 | `SUBAGENT-REPORT.md` | unrecorded |  |
| `rag-arch-20261128/` | 2 | 19884 | `phase0-docs-report.md` `REPORT.md` | E1b: +20/−1 = +19 (240 exposed); 0 transfer on L2. 2c: packs byte-identical (128 off / 240 on) → quality-neutral | REPORT.md carries E1b and the Phase 1 architecture work; phase0-docs-report.md is a subagent doc-sync report with no ledger row. |
| `rag-arch-20261128/e1-anchored/` | 1 | 4626 | `PREREG.md` | E1b (prereg evidence only) | The ledger's E1b row has prereg "—"; this PREREG.md is the anchored-form prereg that was filed in the cache but never linked from the ledger. |
| `rag-arch-20261128/e2-window/` | 4 | 5863 | `PREREG-E3.md` `PREREG.md` `RESULTS-E3.md` `RESULTS.md` | E2: 0/240 changed (rule never fired), reverted. E3: +16/−0 exposed; 0 transfer on L2. E4: +36/−5; guard variant worse; reverted | E8's receipts live under runs-e8-32k/ and runs-e8-48k/ (data trees, not mirrored — see the section below). |
| `rag-arch-20261128/nodrift/` | 1 | 278 | `SUMMARY.json` | 2c: evidence (off 128/128, on 240/240 identical) | nodrift/ and parity/ SUMMARY.json are the byte-identity evidence for the single-tokeniser change. |
| `rag-arch-20261128/p17-accounting/` | 1 | 1723 | `RESULTS.md` | P1-6: broke 3 fixtures, gain < 500 B, reverted. P1-7a: −10 on 4 cases, reverted. P1-7b: −2, reverted | All three accounting variants share this one RESULTS.md. |
| `rag-arch-20261128/parity/` | 1 | 567 | `SUMMARY.json` | 2c: evidence (32+48+48 = 128 packs identical) | Binary sha256 recorded in the file (db226ad0…) is not a durable identity — see the ledger header. |
| `rag-blind-b64-20261127/` | 1 | 2565 | `PREREG.md` | unrecorded |  |
| `rag-bottleneck-csharp-20261127/` | 2 | 13330 | `PREREGISTRATION-ARM-1.md` `REPORT.md` | unrecorded |  |
| `rag-bottleneck-investigation-20261127/` | 1 | 5496 | `INVESTIGATION-REPORT.md` | unrecorded |  |
| `rag-bottleneck-rust-20261127/` | 2 | 5416 | `PREREGISTRATION-ARM-1.md` `REPORT.md` | unrecorded |  |
| `rag-control-trace-20261128/` | 1 | 3370 | `CONTROL-TRACE-REPORT.md` | unrecorded |  |
| `rag-csharp-followup-20261127/` | 2 | 7651 | `PREREGISTRATION-ARM-C1.md` `REPORT.md` | unrecorded |  |
| `rag-engine-port-20261127/` | 4 | 13322 | `PHASE1-PREREGISTRATION.md` `PHASE2-PREREGISTRATION.md` `TES-PREREGISTRATION.md` `TES-QUALIFICATION-REPORT.md` | unrecorded |  |
| `rag-evidence-sufficiency-check-20261127/` | 1 | 2900 | `SUFFICIENCY-REPORT.md` | unrecorded |  |
| `rag-fix-arm2a-20261127/` | 3 | 10630 | `ARM2A-PREREG.md` `REPORT.md` `SUBAGENT-REPORT.md` | unrecorded |  |
| `rag-fix-arm2b-20261127/` | 3 | 7491 | `ARM2B-PREREG.md` `REPORT.md` `SUBAGENT-REPORT.md` | unrecorded |  |
| `rag-fix-arm3-20261127/` | 2 | 1949 | `ARM3-PREREG.md` `REPORT.md` | unrecorded |  |
| `rag-fix-arm4-20261127/` | 3 | 9113 | `ARM4-PREREG.md` `REPORT.md` `SUBAGENT-REPORT.md` | unrecorded |  |
| `rag-fusion-replay-20261128/` | 1 | 2962 | `REPORT.md` | unrecorded |  |
| `rag-heldout-v2.1-20261127/` | 1 | 2142 | `freeze-receipt.json` | unrecorded | freeze-receipt.json is byte-identical to rag-heldout-v2-20261127/freeze-receipt.json. |
| `rag-heldout-v2-20261127/` | 1 | 2142 | `freeze-receipt.json` | unrecorded | freeze-receipt.json is byte-identical to rag-heldout-v2.1-20261127/freeze-receipt.json. |
| `rag-heldout-v3-20261127/` | 1 | 6121 | `HELDOUT-V3-REPORT.md` | unrecorded |  |
| `rag-identifier-recall-prereg-20261127/` | 3 | 10820 | `ARM1-PREREG.md` `QUALIFICATION-REPORT.md` `SUBAGENT-REPORT.md` | unrecorded |  |
| `rag-ignore-policy-20261127/` | 1 | 2406 | `REPORT.md` | unrecorded |  |
| `rag-narrow-recall-20261127/` | 1 | 2151 | `NOGO-REPORT.md` | unrecorded | NOGO-REPORT.md — the name states a verdict the ledger never recorded. |
| `rag-narrow-recall-review-20261128/` | 1 | 4445 | `REVIEW.md` | unrecorded |  |
| `rag-phase0-evidence-closure-20261127/` | 1 | 4262 | `PHASE0-REPORT.md` | unrecorded |  |
| `rag-phase3-benchmark-v3-20261127/frozen/` | 1 | 861 | `FREEZE.json` | unrecorded |  |
| `rag-phase3-benchmark-v3-20261127/scores/` | 1 | 13158 | `SUMMARY.json` | unrecorded |  |
| `rag-phase4-d04-20261127/` | 2 | 14635 | `PREREGISTRATION.md` `REPORT.md` | unrecorded | invalid-run-1/ holds a superseded PREREGISTRATION.md and REPORT.md (see next row). |
| `rag-phase4-d04-20261127/invalid-run-1/` | 3 | 23580 | `AUTHORITATIVE-REPORT.md` `PREREGISTRATION.md` `REPORT.md` | unrecorded | AUTHORITATIVE-REPORT.md and REPORT.md are byte-identical, and invalid-run-1/PREREGISTRATION.md is byte-identical to rag-phase4-d04-20261127/PREREGISTRATION.md — the invalid run kept its own copies on purpose. |
| `rag-phase4-r11-20261127/` | 2 | 18348 | `PREREGISTRATION.md` `REPORT.md` | unrecorded |  |
| `rag-phase4-r11-20261127/evidence/` | 2 | 10857 | `ENTITY-SCHEDULER-PREREGISTRATION.md` `ENTITY-SCHEDULER-REPORT.md` | unrecorded | Byte-identical duplicates of entity-anchored-span-replay-20261126/ENTITY-SCHEDULER-*.md. |
| `rag-phase4-r11-20261127/scores/` | 1 | 13240 | `SUMMARY.json` | unrecorded |  |
| `rag-phase5-heldout-eval-20261127/` | 3 | 10835 | `PHASE5-PREREGISTRATION.md` `PHASE5-PREREGISTRATION-v1.1-pre-doc-sync.md` `PHASE5-PREREGISTRATION-v1.md` | unrecorded | PHASE5-PREREGISTRATION.md differs from PHASE5-PREREGISTRATION-v1.1-pre-doc-sync.md despite equal size; both are kept. |
| `rag-phase5-heldout-v1.1-20261127/` | 1 | 1079 | `freeze-receipt.json` | unrecorded |  |
| `rag-phase5-heldout-v1-20261127/` | 1 | 1028 | `freeze-receipt.json` | unrecorded |  |
| `rag-phase5-heldout-v1.2-20261127/` | 1 | 1086 | `freeze-receipt.json` | unrecorded |  |
| `rag-phase5-heldout-v1.3-20261127/` | 1 | 1088 | `freeze-receipt.json` | unrecorded |  |
| `rag-plan-execution-20261127/` | 1 | 5722 | `FINAL-REPORT.md` | unrecorded |  |
| `rag-potion-evidence-proposal-20261128/` | 11 | 44527 | `FREEZE-v2.json` `FREEZE-v3.json` `FREEZE-v4.json` `FREEZE-v5.json` `PREREG.md` `PREREG-v2.md` `PREREG-v3.md` `PREREG-v4.md` `PREREG-v5.md` `REPORT.md` `SHADOW-PREREG.md` | unrecorded |  |
| `rag-potion-rerank-20261127/` | 3 | 15022 | `P1-PREREG.md` `REPORT.md` `SUBAGENT-REPORT.md` | unrecorded |  |
| `rag-rescue-feasibility-20261127/` | 7 | 24600 | `ABC-REPORT.md` `CHANGED-PACK-ANSWER-REPORT.md` `H3R16-RECALL-REPORT.md` `METADATA-AUDIT-REPORT.md` `NARROW-RECALL-PREREG.md` `PREREG-SITE-BRANCH.md` `REPORT.md` | unrecorded |  |
| `rag-rescue-feasibility-20261127/branch-batch-v5/` | 1 | 2139 | `FREEZE.json` | unrecorded |  |
| `rag-rescue-feasibility-20261127/new-batch-v4.1/` | 1 | 4635 | `FREEZE.json` | unrecorded |  |
| `rag-rescue-feasibility-20261127/new-batch-v4/` | 1 | 4484 | `FREEZE.json` | unrecorded |  |
| `rag-roadmap-20261128/` | 4 | 15913 | `EXECUTION-REPORT.md` `FREEZE-confirmation.json` `FREEZE-dev.json` `PREREG.md` | unrecorded |  |
| `rag-tes-explicit-file-rerank-20261127/` | 1 | 5282 | `QUALIFICATION-REPORT.md` | unrecorded |  |
| `rc3-promotion-20261125/` | 1 | 5234 | `PROMOTION-REPORT.md` | unrecorded |  |
| `rc3-qualification-20261125/` | 1 | 3250 | `FINAL-REPORT.md` | unrecorded |  |
| `repo-consolidation-20261125/` | 1 | 5646 | `CONSOLIDATION-REPORT.md` | unrecorded |  |
| `selection-recovery-20261126/` | 1 | 1920 | `SELECTION-RECOVERY-PREREGISTRATION.md` | unrecorded |  |

## Patches for rejected experiments

The ledger's rule 4 required keeping the patches for rejected experiments, but they lived in `/tmp`.
Both were still present and are mirrored byte-identically.

| file | bytes | experiment | verdict |
|---|---|---|---|
| `patches/e5-anchor.patch` | 2031 | E5 definition/aspect rank bonus (`ZVEC_RAG_DEFINITION_ANCHOR`) | NEGATIVE, reverted |
| `patches/e6-symbol-anchor.patch` | 6242 | E6 declaration-body delivery (`ZVEC_RAG_SYMBOL_ANCHOR`) | NEGATIVE, reverted |

## Ledger paths with no mirrored document

These are the cache paths the ledger names (or implies by id) for which **no document on the copy
list exists in the cache**. The cache holds only data trees, logs or scripts. Nothing was substituted
or summarised from them, so the path stays cache-only until someone writes the verdict.

| cache path | ledger id | verdict (from ledger) | what the cache actually holds |
|---|---|---|---|
| `fragment-coordinate-repair-20261126/` | E1a | defect: `X.cs` compared to bare stems → unreachable | `CHECKPOINT.md`, `CLEANUP-RECEIPT.txt`, `ledger/`, `packs/`, `results/`, `traces2/`. No receipt markdown. |
| `fragment-flow-20261126/` | — | unrecorded | `checkpoint.md`, `logs/`, `outputs2/`, `packs/`, `results/`, `traces2/`. |
| `fragment-ranking-20261126/` | — | unrecorded | same shape as above (`checkpoint.md` + data trees). |
| `discovery-selection-20261126/` | — | unrecorded | `checkpoint.md`, `corpus/`, `results/`, `rust-cases.json`, `src/`. |
| `rag-arch-20261128/e2-window/runs-e8-32k/`, `.../runs-e8-48k/` | E8 | 32k: −2 net, T19 **+4/−0**; 48k: +9 net, T19 **+6/−0**; assertions/MiB 133.7 → 100.0 → 67.6 | `runs-*` eval trees — excluded by the copy rule. The E8 prereg is `../17-ENTITY-GRANULARITY-AND-BUDGET-PLAN-20261129.md` §E8, not a cache document. |
| `e7-entity-unit-20261129/` | E7 | in flight | only `analyze.py` (8,635 bytes). No report yet. |
| `p22-ledger-20261128/` | P2-2/P2-3 | feature, compiles + unit-tested; **not** verified against a pre-existing index | `extract-file-records.py`, fixture `*.jsonl`/`*.json`, `index-fixture*.log`. No markdown. |
| `rag-overnight-review-20261128/` | — | unrecorded | empty directory; the ledger's `rag-overnight-review-*.md` does not exist in the cache. |
| `e5-20261114/`, `e6-20261114/`, `e7-20261114/`, `e8-20261114/`, `e8p1-20261114/`, `e8p2-20261115/`, `r0-20261114/`, `rag-requal-20261115/`, `rag-s1-20261115/`, `rag-s1b-20261115/`, `rag-refint-20261115/`, `rag-evidence-20261115/`, `rag-gq-20261115/`, `rag-gqr-20261115/`, `rag-gs-20261115/` | — | unrecorded | `receipts/` subdirectories hold `*.json` / `*.log` / hash manifests only (no markdown), e.g. `e6-20261114/receipts/e6-summary.json`. Not a document set, so not copied. |
| `api-optimize-ablation-20261127/` | — | unrecorded | `arms/`, `harness/`, `raw/`, `receipt-hashes.json`, `run_arm.py`. |
| `fragment-coordinate-repair-20261126/`, `e2-integration-20261112/`, `final-merge-20261115/`, `project-history-20261115/`, `worktree-archive-20261125T232207+0700/`, `rust-target-recovered-20261105/`, `build-cleanup-20261125T232110+0700/`, `cache-cleanup-20261125/`, `out-*` | — | unrecorded | build/cache housekeeping and output trees; no receipt documents matching the copy list. |

## Known duplicates, contradictions and gaps (recorded, not edited away)

- **Ledger self-contradiction, `fragment-coordinate-repair-20261126/`.** The E1a row names this directory
  as its receipt and gives a verdict ("defect: `X.cs` compared to bare stems → unreachable"), while the
  "Earlier rounds … verdict never written" table also lists the same directory. Both statements stand in
  the ledger; the directory itself holds no receipt document (see the table above).
- **E1b prereg is filed but unlinked.** `rag-arch-20261128/e1-anchored/PREREG.md` is a full prereg for the
  anchored-file-path change; the ledger's E1b row records `—` in the prereg column.
- **Byte-identical files kept twice** (both copies kept, since both paths are cited in different places):
  `csharp-sql-benchmark-v2-20261126/evidence/prior-index-v2-REPORT.md` =
  `csharp-sql-index-v2-20261126/REPORT.md`; `entity-anchored-span-replay-20261126/ENTITY-SCHEDULER-{PREREGISTRATION,REPORT}.md` =
  `rag-phase4-r11-20261127/evidence/…`; `rag-heldout-v2-20261127/freeze-receipt.json` =
  `rag-heldout-v2.1-20261127/freeze-receipt.json`; `rag-phase4-d04-20261127/invalid-run-1/{AUTHORITATIVE-REPORT,REPORT}.md`
  (and its `PREREGISTRATION.md` = the parent `PREREGISTRATION.md`);
  `r4-external-agent-20261120/r4-correction-delta-20261120/docs/r4-three-arm-preregistration-20261120.md` =
  `r4-longrun-20261121/review-bundle/docs/…`.
- **Equal size but different content** (not duplicates): `rag-phase5-heldout-eval-20261127/PHASE5-PREREGISTRATION.md`
  vs `PHASE5-PREREGISTRATION-v1.1-pre-doc-sync.md`; `e3-01/receipts/smoke-hybrid-report.md` vs
  `smoke-vector-report.md`.
- **Verdicts stated in a file name** that the ledger never recorded: `rag-narrow-recall-20261127/NOGO-REPORT.md`,
  `rag-fix-arm*/REPORT.md`, `rag-rescue-feasibility-20261127/ABC-REPORT.md`. These stay `unrecorded` here on
  purpose — reading them is the reviewer's job, not this index's.
- **No systematic reconciliation of figures.** Receipt text is left as written. The two E5/E6 headline
  numbers were spot-checked while building this index (`E5-PREREG.md` line 50–52: T19 0/0, whole set +14/−10;
  `e6-symbol-anchor-20261128/RECEIPT.md` line 77: T19 0/0) and agree with the ledger; the remaining rows were
  not checked, and this index does not certify any figure.

## Amendments after the first mirror (2026-11-29, parent session)

The rows above describe the **document** mirror and its totals (98 source directories, 168 documents,
926,996 bytes). Three additions and one deletion happened after it, on owner instruction; they are
recorded here rather than folded into the totals, because none of them is a receipt document.

| path | bytes | what it is | why it is here |
|---|---|---|---|
| `e10-per-file-cap-20261129/` | 232 KB in-repo | `E10-PREREG.md` (`8145bdae…`), `PRIOR-EVIDENCE.md` (read-only prior pass that killed the plain-cap design), `RECEIPT.md` (parent-corrected: 75 losses, not 78), `ANALYSIS.json`, `diag-on.jsonl`, `arm-{off,on}/RESULTS.json`, `e10-per-file-cap.patch` | E10 **NO-GO**: 770 → 528 hits (−31 %), 75 cases down, T19 net +4; cap bound 240/240 with refill at 100.28 % of bytes, so allocation was tested and lost. Arm `9dee324c`, reverted `e323de2c`. |
| `e9b-entity-exchange-20261129/` | 236 KB in-repo | `E9B-PREREG.md` (`88adce8a…`), `RECEIPT.md` (with parent note), `diag-on.jsonl`, `arm-{off,on}/RESULTS.json`, `e9b-entity-exchange.patch` | E9b **DOSE_NULL by threshold / NO-GO in practice**: 57 exchanges in 51/240 cases, net(T19) 0, 5 cases down (−12), total 770 → 758. Arm `cdb407d5`, reverted `adb91bed`. |
| `e13-candidate-pruning-20261129/` | 150 + 52 lines | `RESEARCH.md` (`33433abb…`), `BORROW-CHECK.md` | candidate-pruning source review, then a call-graph verification of four borrowed rules at pinned SHAs. **Errata: BORROW-CHECK supersedes specific claims in RESEARCH.md** — 11 misreadings, incl. `maxCandidates:100` never binding, the "pin" being a re-injection of the narrow pool's head (not a cut exemption), `computeAdaptiveK` being a cross-encoder batch size, Repowise's "no score floor" belonging to the zero-result rescue gate, and RAGFlow's fused score never being min-maxed. Neither file was edited; read them in that order. |
| `e2-window-cache-only/runs-e8-32k/`, `runs-e8-48k/`, `runs-e9c-utility/` | 38,584,000 (723 files) | the per-case `pack.json` bodies of the E8 (32k/48k budget) and E9c (utility selector) arms | the handoff listed these three run trees as **cache-only** ("⚠ copy before pruning", packs are large). They are delivered pack bytes, i.e. the evidence for the ledger rows `E8`/`E9c`, so they are copied byte-identically; their size is why they are a separate tree and not counted in the document totals. |
| `e11-entity-alloc-20261129/E11-PREREG.md` | 3,752 | prereg for E11, frozen **before** implementation | written by the parent session; `sha256 c8fb446be67666512e6f87c00fa95e96d687a89cdb754379c2bcfb3f9e342cdb`, identical to the copy in `~/.cache/zvec-grep/e11-entity-alloc-20261129/`. Ledger row is added only after the run. |
| `e11-entity-alloc-20261129/` | 256 KB in-repo (packs stay in the cache) | `E11-PREREG.md` (v3 `0994eff2…`, v1/v2 withdrawn before code), `RECEIPT.md` (`116f00e7…`), `COMPARE.json`, `diag-on.jsonl`, `run.log`, `binary.sha256`, `arm-{off,on}/RESULTS.json`, `e11-entity-alloc.patch` | E11 verdict **NEGATIVE**: net(T19) 0, loss(221) 1 (B64/rust29 2→0), total −2; 84 swaps in 68/240 packs, 1,221/1,305 density-eligible swaps refused by the no-growth invariant. Arm commit `c6181e0a`, reverted `893832e3`; patch also at `patches/e11-entity-alloc.patch`. |

**Deletion, same session:** `~/.cache/zvec-grep/rag-arch-20261128/target` (12 GB of Cargo build
artefacts, including `target/release/zg`) was removed to free disk (the host was at 99 %). Everything
that is evidence — receipts, preregs, `RESULTS*.json`, `runs-*` pack trees, `nodrift/SUMMARY.json` —
was outside `target/` and is untouched. Consequence to carry forward: `nodrift_gate.py` hardcodes
`BIN = ~/.cache/zvec-grep/rag-arch-20261128/target/release/zg`, so it must be pointed at the exact
binary hash of the arm being gated; it was never the provenance anchor anyway (ADR 0004: provenance is
the pack bytes plus the measured binary's `sha256`).
