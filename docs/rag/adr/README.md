# ADR index — zvec-grep RAG

> **Historical evidence — not current product authority.** This document records earlier RAG research/design or decision context. Current product/architecture/engineering contracts live in [`PRODUCT.md`](../../../PRODUCT.md), [`ARCHITECTURE.md`](../../../ARCHITECTURE.md), [`ENGINEERING.md`](../../../ENGINEERING.md), [`docs/specifications/`](../../../docs/specifications/README.md), and product-wide ADRs in [`docs/decisions/`](../../../docs/decisions/README.md). Paths/commands/status in this file may describe pre-reset or experimental code and are not current instructions.

Decisions that constrain future work. Format: context → decision → consequences → evidence. An ADR is
superseded by a later one, never edited away.

| id | decision | status |
|---|---|---|
| [0001](adr/0001-delivery-budget-24kib.md) | Delivery budget stays 24 KiB / 64 items | accepted |
| [0002](adr/0002-rank-prefix-selection.md) | Delivery is a rank prefix with first-fit-skip, not a value selector | accepted (E9 may revisit) |
| [0003](adr/0003-no-new-selection-layer.md) | No new selection layer without a reserve-checked gain | accepted |
| [0004](adr/0004-opt-in-flags-and-byte-gates.md) | Research changes ship as opt-in flags and must keep the default path byte-identical | accepted |
| [0005](adr/0005-single-tokeniser.md) | One shared tokeniser for every selector | accepted |
| [0006](adr/0006-no-guessing-anchors.md) | An ambiguous file stem or symbol name is never anchored | accepted |
| [0007](adr/0007-admission-ledger-shape.md) | The admission ledger is a deterministic sorted prefix, counts stay exact | accepted |
