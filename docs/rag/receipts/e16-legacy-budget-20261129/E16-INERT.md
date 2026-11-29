# E16 — INERT: the seam the prereg names does not exist (cancelled before implementation)

Prereg: `E16-PREREG.md`, sha256 `c4e3b4511e0892cd04368e8546552e251c3fd95a85122173b475d0e8dd7148df`. Code
inspected in `/home/masis/src/zvec-grep-rust-rag-20261126` at HEAD `f5a895f3`. No product code, no build,
no arm, no revert — nothing was written to the engine.

## Verified facts

1. **The named target is test-only.** `fragment_recovery.rs:949` opens `#[cfg(test)] mod tests`;
   `legacy_baseline_select` at `:1066` is the in-test comparator, not the product selector.
2. **And it already has the specified semantics.** Same function, `:1121`:
   `if used.saturating_add(cost) > byte_budget { continue; }` — an item that does not fit is skipped, the
   walk continues, `while selected.len() < item_budget` still ends the loop. The prereg's change under test
   is the code already there, so the arm would be a literal no-op: `off` and `on` byte-identical.
3. **The production Legacy path is elsewhere and does not own admission.** `context.rs:273` dispatches
   `SelectionMode::Legacy => select_and_rank_context_items(...)` (`context.rs:1139`), which returns every
   candidate in coverage-priority then global-RRF order with no byte cap. The cap is the pack writer's:
   `api/evidence.rs:133 assemble`, which at `:224-230` records `SnippetBudgetExceeded` and **continues**
   (`:232-238` likewise for `ItemBudgetExceeded`) — it skips a non-fitting snippet and keeps admitting
   later ones; it does not truncate a tail.

## What the packs already show

`profile-baseline-20261129/arm-default` (240 packs, `--limit 50`): **8 437 admitted items + 3 563
`snippet_budget_exceeded` gaps**, and `items + gaps == 50` for **240/240** cases (median 34 / 16, worst 18
/ 32, e.g. `B64-csharp11` = 38 + 12). A break-on-first-overflow writer would stop recording gaps after the
break and could not account for all 50 candidates in every case; per-request skip-and-continue does, and
still admits 18 items in the case with 32 gaps.

## Verdict

**INERT — seam does not exist as prereg'd, E16 cancelled before implementation, nothing reverted because
nothing was written.** Both candidate implementations are ruled out by code, not by measurement: the
prereg's target is inert (test-only, already skip-based), and a production implementation could only remove
the gap records — the admitted pack set would be the same items in the same order, because the writer
already admits by "fits in remaining budget, else continue".

## Correction, not a result

The parental mechanism sentence in `profile-baseline-20261129/VALIDITY-RECOUNT.md` — the writer "drops the
tail" — is **wrong**: it skips non-fitting snippets and continues, so the 3 563 gaps are *refused admits*,
not a truncated tail. That sentence made a selector-side budget plan look able to recover the 46 full-span
cases; under the writer's real semantics it cannot change one admitted byte. This file reports the
correction, not an E16 result (see the correction appended to `VALIDITY-RECOUNT.md`). Falsifying the
premise needs an ordering/utility arm on the default path — an owner decision, not an E16 rerun.
