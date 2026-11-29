# E7 — entity-granularity delivery: receipt

**Verdict: NEGATIVE — reverted.** `net(T19) = 0` (POSITIVE needs `>= +5`, NEGATIVE is `<= +1`).
Both arms: 240 cases, 0 errors, **770 hits / 927 assertions each**; 0 assertions gained, 0 lost, gold
bytes identical (161,751 B) and delivered byte precision 2.7729 % → 2.7696 %. `NODRIFT_OK` (128/128
off, 240/240 on). Instrumentation: **80,606 pieces / 68.0 MB skipped for the byte cap** across the 240
cases (125 of them carrying gold, 120,214 B), identical in both arms — the delivery unit is not the
binding sub-problem, admission/fitting is. The experiment code is **not in the tree**: the worktree is
back at `a11a28d6` (874-test engine suite, green) and the patch is kept at
`e7-entity-unit.patch` (sha256 `daed0530…7b6f04`).

Worktree `/home/masis/src/zvec-grep-rust-rag-20261126`, branch `work/recover-rag-evidence-20261126`,
base HEAD `a11a28d6` (the 2c tokeniser merge + a formatting commit). Plan of record:
`docs/rag/17-ENTITY-GRANULARITY-AND-BUDGET-PLAN-20261129.md` §E7.

## 1. Frozen gates (written before measuring)

| Gate | Rule |
|---|---|
| Default path unchanged | `nodrift_gate.py` with the flag unset ⇒ `NODRIFT_OK`: 128/128 off packs byte-identical to the frozen off receipts, 240/240 on packs byte-identical to the frozen on receipts. |
| POSITIVE | `net(T19) >= +5` **and** the other 221 cases lose at most 3 assertions. |
| NEGATIVE | `net(T19) <= +1`. |
| Between | inconclusive; recorded, not promoted. |
| Arms | `e2-window/run_arm.py` with `{"ZVEC_RAG_ENTITY_UNIT":"1"}` and an OFF arm from the same binary. Frozen `base_environment` (24576 B / 64 items, fragment flow, rank-only, TES + answerability reserve, direct-file headers). |
| Instrumentation | Per case in both arms: pieces skipped for the byte cap, their bytes, the room left at each skip, and how many carried gold bytes (same span matching as `run_quality.score`). |
| Out of scope | L2 holdout partition and the 20-case reserve are the parent's; not run here. |

Acceptance for the code itself, independent of the gate: engine suite green with the flag off, packs
byte-identical to base, and with the flag on no item without verified bytes, no item above
`ENTITY_UNIT_CAP`, item count ≤ 64, delivered bytes ≤ budget.

## 2. Design as implemented

New module `rust/crates/zg-engine/src/pipelines/indexed_search/entity_unit.rs`, hooked in
`build_context_result` (`context.rs`) after every selector/overlay and **before**
`apply_request_budget`.

1. Delivered items are grouped by `(relative_path, entity_id)`. Items without an entity identity
   (direct-file `LexicalMatch`, no `file_sha256`) pass through untouched.
2. **Where the entity span comes from.** `ContextItem::range`, which
   `search_plan_to_context_items` fills with `hit.entity.source_range()` (BOM-shifted into raw file
   byte offsets). `EntityMetadata` carries no span, so this is the only entity-level source span the
   delivered surface has. `range` is in decoded-text coordinates while `content_range` and every
   evidence request use original source bytes, so the span is first moved into source offsets with the
   existing `source_bom_shift` + `shifted_text_range` rule (wrapped as `shift_content_range`); for a
   UTF-8 BOM file the two spaces differ by 3 bytes. The span is accepted only when it is a
   `ContentRange::Text` with `end > start` and **every** member's `content_range` lies inside it;
   otherwise the group keeps its fragments (`refused_outside_span`).
3. Emit **one** item for the group when `span_len <= ENTITY_UNIT_CAP` (4096 B). The delivered content
   is the file bytes of that span, read back with `read_source_range` (the same reader
   `verify_delivered_ranges` uses), so `content == bytes on disk` by construction.
4. Budget. The selector already fitted `items` into `policy.delivery_byte_cap()` (`byte_budget`, or
   the coverage cap in coverage mode). The rewrite charges **growth** against
   `cap - bytes_before`: a group is coalesced only when `span_len - member_bytes <=` the room left, so
   the delivered total never exceeds the cap the selector fitted into and no item is dropped. A body
   *smaller* than its members (overlapping windows) returns room to later groups.
5. Contract preserved: `content_role`, `coverage_group`, `selection_reason`, `status` (freshness),
   `entity_id`, `file_sha256`, `metadata`, `outline`, `trace` — all inherited from the earliest
   member; `fragment_id` stays the earliest member's fragment as the lineage seed (the delivered span
   is a superset of it). `query_groups`/`matched_by` merge across members via the existing
   `merge_query_group_matches`/`merged_matched_by`. `excerpt_range` becomes `None` and
   `content_range == range`, exactly the shape `context_item_target` produces for a whole-entity
   (`Range::Full`) fragment. Ranks are renumbered in delivery order, as `fragment_recovery::finish`
   already does.
6. Order. Slots are sorted by `(earliest member rank, relative_path, byte start)`; `sort_by_key` is
   stable, so equal keys keep the selector's order.
7. Scope guard. The rewrite runs only when `items` is the rendered surface (the same predicate
   `apply_request_budget` now shares), so a legacy per-group rendering is never half-rewritten.

Delivered-surface instrumentation (`rust/crates/zg-engine/src/pipelines/indexed_search/delivery_diag.rs`,
`ZVEC_RAG_SKIP_DIAG_FILE`, append-only JSONL, inert when unset): every piece `accept_with_caps`
(`fragment_recovery.rs`) refuses is recorded with its path, file sha, byte range, bytes, the room it
could not use and its fragment id; the item-cap refusals and the entity-unit counters are recorded on
the same row. `accept_with_caps` first-fit-with-skip was split into two explicit branches
(item cap / byte cap) with identical behaviour.

### Tests added (10)

`entity_unit.rs` (9): `fragments_of_one_entity_become_the_entity_body`,
`body_over_the_cap_keeps_its_fragments`, `body_that_does_not_fit_the_remaining_room_keeps_its_fragments`,
`overlapping_fragments_of_one_body_shrink_instead_of_growing`,
`member_outside_the_entity_span_is_left_alone`, `unreadable_source_keeps_its_fragments`,
`distinct_entities_keep_the_order_of_their_earliest_rank_then_path_then_start`,
`bom_files_shift_the_entity_span_into_source_offsets`,
`items_without_an_entity_identity_are_untouched`.
`selection.rs` (1): `entity_unit_is_opt_in_and_the_coverage_cap_is_the_delivery_cap_there`.

Engine suite: **884 passed, 0 failed, 28 ignored** at HEAD+patch (base 874 at `a11a28d6`, which already
includes the 2c tokeniser tests, + 10), command in §7. `cargo fmt -p zg-engine` clean; `cargo clippy
-p zg-engine --lib --all-targets` reports nothing for the two new modules.

## 3. Gate: default path unchanged

`python3 /home/masis/.cache/zvec-grep/rag-arch-20261128/nodrift_gate.py` with `ZVEC_RAG_ENTITY_UNIT`
unset, run synchronously in one call (`timeout 2400`, 9m36s), on the measured binary
`sha256 5b7f21ba…f843fc7`:

```
off v31: 32/32
off H1: 80/80
off H3: 128/128
on v31: 32/32
on B64: 96/96
on H1: 144/144
on H2: 192/192
on H3: 240/240
NODRIFT_OK
```

128/128 flag-off packs and 240/240 flag-on packs byte-identical to the frozen receipts. The default
path is unchanged.

## 4. Arms

Same binary (`5b7f21ba…f843fc7`, copied to `/tmp/zg-e7`), `e2-window/run_arm.py`, frozen
`base_environment`, arms run back to back (off, then on), one extra env var for the instrumentation
in both arms (`ZVEC_RAG_SKIP_DIAG_FILE`), plus `ZVEC_RAG_ENTITY_UNIT=1` in the on arm only.

| Arm | Cases | Errors | Hits | Assertions |
|---|---:|---:|---:|---:|
| OFF | 240 | 0 | 770 | 927 |
| ON (`ZVEC_RAG_ENTITY_UNIT=1`) | 240 | 0 | 770 | 927 |

- total gain 0 / loss 0 / **net 0**
- **T19** (19 all-or-nothing cases): gain 0 / loss 0 / **net 0** ⇒ *NEGATIVE* by the frozen rule
  (`net(T19) <= +1`)
- other 221 cases: gain 0 / loss 0 — no case lost an assertion, so the second half of the POSITIVE
  rule is satisfied but the first is not.

Per-case detail: 67 of 240 packs changed by bytes, 19 changed their delivered union, **no case changed
an assertion**. Cases whose delivered union changed (assertion vectors identical):

| case | off union B | on union B | delta | off precision | on precision |
|---|---:|---:|---:|---:|---:|
| B64/csharp21 | 24171 | 24553 | +382 | 1.80% | 1.77% |
| B64/rust29 | 24300 | 24479 | +179 | 0.61% | 0.61% |
| H1/HC22 | 24220 | 24267 | +47 | 2.84% | 2.84% |
| H1/HR04 | 20962 | 22480 | +1518 | 0.99% | 0.93% |
| H1/HR09 | 24436 | 24457 | +21 | 2.84% | 2.84% |
| H1/HR14 | 24064 | 24425 | +361 | 0.94% | 0.92% |
| H1/HR21 | 24346 | 24457 | +111 | 0.00% | 0.00% |
| H2/SC04 | 23235 | 23688 | +453 | 5.76% | 5.65% |
| H2/SC06 | 23901 | 24013 | +112 | 1.95% | 1.94% |
| H2/SC14 | 24036 | 24150 | +114 | 4.45% | 4.43% |
| H2/SC19 | 23614 | 23858 | +244 | 2.89% | 2.86% |
| H2/SR20 | 23008 | 24186 | +1178 | 0.00% | 0.00% |
| H3/TC01 | 24103 | 24153 | +50 | 1.45% | 1.45% |
| H3/TC02 | 23865 | 23979 | +114 | 4.46% | 4.44% |
| H3/TR02 | 20962 | 22480 | +1518 | 0.95% | 0.89% |
| H3/TR11 | 24256 | 24316 | +60 | 0.66% | 0.65% |
| v31/H3C12 | 24312 | 24498 | +186 | 2.97% | 2.94% |
| v31/H3R10 | 24354 | 24529 | +175 | 6.20% | 6.16% |
| v31/H3R11 | 24091 | 24188 | +97 | 0.72% | 0.72% |

The other 48 cases changed only the *sum* of delivered item bytes (the same union is now covered by
fewer, larger items), never the union itself and never an assertion.

### Byte precision before/after (computable, all 240 packs re-scored with `run_quality.score`)

| Set | Arm | Items | Delivered union B | Gold B | Precision | Gold byte coverage |
|---|---|---:|---:|---:|---:|---:|
| all 240 | OFF | 9756 | 5,833,342 | 161,751 | 2.7729% | 76.06% |
| all 240 | ON | 9618 | 5,840,262 | 161,751 | 2.7696% | 76.06% |
| T19 | OFF | 763 | 464,346 | 2,406 | 0.5181% | 20.89% |
| T19 | ON | 759 | 464,393 | 2,406 | 0.5181% | 20.89% |

Raw item bytes went 5,833,342 → 5,866,020 (+32,678) but the delivered **union** only 5,833,342 →
5,840,262 (+6,920): the rewrite spent 21 % of its growth on bytes that were already inside the
delivered union, i.e. it mostly replaced filler with body text that the union already covered. Gold
bytes are **identical** in both arms (161,751 / 2,406), so E7 moved no gold byte into or out of any
pack; the precision it lost (−0.0033 pp) came from non-answering body text.

### Contract checks with the flag on (from the 240 ON packs)

- 0 integrity errors (sha, range, content, item cap, byte cap) in both arms.
- max items 64 (cap 64), max delivered union 24,576 B (cap 24,576 B) — the growth clause held.
- No item was dropped to make room: coalescing is refused instead of evicting.

### Entity-unit counters (sum over the 240 ON cases, from the delivery sink)

| groups offered | coalesced | coalesced B | refused: over cap | refused: growth | refused: outside span | refused: unreadable | items | bytes (pre-budget) |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 8,147 | 6,095 (74.8 %) | 2,830,684 | 1,061 (13.0 %) | 991 (12.2 %) | 0 | 0 | 9756 → 9618 | 5,833,342 → 5,866,020 |

### Why it cannot move assertions on this corpus

The index's **entity is not the function**. Sampling the delivered entities of `B64/rust14` (33 items,
31 entities): the fragments sit inside entities of 29,352 B (`arg_matches.rs`), 19,319 B and 24,453 B
(`command.rs`) — whole impl blocks or files — while the delivered windows are 800–1800 B. Extending
"three partial windows of the right function" to "the function" is not available at entity granularity
here: the entity span is 12–30× the window, so `ENTITY_UNIT_CAP` (4096 B) refuses exactly the groups
that have something to gain (1,061 refusals, 13 %), and the 6,095 groups it does coalesce were
already delivered whole — in that sample 23 of 31 groups had `span == delivered`; across all 240 cases
the 6,095 coalesced groups grew by only 32,678 B in total (mean +5.4 B per group), and the item list
fell by 138, so nearly every coalesced group was a single-item group whose span it already covered.
The 2.7 % byte precision the plan wants to fix is a **fragment-vs-entity** mismatch, not a
**fragment-vs-window** mismatch.

## 5. Skip instrumentation (the E9 finding, measured)

`accept_with_caps` (`fragment_recovery.rs:655`) first-fits with skip: a piece that does not fit the
remaining bytes is dropped and the room goes to later, smaller pieces. Counted per case in **both**
arms (identical, because the skip happens in the selector, before the E7 rewrite):

| Set | Pieces skipped for bytes | Their bytes | Gold-carrying pieces | Their gold bytes | Cases with any skip | Cases with a gold skip | Item-cap skips |
|---|---:|---:|---:|---:|---:|---:|---:|
| all 240 | 80,606 | 68,010,126 | 125 | 120,214 | 234 | 65 | 44 |
| T19 | 6,256 | 4,833,878 | 9 | 5,929 | 18 | 6 | 9 |

Room left at the skip: mean 12–20 B (the selector fills the pack to the last item that fits), so each
skip is a *symptom of a full pack*, not of a badly sized item: 68 MB of candidate text is discarded per
240 cases (≈283 KB per case) against 24 KiB delivered — a 12:1 admission ratio. Nine of the T19 skips
would have delivered gold bytes, which is the E9a/E9b lever, not an E7 one.

### Per-case fixtures skipped by the byte cap (identical in both arms)

| case | skips | skipped B | mean room B | gold-carrying skips | gold B | item-cap skips |
|---|---:|---:|---:|---:|---:|---:|
| B64/csharp1 | 0 | 0 | - | 0 | 0 | 5 |
| B64/csharp10 | 345 | 261042 | 19.2 | 4 | 5706 | 0 |
| B64/csharp11 | 348 | 232419 | 16.8 | 0 | 0 | 0 |
| B64/csharp12 | 334 | 243775 | 16.6 | 0 | 0 | 0 |
| B64/csharp13 | 334 | 207424 | 10.5 | 0 | 0 | 0 |
| B64/csharp14 | 21 | 6854 | 132.2 | 0 | 0 | 0 |
| B64/csharp15 | 397 | 338407 | 41.3 | 8 | 6942 | 0 |
| B64/csharp16 | 4 | 1120 | 31.0 | 0 | 0 | 1 |
| B64/csharp17 | 365 | 276639 | 15.6 | 0 | 0 | 0 |
| B64/csharp18 | 357 | 319029 | 17.0 | 0 | 0 | 0 |
| B64/csharp19 | 389 | 191558 | 22.2 | 0 | 0 | 0 |
| B64/csharp2 | 13 | 8997 | 294.5 | 0 | 0 | 1 |
| B64/csharp20 | 362 | 247695 | 14.3 | 0 | 0 | 0 |
| B64/csharp21 | 385 | 331238 | 67.7 | 0 | 0 | 0 |
| B64/csharp22 | 362 | 286161 | 22.5 | 0 | 0 | 0 |
| B64/csharp23 | 356 | 234832 | 28.1 | 0 | 0 | 0 |
| B64/csharp24 | 359 | 271903 | 35.1 | 0 | 0 | 0 |
| B64/csharp25 | 351 | 262179 | 11.0 | 0 | 0 | 0 |
| B64/csharp26 | 355 | 274639 | 24.3 | 0 | 0 | 0 |
| B64/csharp27 | 350 | 257164 | 5.5 | 0 | 0 | 0 |
| B64/csharp28 | 354 | 295473 | 23.5 | 0 | 0 | 0 |
| B64/csharp29 | 373 | 331056 | 30.2 | 0 | 0 | 0 |
| B64/csharp3 | 354 | 298794 | 17.8 | 0 | 0 | 0 |
| B64/csharp30 | 379 | 316406 | 14.5 | 3 | 4404 | 0 |
| B64/csharp31 | 369 | 252869 | 11.6 | 3 | 4408 | 0 |
| B64/csharp32 | 379 | 253308 | 13.1 | 0 | 0 | 0 |
| B64/csharp4 | 348 | 290441 | 48.2 | 0 | 0 | 0 |
| B64/csharp5 | 343 | 260614 | 5.8 | 0 | 0 | 0 |
| B64/csharp6 | 331 | 211185 | 1.2 | 0 | 0 | 0 |
| B64/csharp7 | 337 | 200063 | 12.7 | 0 | 0 | 0 |
| B64/csharp8 | 365 | 239247 | 24.2 | 0 | 0 | 0 |
| B64/csharp9 | 369 | 313301 | 54.0 | 4 | 5000 | 0 |
| B64/rust1 | 328 | 240822 | 50.7 | 0 | 0 | 0 |
| B64/rust10 | 343 | 277617 | 25.5 | 3 | 3620 | 0 |
| B64/rust11 | 331 | 225559 | 28.3 | 0 | 0 | 0 |
| B64/rust12 | 343 | 297861 | 37.3 | 0 | 0 | 0 |
| B64/rust13 | 329 | 198103 | 21.7 | 1 | 311 | 0 |
| B64/rust14 | 361 | 271976 | 64.8 | 3 | 1472 | 0 |
| B64/rust15 | 345 | 220983 | 15.2 | 4 | 1067 | 0 |
| B64/rust16 | 339 | 234333 | 17.0 | 0 | 0 | 0 |
| B64/rust17 | 308 | 237638 | 16.9 | 0 | 0 | 0 |
| B64/rust18 | 352 | 190375 | 20.7 | 1 | 307 | 0 |
| B64/rust19 | 331 | 274072 | 27.5 | 0 | 0 | 0 |
| B64/rust2 | 334 | 254949 | 22.0 | 5 | 7151 | 0 |
| B64/rust20 | 353 | 261022 | 11.2 | 0 | 0 | 0 |
| B64/rust21 | 358 | 276573 | 16.7 | 0 | 0 | 0 |
| B64/rust22 | 349 | 214155 | 14.2 | 1 | 471 | 0 |
| B64/rust23 | 325 | 231678 | 35.8 | 0 | 0 | 0 |
| B64/rust24 | 330 | 225724 | 12.5 | 0 | 0 | 0 |
| B64/rust25 | 323 | 230031 | 27.2 | 1 | 487 | 0 |
| B64/rust26 | 331 | 220185 | 19.4 | 1 | 686 | 0 |
| B64/rust27 | 339 | 279987 | 25.6 | 1 | 771 | 0 |
| B64/rust28 | 350 | 260735 | 31.8 | 0 | 0 | 0 |
| B64/rust29 | 356 | 314845 | 28.6 | 0 | 0 | 0 |
| B64/rust3 | 321 | 262377 | 24.2 | 1 | 1019 | 0 |
| B64/rust30 | 342 | 243548 | 31.3 | 0 | 0 | 0 |
| B64/rust31 | 359 | 280693 | 32.1 | 0 | 0 | 0 |
| B64/rust32 | 328 | 217768 | 24.6 | 2 | 1014 | 0 |
| B64/rust4 | 325 | 250862 | 29.3 | 0 | 0 | 0 |
| B64/rust5 | 364 | 204531 | 20.1 | 2 | 1159 | 0 |
| B64/rust6 | 340 | 245309 | 30.4 | 0 | 0 | 0 |
| B64/rust7 | 332 | 248839 | 26.3 | 0 | 0 | 0 |
| B64/rust8 | 326 | 238929 | 36.3 | 0 | 0 | 0 |
| B64/rust9 | 313 | 246227 | 15.7 | 3 | 2116 | 0 |
| H1/HC01 | 671 | 615523 | 43.3 | 0 | 0 | 0 |
| H1/HC02 | 345 | 418124 | 21.0 | 0 | 0 | 0 |
| H1/HC03 | 738 | 853065 | 33.3 | 2 | 1736 | 0 |
| H1/HC04 | 357 | 432068 | 43.2 | 0 | 0 | 0 |
| H1/HC05 | 380 | 413542 | 16.2 | 0 | 0 | 0 |
| H1/HC06 | 338 | 400566 | 11.3 | 0 | 0 | 0 |
| H1/HC07 | 355 | 302083 | 2.3 | 0 | 0 | 0 |
| H1/HC08 | 351 | 428262 | 11.7 | 0 | 0 | 0 |
| H1/HC09 | 349 | 308796 | 21.4 | 0 | 0 | 0 |
| H1/HC10 | 760 | 781488 | 35.7 | 0 | 0 | 0 |
| H1/HC11 | 351 | 349219 | 32.4 | 0 | 0 | 0 |
| H1/HC12 | 369 | 455287 | 30.8 | 0 | 0 | 0 |
| H1/HC13 | 363 | 289511 | 24.0 | 0 | 0 | 0 |
| H1/HC14 | 349 | 318997 | 24.9 | 0 | 0 | 0 |
| H1/HC15 | 350 | 392743 | 70.4 | 0 | 0 | 0 |
| H1/HC16 | 355 | 268449 | 26.4 | 0 | 0 | 0 |
| H1/HC17 | 349 | 330483 | 53.1 | 0 | 0 | 0 |
| H1/HC18 | 359 | 328813 | 32.2 | 3 | 4747 | 0 |
| H1/HC19 | 340 | 301077 | 23.3 | 0 | 0 | 0 |
| H1/HC20 | 340 | 266530 | 15.8 | 0 | 0 | 0 |
| H1/HC21 | 374 | 366063 | 41.6 | 1 | 737 | 0 |
| H1/HC22 | 341 | 330831 | 17.2 | 0 | 0 | 0 |
| H1/HC23 | 344 | 293765 | 23.8 | 1 | 1079 | 0 |
| H1/HC24 | 364 | 325219 | 24.7 | 0 | 0 | 0 |
| H1/HR01 | 340 | 243243 | 17.7 | 0 | 0 | 0 |
| H1/HR02 | 340 | 284172 | 55.1 | 2 | 2074 | 0 |
| H1/HR03 | 342 | 308627 | 18.9 | 0 | 0 | 0 |
| H1/HR04 | 0 | 0 | - | 0 | 0 | 6 |
| H1/HR05 | 313 | 223084 | 12.0 | 0 | 0 | 0 |
| H1/HR06 | 344 | 278033 | 35.0 | 0 | 0 | 0 |
| H1/HR07 | 377 | 299998 | 29.3 | 0 | 0 | 0 |
| H1/HR08 | 379 | 250602 | 36.7 | 1 | 771 | 0 |
| H1/HR09 | 372 | 271332 | 33.4 | 0 | 0 | 0 |
| H1/HR10 | 351 | 241559 | 32.2 | 1 | 165 | 0 |
| H1/HR11 | 346 | 276306 | 36.6 | 0 | 0 | 0 |
| H1/HR12 | 365 | 283540 | 15.1 | 0 | 0 | 0 |
| H1/HR13 | 354 | 265018 | 14.6 | 1 | 770 | 0 |
| H1/HR14 | 350 | 266281 | 30.3 | 0 | 0 | 0 |
| H1/HR15 | 42 | 30770 | 216.7 | 0 | 0 | 0 |
| H1/HR16 | 337 | 286363 | 56.6 | 0 | 0 | 0 |
| H1/HR17 | 349 | 301874 | 30.2 | 0 | 0 | 0 |
| H1/HR18 | 347 | 301375 | 49.3 | 2 | 2241 | 0 |
| H1/HR19 | 353 | 293599 | 17.2 | 0 | 0 | 0 |
| H1/HR20 | 347 | 291437 | 27.2 | 0 | 0 | 0 |
| H1/HR21 | 363 | 351048 | 44.7 | 2 | 861 | 0 |
| H1/HR22 | 344 | 260151 | 32.1 | 0 | 0 | 0 |
| H1/HR23 | 0 | 0 | - | 0 | 0 | 9 |
| H1/HR24 | 321 | 254941 | 33.0 | 0 | 0 | 0 |
| H2/SC01 | 386 | 508186 | 32.6 | 0 | 0 | 0 |
| H2/SC02 | 366 | 470510 | 26.7 | 0 | 0 | 0 |
| H2/SC03 | 350 | 296229 | 40.8 | 0 | 0 | 0 |
| H2/SC04 | 349 | 397407 | 36.2 | 0 | 0 | 0 |
| H2/SC05 | 351 | 345132 | 9.9 | 0 | 0 | 0 |
| H2/SC06 | 306 | 355478 | 80.5 | 0 | 0 | 0 |
| H2/SC07 | 333 | 393413 | 33.4 | 0 | 0 | 0 |
| H2/SC08 | 355 | 427403 | 9.6 | 0 | 0 | 0 |
| H2/SC09 | 360 | 323386 | 16.8 | 0 | 0 | 0 |
| H2/SC10 | 358 | 371271 | 36.7 | 0 | 0 | 0 |
| H2/SC11 | 350 | 379112 | 36.2 | 0 | 0 | 0 |
| H2/SC12 | 338 | 321813 | 49.9 | 0 | 0 | 0 |
| H2/SC13 | 349 | 293888 | 28.2 | 0 | 0 | 0 |
| H2/SC14 | 333 | 324533 | 27.0 | 0 | 0 | 0 |
| H2/SC15 | 340 | 298626 | 20.0 | 0 | 0 | 0 |
| H2/SC16 | 355 | 225042 | 13.6 | 0 | 0 | 0 |
| H2/SC17 | 344 | 239767 | 28.6 | 0 | 0 | 0 |
| H2/SC18 | 346 | 225597 | 17.5 | 1 | 1764 | 0 |
| H2/SC19 | 345 | 297677 | 6.2 | 1 | 674 | 0 |
| H2/SC20 | 352 | 282246 | 15.3 | 0 | 0 | 0 |
| H2/SC21 | 347 | 293756 | 13.2 | 0 | 0 | 0 |
| H2/SC22 | 343 | 223837 | 5.6 | 0 | 0 | 0 |
| H2/SC23 | 371 | 279781 | 17.2 | 0 | 0 | 0 |
| H2/SC24 | 355 | 307556 | 11.9 | 0 | 0 | 0 |
| H2/SR01 | 350 | 295422 | 26.1 | 0 | 0 | 0 |
| H2/SR02 | 295 | 265531 | 23.4 | 1 | 322 | 0 |
| H2/SR03 | 325 | 259830 | 41.6 | 1 | 554 | 0 |
| H2/SR04 | 332 | 304837 | 20.7 | 0 | 0 | 0 |
| H2/SR05 | 346 | 277935 | 13.5 | 0 | 0 | 0 |
| H2/SR06 | 354 | 297457 | 13.1 | 0 | 0 | 0 |
| H2/SR07 | 363 | 329802 | 69.6 | 1 | 1777 | 0 |
| H2/SR08 | 301 | 262185 | 45.8 | 0 | 0 | 0 |
| H2/SR09 | 42 | 30770 | 216.7 | 0 | 0 | 0 |
| H2/SR10 | 294 | 233995 | 22.9 | 0 | 0 | 0 |
| H2/SR11 | 353 | 214718 | 20.2 | 1 | 25 | 0 |
| H2/SR12 | 369 | 281078 | 21.7 | 1 | 20 | 0 |
| H2/SR13 | 333 | 225560 | 10.0 | 0 | 0 | 0 |
| H2/SR14 | 294 | 233995 | 22.9 | 3 | 1163 | 0 |
| H2/SR15 | 0 | 0 | - | 0 | 0 | 10 |
| H2/SR16 | 363 | 309663 | 39.4 | 1 | 247 | 0 |
| H2/SR17 | 327 | 265990 | 30.4 | 0 | 0 | 0 |
| H2/SR18 | 342 | 285111 | 20.7 | 1 | 1274 | 0 |
| H2/SR19 | 348 | 307697 | 61.9 | 0 | 0 | 0 |
| H2/SR20 | 342 | 238884 | 19.2 | 0 | 0 | 0 |
| H2/SR21 | 299 | 241789 | 46.5 | 0 | 0 | 0 |
| H2/SR22 | 361 | 369033 | 29.8 | 1 | 1800 | 0 |
| H2/SR23 | 357 | 244517 | 19.0 | 0 | 0 | 0 |
| H2/SR24 | 344 | 222780 | 23.7 | 2 | 579 | 0 |
| H3/TC01 | 336 | 419174 | 27.5 | 0 | 0 | 0 |
| H3/TC02 | 349 | 373703 | 20.3 | 0 | 0 | 0 |
| H3/TC03 | 353 | 336066 | 24.0 | 0 | 0 | 0 |
| H3/TC04 | 369 | 344885 | 27.1 | 0 | 0 | 0 |
| H3/TC05 | 374 | 330052 | 44.2 | 0 | 0 | 0 |
| H3/TC06 | 736 | 844684 | 4.3 | 0 | 0 | 0 |
| H3/TC07 | 359 | 410507 | 60.8 | 0 | 0 | 0 |
| H3/TC08 | 347 | 399053 | 9.8 | 0 | 0 | 0 |
| H3/TC09 | 343 | 326014 | 20.9 | 0 | 0 | 0 |
| H3/TC10 | 359 | 343425 | 11.5 | 0 | 0 | 0 |
| H3/TC11 | 349 | 359436 | 54.3 | 0 | 0 | 0 |
| H3/TC12 | 351 | 324578 | 18.3 | 0 | 0 | 0 |
| H3/TC13 | 364 | 330826 | 22.2 | 0 | 0 | 0 |
| H3/TC14 | 353 | 228480 | 50.8 | 0 | 0 | 0 |
| H3/TC15 | 293 | 273456 | 23.8 | 2 | 2945 | 0 |
| H3/TC16 | 354 | 334023 | 32.8 | 0 | 0 | 0 |
| H3/TC17 | 340 | 215062 | 86.3 | 0 | 0 | 0 |
| H3/TC18 | 334 | 320327 | 27.7 | 1 | 47 | 0 |
| H3/TC19 | 370 | 282440 | 23.3 | 0 | 0 | 0 |
| H3/TC20 | 341 | 332522 | 42.9 | 1 | 1476 | 0 |
| H3/TC21 | 59 | 30539 | 184.6 | 0 | 0 | 0 |
| H3/TC22 | 370 | 321055 | 28.8 | 0 | 0 | 0 |
| H3/TC23 | 358 | 280586 | 19.3 | 1 | 1726 | 0 |
| H3/TC24 | 13 | 6726 | 289.1 | 0 | 0 | 1 |
| H3/TR01 | 381 | 297530 | 25.9 | 0 | 0 | 0 |
| H3/TR02 | 0 | 0 | - | 0 | 0 | 6 |
| H3/TR03 | 302 | 202575 | 6.3 | 0 | 0 | 0 |
| H3/TR04 | 356 | 258408 | 48.3 | 2 | 910 | 0 |
| H3/TR05 | 357 | 289241 | 17.9 | 1 | 1637 | 0 |
| H3/TR06 | 347 | 272489 | 33.4 | 0 | 0 | 0 |
| H3/TR07 | 338 | 277733 | 35.1 | 2 | 880 | 0 |
| H3/TR08 | 327 | 274390 | 26.8 | 0 | 0 | 0 |
| H3/TR09 | 358 | 259711 | 17.4 | 0 | 0 | 0 |
| H3/TR10 | 374 | 287186 | 12.8 | 0 | 0 | 0 |
| H3/TR11 | 358 | 272658 | 34.8 | 3 | 5334 | 0 |
| H3/TR12 | 375 | 275467 | 19.8 | 2 | 1247 | 0 |
| H3/TR13 | 386 | 296114 | 24.0 | 0 | 0 | 0 |
| H3/TR14 | 367 | 292114 | 8.6 | 0 | 0 | 0 |
| H3/TR15 | 373 | 257033 | 38.7 | 0 | 0 | 0 |
| H3/TR16 | 428 | 303824 | 47.3 | 1 | 1162 | 0 |
| H3/TR17 | 347 | 291437 | 27.2 | 0 | 0 | 0 |
| H3/TR18 | 341 | 325096 | 51.3 | 2 | 1985 | 0 |
| H3/TR19 | 375 | 240660 | 13.7 | 1 | 568 | 0 |
| H3/TR20 | 346 | 285876 | 27.4 | 0 | 0 | 0 |
| H3/TR21 | 355 | 343508 | 36.6 | 0 | 0 | 0 |
| H3/TR22 | 309 | 246920 | 36.7 | 1 | 891 | 0 |
| H3/TR23 | 334 | 266792 | 23.9 | 0 | 0 | 0 |
| H3/TR24 | 331 | 260278 | 18.9 | 0 | 0 | 0 |
| v31/H3C01 | 713 | 948562 | 20.5 | 0 | 0 | 0 |
| v31/H3C02 | 347 | 271495 | 66.8 | 0 | 0 | 0 |
| v31/H3C03 | 363 | 328517 | 36.0 | 2 | 2181 | 0 |
| v31/H3C04 | 355 | 264861 | 94.2 | 0 | 0 | 0 |
| v31/H3C05 | 318 | 288144 | 43.6 | 2 | 2449 | 0 |
| v31/H3C06 | 349 | 348632 | 16.3 | 0 | 0 | 0 |
| v31/H3C07 | 327 | 188368 | 42.8 | 0 | 0 | 0 |
| v31/H3C08 | 344 | 380633 | 69.0 | 0 | 0 | 0 |
| v31/H3C09 | 347 | 285889 | 65.0 | 2 | 2092 | 0 |
| v31/H3C10 | 365 | 414248 | 45.9 | 0 | 0 | 0 |
| v31/H3C11 | 381 | 368810 | 31.3 | 5 | 8238 | 0 |
| v31/H3C12 | 349 | 220207 | 8.8 | 0 | 0 | 0 |
| v31/H3C13 | 398 | 352450 | 66.2 | 1 | 385 | 0 |
| v31/H3C14 | 380 | 202657 | 22.9 | 0 | 0 | 0 |
| v31/H3C15 | 336 | 290595 | 17.8 | 0 | 0 | 0 |
| v31/H3C16 | 323 | 319890 | 42.4 | 1 | 1249 | 0 |
| v31/H3R01 | 0 | 0 | - | 0 | 0 | 5 |
| v31/H3R02 | 346 | 295489 | 25.5 | 0 | 0 | 0 |
| v31/H3R03 | 346 | 312991 | 82.1 | 2 | 2343 | 0 |
| v31/H3R04 | 266 | 153044 | 32.4 | 0 | 0 | 0 |
| v31/H3R05 | 307 | 233672 | 55.4 | 0 | 0 | 0 |
| v31/H3R06 | 280 | 209067 | 24.7 | 0 | 0 | 0 |
| v31/H3R07 | 330 | 275137 | 68.4 | 2 | 1343 | 0 |
| v31/H3R08 | 289 | 283832 | 37.2 | 0 | 0 | 0 |
| v31/H3R09 | 319 | 269245 | 53.9 | 1 | 1429 | 0 |
| v31/H3R10 | 300 | 210888 | 35.9 | 4 | 3817 | 0 |
| v31/H3R11 | 257 | 190822 | 24.6 | 0 | 0 | 0 |
| v31/H3R12 | 312 | 222089 | 21.7 | 0 | 0 | 0 |
| v31/H3R13 | 272 | 214673 | 50.8 | 0 | 0 | 0 |
| v31/H3R14 | 331 | 279381 | 56.4 | 0 | 0 | 0 |
| v31/H3R15 | 310 | 296212 | 24.0 | 1 | 389 | 0 |
| v31/H3R16 | 327 | 236747 | 15.4 | 0 | 0 | 0 |

### Cases whose raw delivered bytes changed (0 assertion movement everywhere)

| case | off B | on B | delta B |
|---|---:|---:|---:|
| B64/csharp11 | 23799 | 24472 | +673 |
| B64/csharp12 | 24288 | 24387 | +99 |
| B64/csharp2 | 24436 | 24482 | +46 |
| B64/csharp21 | 24171 | 24553 | +382 |
| B64/csharp25 | 23595 | 24289 | +694 |
| B64/csharp26 | 24390 | 24565 | +175 |
| B64/csharp27 | 24004 | 24137 | +133 |
| B64/rust29 | 24300 | 24479 | +179 |
| H1/HC04 | 23825 | 24116 | +291 |
| H1/HC06 | 24079 | 24361 | +282 |
| H1/HC07 | 24106 | 24496 | +390 |
| H1/HC08 | 24009 | 24399 | +390 |
| H1/HC13 | 24259 | 24541 | +282 |
| H1/HC14 | 24451 | 24462 | +11 |
| H1/HC17 | 23476 | 24012 | +536 |
| H1/HC22 | 24220 | 24425 | +205 |
| H1/HR01 | 24155 | 24469 | +314 |
| H1/HR03 | 24531 | 24563 | +32 |
| H1/HR04 | 20962 | 24494 | +3532 |
| H1/HR06 | 24537 | 24558 | +21 |
| H1/HR09 | 24436 | 24457 | +21 |
| H1/HR10 | 24366 | 24561 | +195 |
| H1/HR11 | 24415 | 24493 | +78 |
| H1/HR14 | 24064 | 24492 | +428 |
| H1/HR18 | 23309 | 24414 | +1105 |
| H1/HR19 | 23823 | 24149 | +326 |
| H1/HR21 | 24346 | 24457 | +111 |
| H1/HR23 | 23641 | 24407 | +766 |
| H1/HR24 | 24501 | 24550 | +49 |
| H2/SC01 | 24199 | 24490 | +291 |
| H2/SC02 | 24118 | 24409 | +291 |
| H2/SC03 | 24247 | 24538 | +291 |
| H2/SC04 | 23235 | 24431 | +1196 |
| H2/SC06 | 23901 | 24048 | +147 |
| H2/SC09 | 23516 | 24307 | +791 |
| H2/SC14 | 24036 | 24524 | +488 |
| H2/SC19 | 23614 | 23907 | +293 |
| H2/SC22 | 24536 | 24573 | +37 |
| H2/SR05 | 23874 | 24478 | +604 |
| H2/SR15 | 22368 | 23650 | +1282 |
| H2/SR17 | 23902 | 23969 | +67 |
| H2/SR18 | 24172 | 24320 | +148 |
| H2/SR20 | 23008 | 24419 | +1411 |
| H2/SR22 | 24334 | 24378 | +44 |
| H2/SR24 | 24053 | 24436 | +383 |
| H3/TC01 | 24103 | 24444 | +341 |
| H3/TC02 | 23865 | 24496 | +631 |
| H3/TC05 | 23571 | 24180 | +609 |
| H3/TC06 | 23343 | 24516 | +1173 |
| H3/TC07 | 24081 | 24372 | +291 |
| H3/TC09 | 24044 | 24401 | +357 |
| H3/TC18 | 23889 | 24449 | +560 |
| H3/TR02 | 20962 | 24494 | +3532 |
| H3/TR04 | 23653 | 24531 | +878 |
| H3/TR05 | 24245 | 24550 | +305 |
| H3/TR08 | 23387 | 24217 | +830 |
| H3/TR11 | 24256 | 24566 | +310 |
| H3/TR18 | 24370 | 24458 | +88 |
| H3/TR21 | 24309 | 24397 | +88 |
| v31/H3C07 | 24419 | 24524 | +105 |
| v31/H3C12 | 24312 | 24498 | +186 |
| v31/H3R01 | 19175 | 21265 | +2090 |
| v31/H3R02 | 24452 | 24485 | +33 |
| v31/H3R04 | 24485 | 24558 | +73 |
| v31/H3R10 | 24354 | 24529 | +175 |
| v31/H3R11 | 24091 | 24393 | +302 |
| v31/H3R12 | 24344 | 24555 | +211 |

total raw delta +32678

### Cases whose delivered union or gold bytes changed

| case | off union B | on union B | delta | off precision | on precision |
|---|---:|---:|---:|---:|---:|
| B64/csharp21 | 24171 | 24553 | +382 | 1.80% | 1.77% |
| B64/rust29 | 24300 | 24479 | +179 | 0.61% | 0.61% |
| H1/HC22 | 24220 | 24267 | +47 | 2.84% | 2.84% |
| H1/HR04 | 20962 | 22480 | +1518 | 0.99% | 0.93% |
| H1/HR09 | 24436 | 24457 | +21 | 2.84% | 2.84% |
| H1/HR14 | 24064 | 24425 | +361 | 0.94% | 0.92% |
| H1/HR21 | 24346 | 24457 | +111 | 0.00% | 0.00% |
| H2/SC04 | 23235 | 23688 | +453 | 5.76% | 5.65% |
| H2/SC06 | 23901 | 24013 | +112 | 1.95% | 1.94% |
| H2/SC14 | 24036 | 24150 | +114 | 4.45% | 4.43% |
| H2/SC19 | 23614 | 23858 | +244 | 2.89% | 2.86% |
| H2/SR20 | 23008 | 24186 | +1178 | 0.00% | 0.00% |
| H3/TC01 | 24103 | 24153 | +50 | 1.45% | 1.45% |
| H3/TC02 | 23865 | 23979 | +114 | 4.46% | 4.44% |
| H3/TR02 | 20962 | 22480 | +1518 | 0.95% | 0.89% |
| H3/TR11 | 24256 | 24316 | +60 | 0.66% | 0.65% |
| v31/H3C12 | 24312 | 24498 | +186 | 2.97% | 2.94% |
| v31/H3R10 | 24354 | 24529 | +175 | 6.20% | 6.16% |
| v31/H3R11 | 24091 | 24188 | +97 | 0.72% | 0.72% |


## 6. Verdict and code state

**NEGATIVE.** `net(T19) = 0` (threshold: `<= +1` is negative, `>= +5` positive). Total assertions
770 → 770, no case gained or lost one, gold bytes identical, byte precision 2.7729 % → 2.7696 %.

Per the frozen rule the experiment code is **reverted**: `git checkout --` on `context.rs`,
`fragment_recovery.rs`, `mod.rs`, `selection.rs` and the two new files
(`entity_unit.rs`, `delivery_diag.rs`) deleted. The tree is back at `a11a28d6` plus the pre-existing
untracked/modified docs files. The patch is preserved for reuse at
`/home/masis/.cache/zvec-grep/e7-entity-unit-20261129/e7-entity-unit.patch`
(sha256 `daed0530…7b6f04`, also `/tmp/e7-entity-unit.patch`).

**Recommendation: do not take E7 to the L2 partition.** The gate is not met and the mechanism cannot
meet it on this index: the entity span is the whole impl block/file while the delivery unit is a
fragment, so coalescing either exceeds the body cap (13 % of groups) or re-delivers a body that was
already delivered whole (74.8 % of groups, zero byte delta). The L2 partition would spend 40 cases to
re-measure a null.

What the round did produce:

1. **The delivery unit is not the problem the plan assumed.** The measured gap is *admission*, not
   unit size: 283 KB of candidates per case are dropped by first-fit-with-skip, 125 pieces of them
   carrying gold. E9a (fit by clipping) and E9b (evict the tail) now have a measured baseline.
2. **The budget is a real constraint and E7 uses it well but emptily**: the growth clause held the
   pack at ≤ 24,576 B in every case while adding 6,920 union bytes, all of them non-answering.
3. **A latent coordinate bug worth recording**: `ContextItem::range` is recorded in decoded-text
   offsets while `content_range`/evidence requests use original source bytes; for UTF-8 BOM files the
   two differ by 3 bytes. My first implementation compared them directly and refused 27.7 % of groups
   (2,255/8,147) on C#/BOM files. Fixed with the existing `source_bom_shift`/`shifted_text_range`
   rule (new `shift_content_range`); after the fix `refused_outside_span` is 0. **The first arm pair
   was discarded and both arms re-run** on the fixed binary (`sha256 5b7f21ba…`); the gate and all
   numbers above are from that pair. Any future code that mixes `range` with `content_range` must
   apply the same shift.

## 7. Reproduction

```
# suite
flock /home/masis/.cache/zvec-grep/rag-arch-20261128/target/.build.lock \
  env CARGO_TARGET_DIR=/home/masis/.cache/zvec-grep/rag-arch-20261128/target \
      ORT_DYLIB_PATH=/home/masis/.local/lib/libonnxruntime.so.1 \
      TMPDIR=/tmp/zg-test-run HOME=/tmp/zg-test-run/home \
  cargo test -p zg-engine --lib -- --test-threads=1     # 884 passed, 0 failed, 28 ignored
# gate (flag unset), synchronously
python3 /home/masis/.cache/zvec-grep/rag-arch-20261128/nodrift_gate.py
# arms
python3 /home/masis/.cache/zvec-grep/rag-arch-20261128/e2-window/run_arm.py /tmp/zg-e7 <off-dir> '{"ZVEC_RAG_SKIP_DIAG_FILE":"<off-dir>/diag.jsonl"}'
python3 /home/masis/.cache/zvec-grep/rag-arch-20261128/e2-window/run_arm.py /tmp/zg-e7 <on-dir>  '{"ZVEC_RAG_ENTITY_UNIT":"1","ZVEC_RAG_SKIP_DIAG_FILE":"<on-dir>/diag.jsonl"}'
```

Artifacts in this directory: `arm-off/`, `arm-on/` (RESULTS.json, per-case pack.json, diag.jsonl),
`pack-scores.json` (run_quality score of all 480 packs), `skip-stats.json` (per-case skips + gold
overlap), `tables.md` (the three tables above), `probe_one.py`, `analyze.py`, `skips.py`,
`e7-entity-unit.patch`, `binary.sha256`.
