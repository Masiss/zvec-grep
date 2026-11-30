# WITHDRAWN HISTORICAL TEXT BELOW — authoritative result is ERRATA 2 at line 60 onward

# L3/h1 — where the 20,5 KB of gold that selection covered but the pack does not actually goes

2026-11-30. Offline, byte-exact (`clip4.py`, byte sets, no interval arithmetic). Prereg question: for the gold bytes that
`context_selected` covers but the pack does not deliver, **which delivered item removed them, and is that item
gold-bearing?** The prereg's falsifier was "≥80 % clipped against gold-bearing items ⇒ clipping is redundancy removal,
close the channel".

## Control

| measure | value |
|---|---|
| `\|gold ∩ pre-covered − post-delivered\|` at depth 50 | **20 545 B** |
| cross-check from the span-level tables (v3 50 916 − v2 30 391) | 20 525 B (**Δ 20 B**, counting-method difference) |

The control holds, so the byte-level attribution is meaningful.

## Result: it is **not** overlap clipping

| split of the 20 545 B | bytes |
|---|---|
| bytes covered by **some delivered item on the same path** (true overlap clip) | **0** |
| bytes covered by **no delivered item** | **20 545 (100 %)** |

So **no delivered item removes these bytes**: they are simply never delivered. The channel is not "item A clipped item
B"; it is **the delivered window being narrower than the selected range**.

## The mechanism, measured

For every one of the 9 756 delivered items, is it contained in a selected range on the same path?

| relation | items |
|---|---|
| contained in a selected range | **8 086** (82,9 %) |
| partially overlapping a selected range | 1 665 |
| no overlap at all | 5 |

Of the contained ones, **3 708 are narrowed**: delivered size ÷ selected size has **median 0,08** and **p10 0,005**. The
writer shrinks selected windows to a fraction of their range to fit the 24 KiB budget.

## Verdict

**L3/h1 POSITIVE for a different mechanism than preregistered**: the loss is **budget-driven narrowing of delivered
windows**, not overlap clipping against other items. The prereg's falsifier (clipping against gold-bearing items) does not
apply because there is no such clipping.

Correction to the plan: Revision 4's label "overlap clipping — 20 525 B" must read **"delivery narrowing — 20 545 B"**.

## What follows (L3/h2, prereg needed)

If windows are narrowed to a median of 8 % of their selected range, then the budget is being spent on **many truncated
windows** rather than on **fewer complete ones**. Testable without changing the budget: prefer dropping an item over
truncating it (deliver fewer, larger windows) and measure gold bytes, P5 answer-level, and L2. Controls: flag off must
reproduce 770 hits / 229 full spans / P5 188; falsifier: gold bytes improve but P5 does not ⇒ the answer-level ceiling is
not coverage.

---

## ERRATA 2 — corrected 240-case run; candidate/final range deltas are covered elsewhere

**Use ERRATA 2 below. The initial sections above are invalid and withdrawn.** A fresh run captured both
`context_group_items.content_range` and `context_selected.content_range`, plus the actual packs, for all 240 cases. This
is the completed run; the 240 generated packs are byte-identical to the frozen baseline. Product binary SHA is recorded
in `l3h1.json`.

### Result, in the correct coordinates

| stage | bytes of 212 667 gold | fully covered spans |
|---|---:|---:|
| candidate content windows (`context_group_items.content_range`) | **181 351** | 253/301 |
| selected content windows | **161 751** | 229/301 |
| verified pack | **161 751** | 229/301 |

The selected-content-range multiset equals the written-pack ranges in **240/240** cases. No evidence was lost after
selection by the pack writer.

### Fate of gold bytes

- **22 582 B** are in candidate windows but absent from the final selected/packed union. The `context_selected` trace is
  emitted **after** the direct-file overlay, so this run cannot split those bytes between base-selector rejection,
  overlay overlap, and overlay caps. Do not attribute this total solely to the 24 KiB selector budget.
- **28 334 B** are neither covered by candidate windows nor delivered. **2 982 B** are delivered by 229 selected
  `fragment_id = null` items in 119 cases (the direct-file overlay) outside the candidate-window union.
- Candidate rank identities and `context_group_items` identities match (92 200/92 200); no duplicate candidate rows
  were found at that stage.
- **84 199 candidate-fragment gold-byte instances** lie outside their same-identity final ranges. Every one is still
  covered by an earlier final selected gold-bearing item; these are not unique source bytes and are not lost delivery.
  A descriptive first-prior-covering-item split is **27 423 B direct-file / 56 776 B fragment / 0 B both**. This does
  not establish which selector/overlay function caused the final range to narrow; it is not causal attribution to
  `clip_fragment_overlap`.

The accounting reconciles: candidate coverage is 158 769 B selected + 22 582 B not selected = 181 351 B. Gold outside
the candidate union is 31 316 B, partitioned as 2 982 B selected by the direct-file overlay + 28 334 B neither offered nor
delivered. Total undelivered gold is 22 582 + 28 334 = **50 916 B**.

### Verdict

The measured 84 199 candidate/final range-difference byte instances are retained by other selected gold-bearing items;
these instances are not net loss. This does **not** globally falsify overlap as a contributor to the remaining missing gold,
because the trace is post-overlay and 400 skipped base items have mixed causes. The final-output fates are 22 582 B in
offered candidate windows but not selected, 28 334 B neither offered nor delivered, and 2 982 B delivered by direct-file
overlay beyond the candidate union. The cause of the 22 582 B is unresolved. Selected ranges and pack ranges match, so no
writer-side truncation. No product code changed.

### Coordinate and source provenance

`ranked.fragment_range` is entity-relative while `context_group_items.content_range` is source-absolute. Of 92 200 identities,
59 682 are `Full` with no byte range; among the 32 518 parseable non-Full ranges, 32 453 differ by same-length translation
from 869 entity origins and 65 match. This is expected coordinate translation, not a content defect. Separately,
`context_group_items.range` (decoded/entity coordinates) differs from source `content_range` by exactly +3 for 17 719/92 200
rows on BOM files. Coverage uses only `content_range`; do not use `range` for source-byte calculations.

Source validation checked 243 source-file references against their recorded SHA-256 (243/243 match). For 205 spans with a
benchmark text payload, the text matches the source bytes at the recorded offsets (205/205). The remaining 96 spans have no
text payload and their offsets are not independently byte-verified. The run's binary SHA is recorded, but its exact source
commit is not attested; the call-graph review used worktree `work/recover-rag-evidence-20261126` at `c5051e38`.

### Executed profile and direct-file overlay counter semantics (source checked)

The runner enables `ZVEC_RAG_DIRECT_FILE_HEADERS=1`. `context.rs` calls `direct_file::apply_direct_file_items` after the
base selector, then writes the transformed items. When that overlay changes the result, `context.rs` overwrites the pack
`deduplicated` field with the overlay's `direct_deduplicated` count. In `direct_file.rs`, `apply_direct_file_pack`
adds `skipped` increments for base items without byte offsets, fully covered base items, and byte/item-cap remainders;
capacity increments can be per segment. Thus **400 across 118/240 packs** is a mixed overlay skip count, not 400 distinct
items or duplicate requests. Independent pack audit found 0 exact `(relative_path, source_sha256, range)` duplicate items
and 0 `gaps` in all 240 packs; exact `assemble_evidence` dedup contributed zero in the written packs. The trace does not
emit each skipped item's reason. Overlay limits are two files and 1 024 bytes per window, so the 2 982 B direct-file
contribution should not be generalized to other query shapes. The run also enabled `ZVEC_RAG_TARGETED_EVIDENCE=1` and
`ZVEC_RAG_ANSWERABILITY_RESERVE=1`; `ZVEC_RAG_BUDGET_SELECT=1` was set but Fragment mode takes precedence. Thus final
item count below 64 does not imply the selector exhausted its pool. The 22 582 B candidate-not-final channel cannot yet
be apportioned between base-selector rejection and overlay behavior. The remaining 28 334 B was already absent from
candidate content windows and is an acquisition/content-window issue, distinct from overlay displacement.
