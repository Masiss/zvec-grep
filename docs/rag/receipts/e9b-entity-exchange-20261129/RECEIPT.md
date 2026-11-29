# E9b — exchange two signal-free windows for one head window inside an entity (RECEIPT)

Run 2026-11-29. Prereg (frozen before code): `E9B-PREREG.md`, sha256
`88adce8ac00a290dcd44b913bd98842085333d0278377843baef5b15d6cd34af` (re-verified before the patch was
saved; no prereg text was edited).

## Verdict

**DOSE_NULL** under frozen gate 4: the rule fired in **51 of 240 cases** (21.25 %), below the frozen
25 % / 60-request floor. Per the prereg that is "report the counts, no verdict on the hypothesis".

Carry this qualification, it is part of the result: gate 5's NEGATIVE conditions are **also** all
satisfied at the same time — `net(19) = 0` (`<= 0`), `gains 0 < losses 5`, `total = 758 < 770`. So the
observed direction is negative, and the reason the arm is not classed NEGATIVE is the frozen gate
order (dose first), not a favourable measurement. Conversely the arm is **not** `INERT`: 57 exchanges
landed, 51/240 packs changed bytes, 0/240 stayed byte-identical at case level.

## Mechanism as measured

`ZVEC_RAG_ENTITY_EXCHANGE=1`, default **off** (strict boolean, `SelectionPolicy::from_lookup`, same
warning path as every other switch). At the E11 seam — after all selectors/overlays, before the single
request-budget choke point, rendered-items surface only (`rendered_surface_is_items`, now shared with
`apply_request_budget`):

1. Group delivered items by `(relative_path, entity_id)`; frame = `item.range` shifted for BOM exactly
   as the selector does; head = first non-blank line of the span (8 KiB probe).
2. Density frozen as E11: `2` = intersects the head line, `1` = starts inside the first quarter of the
   span, else `0`.
3. **Out-pair** = the entity's two lowest-density delivered members (density asc, ties highest rank).
   Fewer than two members ⇒ `skipped_no_pair`, no partial trade.
4. Entity already delivers a density-2 window ⇒ `skipped_already_dense`.
5. **In-window** = the entity's densest not-yet-delivered pool candidate with `density == 2` (ties:
   lowest rank, then lowest byte start), inside the span and not already delivered.
6. Exchange iff `len(in) <= len(out1) + len(out2)`; the window lands in the **earlier** of the two
   slots and keeps that slot's rank, the later slot is removed. Item count −1 per exchange, delivered
   bytes never grow.
7. Entities visited in the order of their earliest delivered member's rank; at most **2 exchanges per
   request**.

Invariants verified on the packs (240/240): delivered bytes never grew in any case (0 violations),
max delivered bytes 24,576 B and max items 64 (the budget remained the only size owner), and the item
count moved 9,756 → 9,699 = exactly `−accepted` (57). Total delivered bytes moved by **−53,796 B over
240 packs**.

## Arm provenance

| | |
|---|---|
| Binary | `/home/masis/.cache/zvec-grep/rust-target-recovered-20261105/release/zg`, `sha256 8330df64333a0818aed9ad86884669f2bf306aa908ff3a3135180e6cded11176` |
| Flag proof | `strings <bin> \| grep -c ZVEC_RAG_ENTITY_EXCHANGE` = **2** (switch + diag sink) |
| Built from | worktree `/home/masis/src/zvec-grep-rust-rag-20261126`, branch `work/recover-rag-evidence-20261126` @ `e323de2c` + arm commit **`cdb407d5`**; `find crates -name '*.rs' -newer <bin>` returned nothing; binary mtime 13:59 |
| Build | `cargo build --release -p zg`, `ORT_DYLIB_PATH`/`LD_LIBRARY_PATH` from `rag-answerability-20261128/port/lib`; 1m45s |
| Arms | **one binary**, `off` = no flag, `on` = `ZVEC_RAG_ENTITY_EXCHANGE=1` + `ZVEC_RAG_ENTITY_EXCHANGE_DIAG_FILE` |
| Env | frozen `PREFLIGHT-v3.1` base environment + TES + answerability + `DIRECT_FILE_HEADERS=1`, `--limit 50 --mode direct --refresh off` |
| Harness | `rag-arch-20261128/e2-window/run_arm.py`, 240 cases, **0 errors** per arm; off 9m41s, on 7m28s |

### Baseline reproduction (read before the table)

Off arm = **770 hits / 927 assertions** and is **per-case identical to both stored off arms**
(`e10-per-file-cap-20261129/arm-off` and `e11-entity-alloc-20261129/arm-off`: 240/240 rows equal,
compared as `(cohort, case_id, hits, gold, bytes)`). The historical `768` quote is from the older
`runs-e8-32k` binary (`83acf243…`), as E10's receipt already recorded; the harness is consistent.

## Results (240 exposed cases; hits = answered assertions per case)

| | off | on | Δ |
|---|---|---|---|
| total hits | 770 | 758 | **−12** |
| assertions | 927 | 927 | 0 |
| T19 (19) | 9 | 9 | **net 0** (0 gains, 0 losses) |
| other 221 | — | — | **5 losses (−12)**, 0 gains |
| median items / case | 40 | 40 | 0 |
| median delivered bytes / case | 24,500 | 24,434.5 | −65.5 |
| Σ delivered bytes | 5,833,342 | 5,779,546 | −53,796 |
| packs with changed bytes | — | 51/240 | 0 byte-identical |

T19 detail: every one of the 19 hard cases is flat — 16 at `0→0`, `B64/rust31 1→1`, `H1/HC22 4→4`,
`H2/SC24 4→4`. No T19 case moved in either direction.

Losses (full assertion vectors, not counter noise):

| case | off → on |
|---|---|
| `H1/HC23` | 4 → 0 |
| `v31/H3C11` | 4 → 0 |
| `v31/H3R08` | 3 → 1 |
| `B64/csharp3` | 4 → 3 |
| `H1/HR16` | 4 → 3 |

`B64/rust29` (E11's single loss, 2 → 0) is **2 → 2** here: this mechanism does not reproduce that
regression.

## Dose counters (`diag-on.jsonl`, 240 rows, one per request)

| counter | value |
|---|---|
| entities considered | **8,054** (median 33 per case) |
| skipped: fewer than two members (`skipped_no_pair`) | 7,214 |
| skipped: entity already delivers density 2 (`skipped_already_dense`) | 474 |
| in-window found (`in_found`) | 176 |
| **exchanges accepted** | **57** |
| refused by size (`len(in) > len(out1)+len(out2)`) | 119 |
| unreadable spans | 0 |
| items | 9,756 before / 9,699 after |
| bytes | 5,833,342 before / 5,779,546 after |

Distribution over the 240 requests: **0 exchanges × 189, 1 × 45, 2 × 6** ⇒ **51 requests (21.25 %)
with ≥1 exchange**, under the frozen 60-request floor. Out-pair density composition of the 57
accepted exchanges: 37 × `(0,0)`, 16 × `(0,1)`, 4 × `(1,1)`.

Example accepted exchange: `clap_lex/src/ext.rs`, entity `…076a`, out `[4482,6238)` d0 1756 B +
`[1549,3289)` d1 1740 B → in `[60,1833)` d2 1773 B (3,496 B → 1,773 B, one slot freed).

## Gates (prereg wording, applied in order)

1. `net(19) >= +5` **and** `loss(other 221) <= 3` **and** `gains >= losses` **and** `total >= 0` —
   **FAILED** (net 0; 5 losses; 0 gains; total −12).
2. `NODRIFT_OK` on the exact binary hash, then L2 ≥ 124 — **not run, not applicable**: conditional on
   gate 1; nothing default-on changed, so an unflagged request cannot drift.
3. `INERT` if packs are byte-identical — **not inert** (57 exchanges in 51/240 cases, 0/240 packs
   byte-identical at case level).
4. `DOSE_NULL` if ≥1 exchange in `< 25 %` of the 240 cases — **fires** (51/240 = 21.25 % < 60).
   ⇒ **verdict class: DOSE_NULL; no verdict on the hypothesis.** Counts reported above.
5. `NEGATIVE`-band check, for the record only: `net(19) <= 0`, `gains < losses`, `total < 0` all hold,
   so had the dose gate passed, this arm would be **NEGATIVE**, not INCONCLUSIVE.
6. Reserve (20 cases) — **still closed, not read**; no default change; nothing pushed.

## What is NOT computed

- NODRIFT and the L2 gate (both conditional on a positive gate 1).
- Any gold-window read-out for the 5 losses: the harness records answered assertions, not which window
  the lost assertion needed, so attributing `H1/HC23` / `v31/H3C11` to a specific exchanged span is
  **NOT_COMPUTED** rather than guessed.
- Reserve cohort: not read.

## Verification run for this receipt

- `cargo fmt --all --check` → clean.
- `cargo test -p zg-engine --lib entity_exchange -- --test-threads=1` → **6 passed**, 0 failed
  (exchange fires on a two-slot/no-head entity; already-density-2 entity skipped; larger-in refused;
  single member has no out-pair; items without entity untouched; strict opt-in parse).
- Invariant scan over `diag-on.jsonl`: 0 byte-growth cases, 0 unreadable spans, `items_before −
  accepted == items_after` in 240/240, max bytes 24,576, max items 64.

## Cost and housekeeping

- One build (1m45s), two arm runs, two `cargo test` invocations. Build reuse: existing
  `CARGO_TARGET_DIR=/home/masis/.cache/zvec-grep/rust-target-recovered-20261105` (no new 3–12 GB
  target was created; disk stays at ~11 GB free).
- Rejected as a mechanism and reverted, exactly as E7/E9a/E10/E11 were. Branch
  `work/recover-rag-evidence-20261126`: arm commit **`cdb407d5`** → revert
  **`adb91bed`** (`git revert --no-edit`, after this patch was saved; 4 files, 6 insertions /
  577 deletions). Diff kept as `e9b-entity-exchange.patch`
  (sha256 `8b888b1d93064efa79f2ad753e0b9ab05ab17f5392a24a776a72f968a9382e11`) in this directory, so the
  work is recoverable but not in the delivery path. Not pushed, not tagged.

## What this round adds to the next decision

1. The exchange **is byte-cheap and it does fire**, but the population is thin: 90 % of considered
   entities are skipped for lacking a second delivered window (`skipped_no_pair` 7,214 / 8,054), and of
   the 176 entities that did have a density-2 in-window, 119 (67.6 %) were refused by size. The
   two-for-one budget only closes on small out-pairs.
2. At 57 exchanges the signal is 5 losses to 0 gains, all in the "assertion vector went to zero" shape
   (`HC23`, `H3C11`), which is the pattern a wrong-span substitution would produce — but with n = 57 the
   prereg's own dose floor says not to conclude. A decisive arm needs the rule to fire in ~4× more
   requests (e.g. entities with two low-density members at a shallower `--limit`, or relaxing the
   in-window to `density >= 1`), which is a new prereg, not a rerun.
3. `B64/rust29` did **not** regress here, so E11's loss is specific to its 1:1 rule and is not evidence
   against local density choice in general.

## Parent note (2026-11-29, authoritative where it differs)

Recounted from `arm-{off,on}/RESULTS.json` and `diag-on.jsonl`: totals **770 → 758 (−12)**, `net(19) = 0`
(all 19 flat), **5 other cases down by 12 hits, 0 up** — `v31/H3R08 −2`, `v31/H3C11 −4`,
`B64/csharp3 −1`, `H1/HR16 −1`, `H1/HC23 −4` — and the diag counters match the report exactly
(8,054 considered, 176 in-window found, **57 accepted in 51 cases**, 119 refused by size, bytes
5,833,342 → 5,779,546, items 9,756 → 9,699).

`DOSE_NULL` here is a **near-miss of the frozen threshold, not an absence of mechanism**: 51 cases against
a threshold of 60, with 57 real exchanges landed and every byte/item invariant intact. The prereg's dose
gate is the correct precedence, so the class stands as `DOSE_NULL`; but the measured direction is
**negative** (gains 0, losses 5, total −12) and the parent therefore treats E9b as **NO-GO in practice**,
not as "untested". Recording both, in this order, is the point: a threshold miss must not launder a
negative result.

Consequence for the roadmap: three arms have now tried to re-allocate bytes *inside* the delivered set
(E11 1:1 swap, E10 per-file cap + refill, E9b 2:1 intra-entity exchange) — 0, −242 and −12 hits,
`net(19)` 0, +4, 0. **Re-allocation inside 24 KiB is exhausted.** The remaining variables are the list the
choice is made from (recall depth) and the metric the choice is optimised for (P5), not the packing rule.
