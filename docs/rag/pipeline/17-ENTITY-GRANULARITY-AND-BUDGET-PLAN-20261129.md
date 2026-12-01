# 17 — Plan: entity-granularity delivery (E7) and a real budget test (E8)

Context: `docs/rag/16-…md` established that the head is bound by **rank position** and by **delivery
unit** (sub-entity fragments, 2.7 % byte precision, 23–64 items per 24 KiB pack, `wrong-span` in 3/11
control cases). Selection-side layers (E1–E6) are exhausted: seven variants, best transferable gain 0.

## E7 — entity-granularity delivery (code, opt-in)

**Question.** If the delivered unit is an entity body (function/method/class/config block) instead of an
arbitrary sub-entity window, does the same 24 KiB carry more answering evidence?

**Not** a new ranker and **not** a new budget: the selector and rank order stay exactly as they are. The
change is a post-selection **coalescing** step, gated by `ZVEC_RAG_ENTITY_UNIT=1`:

1. After selection produces items (and before `apply_request_budget`), group items by
   `(relative_path, entity_id)` — the same entity that produced several delivered fragments.
2. For each group, compute the union of the delivered byte ranges, extended to the entity's own span
   boundaries when the entity span is available from metadata.
3. Emit **one** item for that union when `union_len <= ENTITY_UNIT_CAP` (start: 4096 B). Otherwise keep
   the fragments as they are (a large body must not evict other evidence).
4. Preserve everything the contract guarantees: verified bytes (`060192c`), `content_role`,
   `coverage_group`, freshness per item, the single budget choke point, `BudgetTruncated` gaps, and the
   64-item cap.
5. Determinism: output order = the earliest rank of any member fragment; ties by `relative_path`.

**Why it can help.** 60 % of packs have gold bytes in a file that was ranked correctly but whose
answering span was cut (`delivered-but-wrong-span`), and the median pack spends 97.3 % of its bytes on
non-answering text. Coalescing converts "three partial windows of the right function" into "the function",
without adding bytes.

**Why it can hurt (the risk to measure).** A 4 KiB body may displace three other items that each covered a
different assertion. Frozen gates are therefore the same shape as before:

- **POSITIVE** iff `net(T19) >= +5` and the other 221 cases lose at most 3 assertions.
- **NEGATIVE** iff `net(T19) <= +1`.
- A positive result must then survive the **L2 gate partition** (40 cases, must stay ≥ 124) and only then
  the untouched **20-case reserve**.

**Acceptance for the code itself, independent of the gate:** engine suite green with the flag off and the
packs byte-identical to base (`NODRIFT_OK`), because the default path must not change; and with the flag
on: no item without verified bytes, no item exceeding `ENTITY_UNIT_CAP`, item count ≤ 64, bytes ≤ budget.

## E8 — budget: a real run, not a simulation (no code)

The 24 KiB figure was locked on a **simulation** over already-truncated packs (4 KiB 517 → 24 KiB 754
assertions) plus an owner decision; the earlier window experiments (E3/E4) widened *anchored* windows, not
the global budget. Whether a larger budget helps at the margin has never been run end-to-end.

Cheapest honest test: same binary, three arms, only env changes —
`ZVEC_RAG_BYTE_BUDGET` ∈ {24576, 32768, 49152} with `ZVEC_RAG_ITEM_BUDGET` ∈ {64, 96, 128} so bytes (not
items) bind. Metrics: assertions, sufficient cases, mean delivered bytes, and assertions per KiB (the
number that decides whether the extra budget is spent well).

Decision rule: only if assertions per KiB stays flat or rises, and the owner accepts the token cost, does
a budget change become a candidate. A falling ratio means a bigger budget buys more noise, and the answer
is E7, not 48 KiB.

## Order of execution

1. E8 now (background, no code, no conflict with anything).
2. E7 after the 2c rebase merge lands (it touches `context.rs`, `writer.rs`, `fragment_recovery.rs`).
3. If E7 is positive on the gate partition and the reserve, promote it as an opt-in default candidate;
   if negative, record it in doc 16 and stop the delivery-unit line.

## E9 — the fit rule is first-fit-with-skip (found by inspection, 2026-11-29)

`accept_with_caps` (`fragment_recovery.rs:655`) **skips** an item that does not fit the remaining bytes:

```rust
if selected.len() >= item_budget || used.saturating_add(cost) > byte_budget { continue; }
```

Consequences, both measurable:

1. **A correct-but-large item is dropped** and the leftover bytes are backfilled with later, smaller,
   lower-rank items. With 2.7 % byte precision, that backfill is mostly irrelevant text — the pack fills
   up with many small wrong fragments instead of one right body.
2. **E7 increases the exposure**: entity bodies are larger, so more of them will fail to fit, and the
   skip rule will convert "one right 4 KiB body" into "the same bytes of ten fragments that each missed".
   This must be measured (the E7 receipt now counts skipped-for-bytes items, their bytes, unused room at
   skip time, and how many of them contained gold).

Two candidate repairs, one at a time, both opt-in:

- **E9a — fit by clipping** (`ZVEC_RAG_FIT_BY_CLIP=1`): when an item does not fit, deliver the largest
  prefix that fits, adjust the byte range accordingly and re-verify the delivered bytes. Rationale: for
  code the head of a body carries the declaration and the first statements, which is usually the
  answering part. Risk: a clipped tail can cut the actual answer.
- **E9b — evict the tail** (`ZVEC_RAG_EVICT_TAIL=1`): accept by value density (utility per byte) and let a
  stronger item displace already-selected weaker ones instead of being skipped. This is the first real
  "choose" in the pipeline: today the only preference is rank order, and
  `ZVEC_RAG_FRAGMENT_SELECT_RANK_ONLY=1` disables the utility selector entirely.

Gates identical to E7: `net(T19) >= +5`, other 221 cases lose ≤ 3, no default change, `NODRIFT_OK` with the
flag off. E9a is smaller and cheaper; E9b is the principled version and the one that would finally make
"selection" a real stage rather than a rank prefix.

Order: measure E7 first (it is already instrumented), then E9a on top of whatever wins, then E9b only if
E9a shows that fitting (not ranking) is the binding sub-problem.

## E8 — result (measured 2026-11-29, same binary, env-only change)

Three arms, 240 exposed cases / 927 assertions, 0 errors. The 24 KiB baseline is the flag-off arm of the
E6 run (`770`), reconfirmed by the E5 flag-off arm (`770`) — same binary family, so the comparison holds.

| Budget / items | Assertions | vs 24 KiB | T19 (19 all-or-nothing) | Assertions per MiB |
|---|---:|---|---:|---:|
| 24 KiB / 64 | 770 | — | 0 | 133.7 |
| 32 KiB / 96 | 768 | +10 / −12 = **−2** | **+4 / −0** | 100.0 |
| 48 KiB / 128 | 779 | +26 / −17 = **+9** | **+6 / −0** | 67.6 |

Two facts pull in opposite directions and both are real:

1. **The budget is binding for the failing class.** T19 improves monotonically with the budget and with
   **zero losses** at both steps (+4, +6). Combined with the rank-prefix replay (budget exhausted before
   the gold fragment's rank in 7/7 anchorless cases), this is direct evidence that those cases fail on
   room, not on selection.
2. **Marginal byte efficiency falls monotonically** (133.7 → 100.0 → 67.6 assertions/MiB) and the overall
   set churns at 48 KiB (+26/−17). The extra bytes are, on average, less productive — the pack is already
   filling its head with term-sharing fragments.

Consequence, and why 24 KiB stays the default: a global budget increase trades ~2× tokens for +6
assertions on the hardest 19 cases and a worse average ratio. The productive version of this finding is
**not** "raise the cap" but "spend the last bytes better" (E9) or "deliver a second, targeted slice only
when the first pack reports an unresolved question" — a two-stage contract, which needs the cost harness.

## E10 — hybrid as *diversity*, not as bigger pieces (proposed 2026-11-29)

"Entity + fragment hybrid" can mean two different things, and only one of them is untested:

1. **Same entity, bigger piece** — deliver the entity body *instead of* its windows. This is E7, and it is
   measured dead: the index "entity" is the whole impl/file (10–29 KB), coalescing exceeded the 4 KiB cap in
   1,061 groups, and the 19 groups whose delivered union did change moved **0** assertions.
2. **Fewer windows per file, more files** — keep fragments, but cap how much of the budget one file may
   take, and spend the freed room on files that currently fall off the end of the prefix.

Concentration in the current packs settles which one is worth testing. Measured over the 240 exposed packs
(`runs-e5-off`, current policy): **19 distinct files per pack** (mean 20.5, max 53), **8 windows on the
busiest single file** (p90 14, max 43), mean window 613 B. So a 24 KiB pack shows ~40 windows of ~19 files,
and a handful of files hold 20–35 % of the bytes.

That is the untested shape: **depth-first by rank, with no per-file limit**. E10 would be
`ZVEC_RAG_PER_FILE_CAP` (start: 2 windows per file) with the freed budget filled from further down the
rank order. Gates unchanged: T19 net ≥ +5, other 221 lose ≤ 3, then L2 ≥ 124, then the reserve. It is one
knob, it needs no evidence-shaped utility, and it attacks the one thing E9a showed cannot be fixed by
fitting (the pack is full — but it is full of *repeats of the same few files*).

Caveat before running: a per-file cap was already preregistered in the R4b round (`fair-share byte budget` +
`distinct-declaration per-file cap`). Read that receipt first; if it was measured, E10 must restate its
evidence rather than re-derive it, and the population/machine may differ.

## E11 — entity allocates, fragment delivers (proposed 2026-11-29, owner's shape)

Three designs share the word "entity" and only this one is untested:

| design | allocation unit | delivery unit | status |
|---|---|---|---|
| E7 | fragment | **entity body** (coalesced) | dead: body is 10–29 KB, 19 changed unions moved 0 assertions |
| E10 | fragment | fragment, with a **per-file cap** | untested, crude proxy |
| **E11** | **entity** | **the best fragment inside it** | **untested, and the only one that uses a scoped choice** |

E11 as specified: pick entities (not fragments) as the ranked units, give each selected entity a small
budget (start 2 windows), and inside that entity choose the window(s) with the highest
aspect/definition density — the declaration line and the body head — instead of whatever window happened to
rank highest globally.

Why this is not E2: E2 took the densest identifier window *inside an anchored file*, and was inert because
it only applied when the question named a file. E11 applies the same local choice to every selected entity,
so it also covers questions that name no file.

Why it can fix a measured failure: `delivered-but-wrong-span` occurs in 3/11 control cases — the right file
is in the pack, the answering window is not. Today that is possible because entity identity is not a
selection unit: a file's 8 windows (p50 on the busiest file, max 43) are accepted purely by rank, and a
window that carries the signature can lose to a window that merely shares terms. Under E11 the entity is
selected once and the *local* decision (which 600 B of it) is made with signals that are decisive at that
scale — definition sites, aspect density, adjacency to the declaration.

Risks to measure: (a) the answer may live in a later code path of a long function, so a head-biased choice
can miss it; (b) entity ranking needs a score that is not just "max fragment rank", or E11 degenerates into
E10.

Gates unchanged: T19 net ≥ +5, other 221 lose ≤ 3, `NODRIFT_OK` for the default path, then L2 ≥ 124, then
the reserve. Instrumentation: how often the chosen window differs from the rank-first window, and how often
the gold window is inside the selected entity but was not chosen.
