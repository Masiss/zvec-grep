# Phase D retrieval score report

**Status: exploratory.** The host has no OS-enforced task isolation. This report scores retrieval evidence only; there is no generated-answer model, so it makes no answer-correctness claims.

## Integrity and scoring method

- The frozen question set matches the custody manifest. `validation-gold.enc` decrypted in memory and its SHA-256 matched the manifest. No plaintext gold was written or included here.
- The receipt checksum ledger verified with zero failures. The final `rg-read-manifest.json` SHA-256 is `2b075526f793d4b9dbbd7808897949e72923a6e8b23c69b42ffec07755c0296c`.
- Baseline hybrid and H1 use only `h1-views-fused`; separate-view outputs were excluded. RG uses the final literal-match output and final context reads; `empty-stdin-*` was excluded.
- `F` = frozen target file visible in the result. `E` = a result entity from that file is visible. `A` = target fragment acquisition. `S` = target-fragment selection through a delivered content range. `U` = useful source confirmed against the frozen usefulness criteria. `?` means the receipt did not allow a safe path-to-fragment join; `—` means not applicable.
- Entity or enclosing ranges were not counted as target-fragment hits. Several diagnostic loaded-fragment records expose file IDs but do not provide a verified file-path join independent of enclosing entity ranges. Those acquisition scores remain `?`, not credited. Content-range/path joins that could not be verified are also `?`.
- RG columns are `F / M / R / U`: target file surfaced, literal match inside a frozen target span, source read covering that span, and useful target source read. RG has no entity metric.

## Per-task results

| Task | Type | Baseline hybrid F/E/A/S/U | H1 fused F/E/A/S/U | RG F/M/R/U | H1 vs baseline U | H1 vs RG U | Public evidence |
|---|---|---|---|---|---|---|---|
| C-DAP-01 | positive | N/N/?/N/N | N/N/?/N/N | N/N/N/N | tie | tie | No frozen target file in displayed results or RG reads. |
| C-DAP-02 | positive | N/N/?/N/N | N/N/?/N/N | N/N/N/N | tie | tie | No frozen target file in displayed results or RG reads. |
| C-DAP-03 | positive | N/N/?/N/N | N/N/?/N/N | N/N/N/N | tie | tie | No frozen target file in displayed results or RG reads. |
| C-DAP-04 | positive | N/N/?/N/N | N/N/?/N/N | N/N/N/N | tie | tie | No frozen target file in displayed results or RG reads. |
| C-NEW-01 | positive | N/N/?/N/N | N/N/?/N/N | N/N/N/N | tie | tie | No frozen target file in displayed results or RG reads. |
| C-NEW-02 | positive | N/N/?/N/N | N/N/?/N/N | N/N/N/N | tie | tie | No frozen target file in displayed results or RG reads. |
| C-NEW-03 | positive | Y/Y/Y/Y/Y | Y/Y/Y/N/N | N/N/N/N | loss | tie | `corpus/newtonsoft/Src/Newtonsoft.Json.Tests/Documentation/SerializationTests.cs`: both arms acquired the same fragment; baseline content range 146–199 contains the frozen callback target lines, while H1 range 101–154 stops before them. Evidence: `receipts/newtonsoft/quality/C-NEW-03/{baseline-hybrid,h1-views-fused}.{stdout,stderr}`. |
| C-NEW-04 | positive | N/N/?/N/N | N/N/?/N/N | N/N/N/N | tie | tie | No frozen target file in displayed results or RG reads. |
| C-DAP-CTRL-01 | positive | Y/Y/Y/N/N | Y/Y/Y/Y/N | N/N/N/N | tie | tie | `corpus/dapper/Dapper/SqlMapper.Async.cs`: H1 content range 1317–1351 overlaps the frozen target fragment but misses the initial-connection-state portion, so it is partial and not useful under the frozen criterion. Both arms acquired the target fragment; baseline delivered ranges 1035–1074 and 1047–1069 do not overlap it. Evidence: `receipts/dapper/quality/C-DAP-CTRL-01/{baseline-hybrid,h1-views-fused}.{stdout,stderr}`. |
| C-NEW-CTRL-01 | ambiguous control | —/—/—/—/— | —/—/—/—/— | —/—/—/— | N/A | N/A | No unique frozen target span exists for this ambiguous question. Retrieval presence cannot resolve the ambiguity without a specified target contract and input order. |
| C-DAP-CTRL-02 | negative control | Y/Y/?/N/N | Y/Y/?/N/N | N/N/N/N | tie | tie | `corpus/dapper/Dapper/SqlMapper.cs`: baseline ranges 1569–1587 and 1571–1577 and H1 range 368–402 do not overlap the frozen control support spans. A baseline-only acquired-range signal remains path-unjoined (`A=?`) and is not credited as delivery. Evidence: `receipts/dapper/quality/C-DAP-CTRL-02/{baseline-hybrid,h1-views-fused}.{stdout,stderr}`. |

## Aggregate comparison

- Target-file/entity reachability: baseline hybrid and H1 each surfaced a frozen target file on 3 tasks (2 positive tasks and the negative control); RG surfaced none.
- Complete useful-source delivery: baseline hybrid 1 task (C-NEW-03), H1 fused 0, RG 0. H1 had one partial selected range on C-DAP-CTRL-01 that did not meet the frozen usefulness criteria. Baseline hybrid had one acquired-range signal on C-DAP-CTRL-02 that H1 did not; its acquisition-to-path join remains unresolved, so it is not credited as delivery.
- H1 versus baseline hybrid by complete useful-source delivery on the 9 positive tasks: 8 ties, 0 wins, 1 loss. The loss is C-NEW-03, where baseline delivered the full frozen callback span and H1 did not.
- H1 versus RG by complete useful-source delivery on the 9 positive tasks: 9 ties, 0 wins, 0 losses.
- Negative control C-DAP-CTRL-02: no complete useful source was delivered by any arm. A baseline-only acquisition signal remains path-unjoined (`A=?`). No false-premise answer regression can be measured without an answer model.
- Ambiguous control C-NEW-CTRL-01 remains N/A.

## Evidence and caveats

Search diagnostics report loaded byte ranges and delivered `content_range` values, but several records could not be joined to file paths without relying on an enclosing entity range. Those rows are explicitly unresolved. RG did not expose a frozen target file, target-span literal match, or qualifying read on any task. FTS/vector diagnostics and unfused H1 views were not counted as delivered gains.
