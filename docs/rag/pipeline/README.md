# Pipeline — as-built, status and evidence

> **Project knowledge — RAG design/research evidence (not standalone canonical specification).** This document records ZVEC-GREP work accumulated during development; it is not obsolete merely because dated. Current canonical contracts are in [`PRODUCT.md`](../../../PRODUCT.md), [`ARCHITECTURE.md`](../../../ARCHITECTURE.md), [`ENGINEERING.md`](../../../ENGINEERING.md), [`docs/specifications/`](../../../docs/specifications/README.md), and product-wide [`docs/decisions/`](../../../docs/decisions/README.md). Specific proposals/statuses/paths here may be dated or superseded by later decisions/current source; technical rationale, constraints, measurements, and rejected approaches remain project knowledge and may be cited by canonical specs.

> Dated project-knowledge snapshot of the RAG pipeline/evidence. The linked [Pipeline v2 design](../implementation-plan.md) is part of that project knowledge, not the current implementation plan; canonical contracts/current work are governed by root specifications and [`PLAN.md`](../../../PLAN.md).

This folder describes the **query pipeline at the 2026-12-01 checkpoint**: code paths, byte loss,
experiments and open questions. Receipts stay in `../receipts/`.

**Current status (2026-12-27):** the core architecture reconciliation removed the `ZVEC_RAG_*`
environment switches from the production engine. The registry and measurements below remain
historical evidence for the source builds that implemented them; they do not describe current
behavior. The recovery runners now stop before executing an arm when its binary does not contain
the requested switches. See the current contract in [`retrieval-context-rag`](../../specifications/subsystems/retrieval-context-rag.md).

## Read in this order

| # | file | what it answers | status |
|---|---|---|---|
| 1 | [`AS-BUILT.md`](AS-BUILT.md) | what the research pipeline did, stage by stage, with code anchors and defaults | new (2026-12-01) |
| 2 | [`FLAGS.md`](FLAGS.md) | every `ZVEC_RAG_*` switch, its default, which branch carries it, whether it shipped | new (2026-12-01) |
| 3 | [`METRICS.md`](METRICS.md) | how the pipeline is measured, and the traps that produced wrong conclusions | new (2026-12-01) |
| 4 | [`PIPELINE-LOSS-STATE.md`](PIPELINE-LOSS-STATE.md) | where the gold bytes are lost, stage by stage, with the ceiling of the current profile | living — update in place |
| 5 | [`HANDOFF-20261201-EOD.md`](HANDOFF-20261201-EOD.md) | research close-out and open questions at 2026-12-01 | historical |
| 6 | [`LOOP-STATE.md`](LOOP-STATE.md) · [`LOOP-PROTOCOL.md`](LOOP-PROTOCOL.md) | the loop's current layer and its rules | living |
| 7 | [`PIPELINE-STRUCTURE-BRIEF-20261201.md`](PIPELINE-STRUCTURE-BRIEF-20261201.md) | the consultation brief that asked how the pipeline should be arranged | historical input |
| 8 | [`19-PIPELINE-FIX-PLAN-20261129.md`](19-PIPELINE-FIX-PLAN-20261129.md) · [`20-PIPELINE-FIX-PLAN-20261130.md`](20-PIPELINE-FIX-PLAN-20261130.md) · [`17-ENTITY-GRANULARITY-AND-BUDGET-PLAN-20261129.md`](17-ENTITY-GRANULARITY-AND-BUDGET-PLAN-20261129.md) | historical plans; read for intent, not as current state | historical |
| 9 | [`HANDOFF-20261129-RAG-EVIDENCE.md`](HANDOFF-20261129-RAG-EVIDENCE.md) · [`HANDOFF-20261130-REV7-INSTRUMENTATION.md`](HANDOFF-20261130-REV7-INSTRUMENTATION.md) · [`HANDOFF-20261201-STATE.md`](HANDOFF-20261201-STATE.md) | earlier handoffs, kept for provenance | superseded |
| 10 | [`UPSTREAM-SYNC-HANDOFF-20261201.md`](UPSTREAM-SYNC-HANDOFF-20261201.md) | what a merge with `upstream/main` would have to protect | open |
| 11 | [`diagrams/`](diagrams/) | rendered pipeline and stage-loss diagrams, plus their errata | evidence |

## What "complete" means here, and what is still missing

Covered now: the stage sequence with code anchors, the flag registry with defaults and branch provenance,
the byte-loss accounting with a stated ceiling, the measurement rules that have burned us, two handoffs,
the loop protocol, and rendered diagrams.

Still missing — do not pretend otherwise:

- **Index build path is not documented in this folder.** Chunking is 3 600 chars with 540 overlap
  (`rust/crates/zg-engine/src/extraction/code.rs:21-22`), entities carry `{id, file_id, source_range,
  content, fragments}` and **no structure** (no kind, parent, symbol, call edges), and the FTS tokenizer
  splits some identifiers in documents but not in queries. The owner has deferred index work; the facts
  are recorded in `HANDOFF-20261201-EOD.md` rather than specified here.
- **Per-stage invariants are not asserted anywhere.** `AS-BUILT.md` lists what each stage is *for*; the
  properties it guarantees (what cannot happen) are **UNKNOWN** and would need a written contract per
  stage before anyone should rely on them.
- **No resource budget is documented.** Query peak RSS 534 MiB on a 600-file corpus, engine only, is the
  only measurement; scaling with entity count is **UNKNOWN**.
- **At the 2026-12-01 checkpoint, main and the experiment branch diverged**: `main` carries 13 RAG flags, `work/behavior-card-20261201`
  carries 30. Every 240-case number quoted in these documents comes from the branch build. See
  [`FLAGS.md`](FLAGS.md#branch-provenance).
