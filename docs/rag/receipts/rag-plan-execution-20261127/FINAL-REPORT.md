# RAG full-plan execution — final report

Status: **DONE through Phase 6, with default-off controlled deployment.**

## Outcome

The opt-in direct exact-file/header evidence route is implemented, qualified and
deployed in the local runtime. `ZVEC_RAG_DIRECT_FILE_HEADERS` remains **off by
default** and is absent from the daemon environment. No both-split held-out
quality-improvement claim is made.

## Phase results

| Phase | Result | Key evidence |
|---|---|---|
| 1 — engine port | PASS | Real `ContextResult.items` integration; 24/24 flag-off parity; C# v2 only D10 changes |
| 2 — Rust measurement | PASS gates, no gain | R10 3/3, R09 preserved, exact 7/30 unchanged |
| 3 — benchmark v3 | PASS | D07/D12 query context repaired without gold change; direct 3/12 all-gold, 7/25 exact |
| 4 — R11 arm | KEEP development | R11 3/3, R10 3/3, D11 byte-identical; not ported |
| 4 — D04 arm | KEEP development | D04 1/1, C# exact 5→6; not ported |
| 5 — held-out v1.1 | PASS non-regression gates | 16 cases/352 invocations; no exact/all-gold gain; p95 ON/C0 = 1.0 both splits |
| 6 — release/deploy | PASS | Clean commit build, packaging/loader/parity, rollback rehearsal, controlled deploy |

## Checkpoint and release

- Project checkpoint commit: `2c93560ffdcdaa2f41dd1d399a42f2073cbdc9fd`
- Branch: `work/recover-rag-evidence-20261126` (one commit ahead of origin, not pushed)
- Full engine suite: **856 passed, 0 failed, 28 ignored**
- Clean release `zg` SHA-256:
  `5a307127b5f3fdc3118b1596f4816eaca5dd21aefdfbb1a2166e55cc8da1384d`
- Native libraries unchanged and verified:
  - `libzvec_c_api.so` `5093c7d722304b0efaa7425f206456ca902dc377d5a0ae8056f1c5c010fe763e`
  - `libonnxruntime.so.1` `3c8181b339025dd18899916357e74290029722e1d5a5778b4071a733f813420d`
- Release parity: 24/24 flag-off; C# v2 only D10 changed; offline scores reproduced.

## Deployed runtime and rollback

- Wrapper: `/home/masis/.local/bin/zg`
- Wrapper SHA-256: `024b8d5f0f9a055a5ef7a6033c87a8c01af1872e0bf9b27b06d0b41d0bd67668`
- Installed candidate: `/home/masis/.local/bin/zg-2c93560`
- Daemon PID: `3159531`, port `7999`, health `{"status":"ok"}`, MCP toolset agent.
- Rollback binary retained:
  `/home/masis/.local/bin/zg-6b6f294`, SHA-256
  `c09061e08de538904cbdb610c13918175affbea114b621e8aa51dd6f0d34056c`.
- Wrapper backup and runtime hashes:
  `~/.cache/zvec-grep/rag-release-checkpoint-20261127/deployment/`.
- Isolated old→new→old daemon rollback rehearsal on port 7998: PASS.
- Post-deploy clean build-info, loader, direct vector search, health and server
  status checks: PASS.

## Current bottleneck trace (held-out v1.3 + offline arms)

Held-out v1.3 fixes gold boundary/indentation and HR01/HR05 doc-comment defects.
On unchanged C0 packs this raises Rust all-gold from 2/8 to 7/8 and C# from 4/8 to
5/8 without any engine change.

Two separately preregistered offline selection arms now close the remaining
selection losses:

- Rust A1 same-entity continuation: held-out Rust **8/8 all-gold, 10/10 exact**.
- C# ARM-C1 path-facet byte reserve: HC03/HC06 recovered, held-out C#
  **7/8 all-gold, 7/8 exact**, precision up and tokens down.

The sole remaining held-out miss is C# **HC04**. Its index contains three
entities, but C0 raw recall misses the middle contract/leave/timekeeping entity.
Identifier FTS or semantic facet decomposition can recall it; rank-only selection
then needs route-aware source completion. This is query planning/schema linking,
not extraction or reindex.

No arm was ported or deployed. Detailed investigation:
`~/.cache/zvec-grep/rag-bottleneck-investigation-20261127/INVESTIGATION-REPORT.md`.
C# follow-up:
`~/.cache/zvec-grep/rag-csharp-followup-20261127/REPORT.md`.

## Important limitations

- Held-out C# changes only HC05 and improves precision/tokens slightly without an
  exact/all-gold gain; Rust held-out packs are identical.
- The D04 and R11 arms are development KEEP results only. They are not integrated
  into the deployed engine and need separate preregistration/held-out work before
  any port.
- The direct-file route is opt-in and default-off; this deployment does not enable
  it for normal user queries.
- Timing is a single development-host campaign, not a production p95 guarantee.
- The branch was not pushed.

## Artifact roots

- Execution checkpoint:
  `~/.cache/zvec-grep/rag-plan-execution-20261127/`
- Phase 1/2: `~/.cache/zvec-grep/direct-file-engine-phase1-20261126/`
- Phase 3: `~/.cache/zvec-grep/rag-phase3-benchmark-v3-20261127/`
- Phase 4 R11: `~/.cache/zvec-grep/rag-phase4-r11-20261127/`
- Phase 4 D04: `~/.cache/zvec-grep/rag-phase4-d04-20261127/`
- Phase 5: `~/.cache/zvec-grep/rag-phase5-heldout-eval-20261127/`
- Release/deploy: `~/.cache/zvec-grep/rag-release-checkpoint-20261127/`

## Selection-recovery follow-up checkpoint — `801add8`

The follow-up ports the previously offline-only arms and closes HC04:

- Rust A1 and C# C1: 40/40 engine packs match frozen offline packs; 24/24
  flag-off parity. Rust held-out is 8/8 all-gold and 10/10 exact; C# is 7/8.
- C# Phase 2 multi-facet SQL source completion: only HC04 changes; C# held-out
  reaches 8/8 all-gold and 8/8 exact. No reindex or hard-coded schema name.
- Selector hardening fixes provenance dedupe, post-clipping item caps, opt-in
  tie order and reserve-tier starvation.
- Full engine suite: 889 passed, 0 failed, 28 ignored.
- HC04 p95 is 3.01s for C1 and 3.01s for C1+facet (20 measured samples/arm).
- Project checkpoint commit: `801add835fcb9163c2fd63e9cac5d42ec4f8edc3`; branch is
  two commits ahead of origin and not pushed. New flags remain default-off; the
  running daemon is unchanged.

Full evidence: `~/.cache/zvec-grep/rag-engine-port-20261127/`.
