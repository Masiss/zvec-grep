# E16 — the default path plans admission inside the byte budget (PREREG, frozen before code)

Frozen 2026-11-29, before implementing the flag.

## Evidence that motivates it (measured, scorer-free)

`docs/rag/receipts/profile-baseline-20261129/VALIDITY-RECOUNT.md`: on the same binary and the same 240 frozen
cases, the product default (`SelectionMode::Legacy`, no `ZVEC_RAG_*` set) delivers **645 / 927** assertion
hits and covers the **full** gold span in **125** cases, against **770 / 927** and **171** for the fragment
profile. Delivered byte volume is identical (5.8 MB) and gold-file presence nearly identical (226 vs 228), so
the default does not deliver less — it spends the same bytes differently and **drops the remainder**.

The packs name the mechanism: the default arm records **3 563 `snippet_budget_exceeded` gaps** across 240
cases (**38 947** at `--limit 200`, plus 408 `item_budget_exceeded`), the fragment arm records **none**.
`legacy_baseline_select` (`fragment_recovery.rs:1066`) orders candidates by utility but its loop is
`while selected.len() < item_budget` — it never consults `byte_budget`, so the writer admits snippets until
the cap and drops everything after, with a gap.

## Hypothesis

Of the 46 cases that lose full span coverage, the dominant part is **admission without a budget**, not the
Legacy utility function: the item that carries the gold span is dropped by the writer, not outranked. If
selection admits in utility order and **skips** an item that does not fit instead of letting the writer drop
the tail, full-span coverage should recover a large share of the gap at unchanged delivered bytes.

## Change under test

`ZVEC_RAG_LEGACY_BUDGET_PLAN=1` (**default off**, strict boolean), read in `SelectionPolicy`, applied in
`legacy_baseline_select` only:

1. Track `used` bytes of admitted content.
2. In the utility loop, an item whose `content.len()` would push `used` past `byte_budget` is **skipped**
   (the walk continues, so a smaller later item can fill the space) — the same skip semantics FIX-3 gave the
   fragment cursor.
3. `item_budget` still ends the loop; nothing else changes — no change to the utility function, no
   reordering, no clipping, no fragment-flow involvement, no pack-writer change.

## Arms (same binary, `sha256` recorded both arms)

- `off`: default profile — every `ZVEC_RAG_*` absent (`--strip-env ZVEC_RAG_`), nothing else.
- `on`: same, plus `ZVEC_RAG_LEGACY_BUDGET_PLAN=1` (the harness must apply `--extra-env` **after**
  `--strip-env`, or the flag is stripped with the prefix; prove that with one case).

Same 240 cases, `--limit 50`, `--mode direct`, `--refresh off`.

## Metrics

Assertion hits (imported scorer), **scorer-free full-span coverage** (`profile-coverage.py`, gold spans ×
delivered byte ranges), `gaps` by code and cases with any gap, delivered bytes/items, `items_cap_bound`,
median wall. Report the per-case delta distribution and the ten biggest changes.

## Frozen gates

1. **POSITIVE** iff on-arm **hits ≥ 700** (recovers ≥ 55 of the 125), **full-span cases ≥ 155**, **gaps fall
   to ≤ 5 % of cases**, **cases losing ≥1 hit ≤ 5**, and **total ≥ +30**.
2. Also require: no case over 24 576 B or 64 items; median delivered bytes within ±1 % of off (the fix must
   re-allocate, not shrink or grow the pack).
3. **FALSIFIER**: gaps drop to ~0 but hits improve by < 20 ⇒ truncation was not the binding cause and Legacy
   utility quality is; then E16 is NEGATIVE and the default-path question becomes a selector-design
   question, not a budget-ownership one.
4. If POSITIVE, the flag stays; **flipping the product default is a separate owner decision** and is not part
   of this arm (no default change, no push).

## Limits

One run per arm; default profile only; fragment profile untouched; assertions proxy answerability; CPU share
of embedding not measured.
