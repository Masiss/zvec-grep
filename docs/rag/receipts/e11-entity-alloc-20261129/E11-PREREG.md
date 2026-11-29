# E11 — entity allocates, fragment delivers (PREREG, frozen before any code or run)

Frozen 2026-11-29 by the parent session, before implementing the flag. SHA-256 of this file is recorded
with the receipt; the arm must not start before the hash exists.

## Question

`delivered-but-wrong-span` was measured in 3/11 control cases: the right file is in the pack, the
answering window is not. Is that because the *local* choice inside one entity is made by global rank
rather than by where a definition/aspect actually sits? E5/E6 could not answer this: they lift a global
rank 449 into the head, which no local score can do. Inside one entity the choice is between a handful
of 613 B windows, which is a different problem.

## Change under test

`ZVEC_RAG_ENTITY_ALLOC=1` (default **off**, strict boolean, same parser as every other switch).

Same seam as E7 (after every selector/overlay produced `items`, before the request budget choke point,
only on the surface a transport renders), but **not** E7's mechanism: no body coalescing, no size
change. E11 keeps the delivered slot count per entity and **swaps which windows fill those slots**.

- Group delivered items by `(relative_path, entity_id)` — `entity_id` is already on `ContextItem`, and
  `item.range` is the entity's own source span (this is what E7 used as its body; here it is used only as
  the coordinate frame).
- Entity order = earliest member rank; slot count per entity = current member count. Neither changes.
- Within an entity, score each member window `w` against the entity span `[s, e)`:
  - `d = 2` if `w` intersects the entity's **declaration head line** — the first non-blank line of the
    entity span (this is the signature/declaration line for code, the heading for prose);
  - `d = 1` if `w`'s start is within the **first quarter** of the span, `w.start − s ≤ (e − s) / 4`;
  - `d = 0` otherwise.
  - Order by `(d desc, rank asc)`, deliver the first `min(members, slots)` windows.
- Items without `entity_id`/`file_sha256`, or whose range is not a text span, are left untouched.
- Byte budget, item budget, range re-verification and rank renumbering are unchanged. Any reordering
  that would deliver more bytes than the selector fitted into is refused (the existing choke point stays
  the only budget owner).

Deliberately **not** in this arm: per-file cap (E10), eviction/admission of refused pieces (E9b), query-
dependent scoring, body coalescing (E7), rank-changing relevance terms (E5/E6). One mechanism, one flag.

## Arms (same binary sha256, same environment)

- `off`: no flag.
- `on`: `ZVEC_RAG_ENTITY_ALLOC=1`.

Env otherwise identical: frozen base environment from `h3r10-index-fix-20261127/PREFLIGHT-v3.1.json`
plus `TES=1`, `ANSWERABILITY_RESERVE=1`, `DIRECT_FILE_HEADERS=1`, `--limit 50 --mode direct --refresh off`,
budget **24,576 B / 64 items** (ADR 0001, unchanged).

## Population and metrics

- 19 exposed all-or-nothing cases (`wrongfile.json`) + the 240 exposed cases, via
  `rag-arch-20261128/e2-window/run_arm.py` (same harness as E7/E8/E9c).
- Assertion hits with `run_quality.score(..., 'v3.1')` — `semantic_hit_vector`, per-case gains/losses,
  gold-file delivery, delivered bytes.
- Instrument (must be in the receipt, not only in the log): entities delivered, entities with ≥2
  members, slots reordered, windows swapped in/out, and for the wrong-span control cases whether the gold
  window (a) was inside a delivered entity before the swap and (b) was chosen after it. Counter (b) is
  the direct measure of whether a local choice can work; without it a flat result is unreadable.

## Frozen gates

1. **POSITIVE** only if `net(19) ≥ +5` and `loss(other 221) ≤ 3`, measured on the exposed cohorts.
2. A positive must then pass **`NODRIFT_OK`** computed against the **exact `sha256` of the binary the
   arms used** (ADR 0004 amendment) — flag off must reproduce the frozen 128 packs, flag on the 240.
3. Only then the **L2 gate partition (40 cases)** must be `≥ 124` (its neutral baseline). 
4. The **20-case reserve stays closed** until 1–3 pass; opening it needs a separate authorization.
5. **INERT** if flag-on packs are byte-identical to flag-off: that is an implementation defect, report
   it as inert and fix the test, never as a negative result.
6. Otherwise **INCONCLUSIVE** if `net(19) ∈ {+1..+4}`, **NEGATIVE** if `net(19) ≤ 0` while the swap
   counters show the mechanism actually fired.

## Limits

Exposed cohorts; one run per arm; assertions are a proxy for answerability, not answer quality (P5 does
not exist yet); no budget change of any kind; no default change; nothing pushed; E10 and E9b are separate
preregs and must not be folded into this arm to rescue it.

## Amendment v2 — 2026-11-29, before any code was written or any arm run

**v1 §"Change under test" was structurally vacuous and is replaced by this section.** The E11 worker
found it before writing code (no arm was run, no result was seen under v1): with `slots == members` the
rule is a pure *permutation*, `run_quality.score` is order-insensitive (it scores merged byte unions per
source), and fragment-mode pack assembly does not prune — so v1 could only reorder JSON and `net(19)` was
≡ 0 by construction. That is a defect in the prereg, not evidence about local choice.

**v2 mechanism** (flag `ZVEC_RAG_ENTITY_ALLOC=1`, default off, unchanged):

1. **Slots.** Each entity may deliver at most `min(2, |pool windows of that entity|)` windows.
2. **Local choice.** The delivered windows of an entity are chosen from the entity's **pool candidates**
   — its already-delivered members *plus* that entity's further candidates present in the candidate pool
   at the request's recall depth — ordered by `(density desc, rank asc)`, density as defined in v1
   (2 = intersects the entity's first non-blank line, 1 = starts inside the first quarter of the entity
   span, else 0), ties keeping rank order. This is the part v1 could not express: a window that ranked
   far down *inside the same entity* can now replace one that ranked higher globally.
3. **Refill.** After every entity is capped, the room freed by dropped members is refilled by walking the
   remaining pool candidates in global rank order (only entities that contributed <2 windows) and
   admitting while the request budget allows. An entity already at 2 windows never receives a third.
4. **Budget.** 24,576 B / 64 items stays the only budget owner; the existing choke point and the delivered
   range re-verification are unchanged. No body coalescing (E7), no per-file cap (E10), no eviction
   scoring (E9b) — the cap here is per **entity**, which is the point.
5. **Counters** (in addition to v1's): entities capped, windows swapped in from the pool, windows dropped,
   pieces admitted by refill, per-entity delivered bytes before/after, refusals caused by budget.

**Gates 1–6, arms, environment, population and limits are unchanged from v1.** A flat result with a
non-zero swap counter is now a real negative; a flat result with zero swaps is again a defect, not a
negative.

## Amendment v3 — 2026-11-29, before any code was written and before any arm run

**v2 §1–3 (cap `min(2,·)` + pool choice + refill of freed bytes) is withdrawn and replaced by v3**, because a
read-only evidence pass completed after v2 was frozen shows it would be confounded. Facts behind this, from
`~/.cache/zvec-grep/e10-per-file-cap-20261129/PRIOR-EVIDENCE.md`:

- the harness runs `--limit 50` and a pack already holds a median of 40 items, so a cap that drops ~13 items
  per pack (derived: 27.3 % of delivered bytes, 240/240 packs) has only ~9 candidates left to refill from;
- a shrunk pack is a **parameter failure, not a negative** ("under-fill" hazard), and evicting selected
  evidence has regressed every prior arm that did it (2.7 % of delivered bytes are gold).

v3 therefore tests **only the local-choice half** of E11, with an invariant that cannot shrink or evict:

1. **No cap, no drop, no refill.** Slots and item count per entity are exactly what the selector delivered.
2. **One 1:1 replacement per entity.** For each entity, take its lowest-density delivered member `out`
   (ties: highest rank) and the entity's best **pool** candidate that is *not* already delivered: highest
   density, then lowest rank. Replace `out` with `in` iff `density(in) > density(out)` **and**
   `len(in.content) <= len(out.content)`. At most one replacement per entity per request.
3. **Invariant (asserted, not assumed):** item count unchanged, total delivered bytes non-increasing, no
   item of another entity removed, budget and range verification untouched. Compression of a window by the
   swap is allowed and recorded; it never adds bytes.
4. Density is v1's: `2` = window intersects the entity's first non-blank line; `1` = window starts inside the
   first quarter of the entity span; else `0`.
5. **Dose instrumentation is mandatory** (otherwise a flat result is unreadable): per case — entities with a
   non-delivered same-entity pool candidate at all, entities eligible by density, swaps accepted, swaps
   refused by size, and for the wrong-span control cases whether the gold window was such a candidate and
   whether it was the one chosen.

**Gates unchanged** (1–6): `net(19) >= +5` and `loss(221) <= 3`; then `NODRIFT_OK` on the exact binary
`sha256`; then L2 `>= 124`; reserve closed. Additional verdict class, frozen now: **`DOSE_NULL`** — if across
the 240 exposed cases the *eligible* swap population (density-eligible, size-legal, same-entity, non-delivered)
is under 5 % of cases, the arm cannot test the hypothesis at this recall depth; report `DOSE_NULL` with the
counts and do not call it a negative. `swaps == 0` with a large eligible population is a defect (`INERT`).

**Deferred, explicitly:** E11's allocation half ("entity allocates") is *not* tested here. Allocation is the
variable of the E10 line, whose prior evidence and 27 % byte cost are already measured; folding it into this
arm is forbidden by v1 §Limits.
