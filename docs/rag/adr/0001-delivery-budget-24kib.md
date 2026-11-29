# ADR 0001 — the delivery budget stays 24 KiB / 64 items

**Status:** accepted (2026-11-29). Supersedes the simulation-only rationale recorded in the
2026-11 phase-1 notes.

## Context

The product goal is one engine call returning enough cited evidence, so the budget is both a quality knob
and a token cost. Before this date the 24 KiB figure rested on a *simulation* over already-truncated packs
(4 KiB 517 → 24 KiB 754 assertions) plus an owner decision, not on a live run.

## Decision

Keep `ZVEC_RAG_BYTE_BUDGET=24576` and `ZVEC_RAG_ITEM_BUDGET=64` as the default. Do not raise the global
budget as a way to improve quality.

## Consequences

- The hard 19-case class stays room-bound: it improves monotonically with budget (+4 at 32 KiB, +6 at
  48 KiB, zero losses) — but that is a token purchase, not an engineering fix.
- Efficient gains must come from spending bytes better (clip instead of skip, evict by value density) or
  from a conditional second call, not from a larger default.
- Any budget change requires the owner, a token-cost measurement, and a re-run of the L2 partition.

## Evidence

Live three-arm run, same binary, 240 cases: 24 KiB 770 assertions, 32 KiB 768 (+10/−12, T19 +4/−0),
48 KiB 779 (+26/−17, T19 +6/−0); assertions per MiB 133.7 → 100.0 → 67.6.
See `docs/rag/17-ENTITY-GRANULARITY-AND-BUDGET-PLAN-20261129.md` §E8 and `docs/rag/EXPERIMENT-LEDGER.md`.
