# E17 (Phase C) — stop filling the pack with slivers (PREREG, frozen before code)

Frozen 2026-11-29, before implementing the flag. This is Phase C of `19-PIPELINE-FIX-PLAN`, re-specified as an
**efficiency** arm after two measurements changed its premise:

- The writer does **not** drop a tail: `assemble` walks the selector's order, records
  `SnippetBudgetExceeded` for an item that does not fit and **continues** (`api/evidence.rs:224-230`). Packs
  fill because later *small* items still fit — p50 leaves 7 B free.
- The fragment profile binds on the **item cap in only 7/240 cases**, so "byte-first fill when the item cap
  binds" has almost no population. What does exist is the tail of **clipped slivers**: `accept_with_caps`
  calls `clip_fragment_overlap`, and a fragment that is 90 % already delivered contributes a small piece that
  is still admitted, spending an item slot and bytes on a few dozen bytes of redundant text.

## Hypothesis

The last few admitted items are slivers whose evidence value per byte is near zero. Stopping admission when the
marginal contribution collapses makes the pack smaller and more precise **without losing assertions**.

## Change under test

`ZVEC_RAG_EARLY_STOP=1` (default **off**), in the fragment fit loop only:

1. For each candidate, compute `new` = bytes that survive `clip_fragment_overlap` (already computed).
2. If `new < 128 B` **and** the previous 2 candidates were also `< 128 B`, stop admitting (the walk ends; the
   pack keeps what it has). Item cap and byte cap still apply as before.
3. Nothing else changes: no reorder, no cap per file, no threshold on score, no writer change.

## Arms (same binary, `sha256` recorded both)

- `off`: `PREFLIGHT-v3.1.base_environment`, `--limit 50`.
- `on`: same + `ZVEC_RAG_EARLY_STOP=1`.

240 frozen cases, `--mode direct`, `--refresh off`.

## Metrics

Assertion hits (imported scorer); **scorer-free full-span coverage** (`profile-coverage.py`); delivered bytes
and items (median, p10, total); number of items per case (`<128 B` sliver count before the rule); precision =
gold bytes delivered / delivered bytes; wall. Report the ten cases with the largest byte drop and any hit loss.

## Frozen gates

1. **POSITIVE (efficiency)** iff **hits ≥ 765** (non-inferiority within 5 of 770), **full-span cases ≥ 169**
   (within 2 of 171), **total delivered bytes ≤ 23,500** (≥ 4 % down), and **no case loses ≥ 2 hits**.
2. **NEGATIVE** if hits < 765, or any case loses ≥ 3 hits, or full-span < 166.
3. **DOSE_NULL** if median item count falls by < 1 item: the rule does not fire and there is nothing to conclude.
4. No default change, no push. If POSITIVE the flag stays off by default and the finding is "packs carry
   ~n % dead tail bytes"; promoting it is a separate decision.

## What this arm cannot show

It cannot raise hits: dropping tail bytes does not create evidence. A hit gain would mean the saved bytes were
re-spent on better items, which this rule explicitly does not do (no re-fill). So the only accepted outcome is
"same answers, fewer bytes", and a hit **loss** is the risk being measured.

## Limits

Exposed cohorts; one run per arm; the 128 B / 2-consecutive constants are the preregistered dose, not tuned.
