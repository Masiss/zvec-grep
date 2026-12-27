# Audit ledger

| ID | Unit / hypothesis | Primary files and symbols | Risk | Status | Run |
|---|---|---|---|---|---|
| U01 | Surface dispatch and parity | `crates/zg/src/{main.rs,exec/**}`, `zg-cli`, `zg-transport-mcp`, `zg-daemon-protocol` | High | CÒN Ô CHƯA THỬ | map/drill partial |
| U02 | Workspace identity/config/auth/admission | `zg-engine/{workspace,config,authorization,api}` and callers | High | CÒN Ô CHƯA THỬ | drill partial |
| U03 | Scan/extraction/embedding/commit/coverage | `zg-engine/pipelines/indexing/**`, `extraction/**`, storage commit sink | High | CÒN Ô CHƯA THỬ | drill partial |
| U04 | Publish/incremental/recovery/read sessions/maintenance | `zg-engine/{storage,workspace,pipelines/indexing}` | Critical | CÒN Ô CHƯA THỬ | drill partial; no fault injection |
| U05 | Query planning, routes, ranking/fusion/filter/limit | `zg-engine/pipelines/indexed_search/**`, ranking/features | High | CÒN Ô CHƯA THỬ | drill partial; F01 |
| U06 | Context/RAG/model generation/evidence | `zg-engine/{context,rag,models}` | High | CÒN Ô CHƯA THỬ | source map + selection path |
| U07 | Daemon lifecycle/jobs/cancel/watchers | `zg-daemon/**`, protocol, transport callers | High | CÒN Ô CHƯA THỬ | drill partial |
| U08 | Native/model/host/observability/package boundaries | `zg-{llama-native,host-native,observability}`, `native`, npm/scripts | Medium | LOẠI TRỪ PHẦN LỚN | boundary/build-hook read only; no native probe |
| H01 | Mutation/manifest/coverage failure composition | U03 + U04 + read/retry paths | Critical | HYPOTHESIS CHƯA ĐƯỢC BÁC BỎ | source trace only |
| H02 | Direct/resident writer-query policy | U01 + U02 + U05/U07 | High | REFUTED TRONG PHẠM VI ENGINE TEST/DESIGN | source + test-source analysis; not executed |
| H03 | Recall/selection ordering and candidate-wide filtering | U05 | High | CÒN Ô CHƯA THỬ | source trace; no differential corpus probe |
| H04 | Identity/config/auth mismatch causes cross-workspace reuse | U02 + U04 + U07 | High | CHƯA TÌM THẤY COUNTEREXAMPLE; CHƯA THỬ END-TO-END | source trace only |
| H05 | Daemon cancellation/watcher/job completion mismatch | U07 + U02/U04 | High | CHƯA TÌM THẤY COUNTEREXAMPLE; CHƯA THỬ END-TO-END | source trace only |
| F01 | Unbounded limit overflows recall target | `indexed_search/pipeline/recall.rs` | Low | DEFECT · SOURCE-CONFIRMED | standalone debug/release arithmetic probes |
| F02 | Optional mtime encoding collision | `indexing/freshness_probe.rs` | Low | DEFECT · SOURCE-CONFIRMED | standalone canonicalization probe |
| H06 | Same-size/same-mtime content edit is missed | indexing status/no-op | Medium | REFUTED AGAINST CURRENT DOCUMENTED SNAPSHOT CONTRACT | inspected explicit test source; not executed |

## Probe technique tracking

- Differential: not run against a product binary; native dependencies unavailable.
- Metamorphic/state/batch: static path analysis only; no project harness run.
- Standalone executable probes: F01 debug and overflow-checks-off arithmetic; F02 optional-timestamp canonicalization.
- Existing project test files were inspected as evidence. No project test suite was executed.

## Environment/tooling events

- Target commit exists. Full commit tree is recorded in `map.md`; detached snapshot path is outside the repository. Snapshot path list matched all 9,098 tracked paths after excluding the failed temporary zvec index.
- Supplied worktree was initially clean at HEAD `76285e16e3610c23537c18d3f48100717c92b1a9`, nine commits beyond target. Final read-only check observed HEAD `4738ec77e6123aeda64a309232e6cd5d77f67af8` and status changes/untracked paths. Audit writes were confined to `/tmp`; status-listed audit/research file contents were not opened.
- Semantic zvec index setup auto-started for the temporary snapshot and failed with `ZG.ENGINE.STORAGE_FAILURE` / native WAL append failure while reading a project-knowledge path. No retrieval result was returned and no retry was made.
- Product Cargo integration was not run: no native `libzvec_c_api` or verified ORT runtime was present in the isolated environment; build hooks would acquire artifacts by default. Network/downloads were not used. `/tmp` had 1.6 GiB free at the pre-build check.
