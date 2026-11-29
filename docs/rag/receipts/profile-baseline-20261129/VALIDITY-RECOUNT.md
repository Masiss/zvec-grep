# Independent recount of the profile comparison (2026-11-29)

Validates `RECEIPT.md` (commit `e9f298b2`, binary `67e290f8…`) **without using the scorer**. An
`evidence-auditor` pass had no shell tool, so it refuted the item-shape suspicion by reading packs but could
not run the 240-case recount. This file runs it: assertion hits are never consulted; the metric is **gold
span bytes actually delivered**, from the benchmark spans and each pack item's byte range.

Reproduce: `/tmp/profile-coverage.py` (gold spans from the five frozen benchmarks, union of delivered byte
intervals per path, intersection with each gold span).

| arm | gold files all present | span ≥ 1 byte | **full span covered** | delivered bytes (Σ) | `gaps` recorded |
|---|---|---|---|---|---|
| fragment @ 50 (`arm-fragment`) | 228/240 | 211 | **171** | 5.8 MB | **none** |
| default @ 50 (`arm-default`) | 226/240 | 187 | **125** | 5.8 MB | `snippet_budget_exceeded` **3 563** |
| default @ 200 (`arm-legacy-d200`) | 234/240 | 194 | **130** | 5.9 MB | `snippet_budget_exceeded` **38 947**, `item_budget_exceeded` 408 |

- **27 cases** deliver gold bytes under `fragment` and **zero** under the default; only **3** the reverse.
- Delivered byte volume is the **same** (5.8 MB), and gold-file presence is nearly the same (228 vs 226):
  the default does not deliver less, it spends the bytes on different windows and then drops the remainder.

## What this establishes, and what it does not

1. **The −125 hits is not a grading artifact.** The scorer-free recount moves the same way and the same
   size (171 → 125 = 46 cases lose full coverage; hits fall 770 → 645). The auditor separately refuted the
   suspected shape defect (item field sets are identical between arms, byte offsets present in both).
2. **The mechanism is recorded in the packs themselves.** The default path emits **3 563
   `snippet_budget_exceeded` gaps per 240 cases** — it hands the writer more snippets than the byte budget
   admits and the writer drops the tail. At `--limit 200` the same defect explodes to **38 947** gaps (plus
   408 `item_budget_exceeded`). `fragment` emits **zero**.
3. **Depth does not repair it**: default @ 200 recovers only 5 fully-covered cases (125 → 130) at +21 % wall.

So audit point "no single budget owner" has a measured cost on the **default** path: ~46 of 240 cases lose
full span coverage (≈ −125 assertion hits, −16 %), while `fragment` plans inside the same 24 576 B and
drops nothing.

## Not established here

- Attribution between "Legacy selector quality" and "budget not planned": both are present in the default
  arm. Separating them needs one arm that keeps Legacy's item choice but plans the admission inside the byte
  budget (proposed as E16).
- Whether the 3 `snippet_budget_exceeded`-free default cases are benchmark-suspect (no); no case failed to
  appear in both arms' packs in a way that suggests a gold/coverage defect.

## Correction (2026-11-29, after the E16 seam check) — the mechanism sentence above is wrong

Point 2 of "What this establishes" says the writer "drops the tail". It does not. `assemble`
(`crates/zg-engine/src/api/evidence.rs:167-260`) walks the selector's items in order and, when an item
does not fit the remaining bytes, records `SnippetBudgetExceeded` and **`continue`s** — it skips that item
and goes on, so later small items still fit. The production Legacy path (`context.rs:273 → :1139`) also
returns every candidate uncapped, so nothing is truncated before the writer.

What the numbers mean under the correct mechanism: the delivered set is the **selector's order** walked
until the byte budget is exhausted, with non-fitting items skipped. The 3 563 gaps are therefore *refused
admits* (an item that did not fit at its turn), not a dropped tail, and the 46 lost cases are cases where
the gold-bearing item sits behind items that already consumed the budget — an **ordering and granularity**
problem, not a truncation bug. The measured facts in the table above are unaffected; only this sentence is.

Consequence for the plan: an arm that makes selection plan the byte budget (E16) is **INERT** by
construction — the admission rule it would add is the writer's existing rule — so E16 was cancelled before
implementation (`docs/rag/receipts/e16-legacy-budget-20261129/E16-INERT.md`). The default-path gap is a
design difference (entity-level pool of 50 vs fragment pool of 380, plus ordering), which is an owner
decision, not a bug fix.
