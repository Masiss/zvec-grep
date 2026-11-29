# E11 — entity allocates, fragment delivers (RECEIPT)

Run 2026-11-29. Prereg (frozen before code): `E11-PREREG.md` in this directory, **v3**
`sha256 0994eff29a1e43f5222c3c763f6983a998d77c2bf2d9d01ced8279e4ecf96f5a`. v1 (`c8fb446b…`) and v2
(`f8908478…`) are preserved in the same file with the reason each was withdrawn **before any code was
written and before any arm ran**; neither was implemented or measured.

## Verdict

**NEGATIVE** under the frozen gate 6: `net(19) = 0` while the dose counters show the mechanism fired
(84 accepted swaps in 68/240 cases). `loss(other 221) = 1` (limit 3), so the loss gate passed and the
gain gate did not.

Carry this qualification, it is part of the result: the arm tested a **1:1, no-byte-growth** local
choice. Of 1,305 density-eligible local swaps, **1,221 (93.5 %) were refused by the size invariant**
(the incoming window was larger than the member it would replace). The negative therefore says
"a density-chosen replacement that may not grow that entity's bytes does not recover gold"; it does
**not** falsify local density choice when bytes are free to trade. That version needs a byte-neutral
exchange mechanism and is a separate prereg.

## Mechanism as measured

`ZVEC_RAG_ENTITY_ALLOC=1`, default **off** (strict boolean, `SelectionPolicy` path, same warnings as every
other switch). After all selectors/overlays and before the single request-budget choke point, on the
rendered-items surface:

- group delivered items by `(relative_path, entity_id)`, frame = `item.range` (the entity's own source
  span, shifted for BOM exactly as the selector does);
- density of a window: `2` = intersects the entity's first non-blank line, `1` = starts inside the first
  quarter of the span, else `0`;
- `out` = the entity's lowest-density delivered member (ties: highest rank); `in` = the entity's densest
  **not-yet-delivered** pool candidate (ties: lowest rank);
- replace `out` with `in` iff `density(in) > density(out)` **and** `len(in) <= len(out)`; at most one
  replacement per entity per request, landing in the same slot and keeping the same rank.

Invariants asserted in code and verified on the packs: item count unchanged (0 violations / 240),
delivered bytes never grow (0 violations / 240), other entities' items never removed (module guarantees
it by construction and the byte/item counts confirm it), budget and range verification untouched.
Total delivered bytes moved by **−2,340 B over 240 packs** (windows are only ever compressed, never added).

## Arm provenance

| | |
|---|---|
| Binary | `/home/masis/.cache/zvec-grep/rust-target-recovered-20261105/release/zg`, `sha256 58e99f55c1abd91d3c142d358983bd24c0dba02516762c1afbaec02b887c721f` |
| Flag proof | `strings <bin> \| grep -c ZVEC_RAG_ENTITY_ALLOC` = **2** (switch + diag sink) |
| Built from | worktree `/home/masis/src/zvec-grep-rust-rag-20261126`, branch `work/recover-rag-evidence-20261126` @ `a11a28d6` + the arm commit (below); binary mtime 13:03, no `crates/**/*.rs` newer than it |
| Arms | **one binary**, `off` = no flag, `on` = `ZVEC_RAG_ENTITY_ALLOC=1` + `ZVEC_RAG_ENTITY_ALLOC_DIAG_FILE` |
| Env | frozen `PREFLIGHT-v3.1` base environment (`FRAGMENT_FLOW=1`, `FRAGMENT_RELEVANCE=1`, `SELECT_RANK_ONLY=1`, `BUDGET_SELECT=1`, `BYTE_BUDGET=24576`, `ITEM_BUDGET=64`) + TES + answerability + `DIRECT_FILE_HEADERS=1`, `--limit 50 --mode direct --refresh off` |
| Harness | `rag-arch-20261128/e2-window/run_arm.py` (identical to E7/E8/E9c), 240 cases, 0 errors per arm |
| Wall | off ≈ 530 s, on 530.52 s, peak RSS 438 MB |

## Results (240 exposed cases; hits = `semantic_hit_vector` sum)

| | off | on | Δ |
|---|---|---|---|
| total hits | 770 | 768 | **−2** |
| assertions | 927 | 927 | 0 |
| T19 hard cases (19) | — | — | **net 0** (0 gains, 0 losses) |
| other 221 | — | — | 1 loss, 0 gains |

- The off arm reproduces the frozen **24 KiB** baseline exactly: 770 hits / 927 assertions, which is
  the figure E8 recorded for this budget (E8: 24k **770**, 32k 768, 48k 779 — the 32k/48k receipts are
  *not* the baseline).
- Cross-build inertness: the E10 arm was measured later from a different commit and binary
  (`b1e3dd5a…`) and its off arm is **per-case identical** to this one (same hits, same bytes), so the two
  default-off builds agree and the flag-off path did not drift between arms.
- The single loss is **B64/rust29: 2 → 0 hits** — a real regression, not noise in the counter.
- 68/240 packs changed; T19 in detail: 16 cases flat at 0, three cases flat at 1, 4, 4 — the same cases
  that were flat before. No T19 case gained.

## Dose counters (mandatory, from `diag-on.jsonl`, 240 rows)

| counter | value |
|---|---|
| delivered entities considered | 8,147 |
| entities with any not-yet-delivered same-entity candidate | 2,024 (240/240 cases) |
| density-eligible | 1,305 (240/240 cases) |
| **swaps accepted** | **84** (68 cases: 53×1, 14×2, 1×3) |
| refused by the size invariant | 1,221 (238/240 cases) |
| unreadable spans | 0 |
| items (sum) | 9,756 before / 9,756 after |
| bytes (sum) | 5,833,342 before / 5,831,002 after |

So the arm is **not** `DOSE_NULL` (the candidate population is large, every case has eligible local
choices); it is a negative **at the byte-non-growing dose**. Example accepted swap:
`clap_builder/src/parser/arg_matcher.rs`, entity `…4fd9`, out `[4992,6824)` density 0 (1832 B) →
in `[485,2285)` density 2 (1800 B).

Not produced, and why: the prereg asked for the gold-window read-out on the 3 `delivered-but-wrong-span`
control cases; the handoff names the number of cases but not their ids, so it is **NOT_COMPUTED** rather
than guessed. The T19 per-case deltas (all zero) are the available substitute.

## Gates

1. `net(19) >= +5` — **FAILED** (0).
2. `loss(other 221) <= 3` — passed (1).
3. `NODRIFT_OK` on the exact binary hash — **not run, not applicable**: gate 1 failed, and the prereg
   makes the no-drift gate conditional on a positive. Nothing default-on changed, so the flag cannot
   drift an unflagged request.
4. L2 gate — not run (conditional on 1–3).
5. Reserve (20 cases) — **still closed, not read**.
6. Verdict class: `NEGATIVE` (not `INERT`: swaps = 84; not `DOSE_NULL`: eligible in 240/240 cases).

## Verification run for this receipt

- `cargo fmt --all --check` → clean.
- `cargo test -p zg-engine --lib entity_alloc -- --test-threads=1` → **7 passed**, 0 failed
  (includes one-replacement-per-entity, untouched-without-entity, size-refusal and opt-in tests).
- The worker's own run recorded `cargo test -p zg-engine --lib` → 884 passed / 0 failed before the arms.
- Invariant scan over all 240 packs (`COMPARE.json`): 0 item-count violations, 0 byte-growth violations.

## Cost and housekeeping

- One build, two arm runs (≈ 9 min each), 12 GB of unrelated stale build cache was freed by the parent
  before this arm (see `docs/rag/receipts/INDEX.md` amendment) — no measurement was taken from it.
- Rejected as a mechanism and reverted, exactly as E7/E9a were. Branch `work/recover-rag-evidence-20261126`:
  arm commit **`c6181e0a`** → revert **`893832e3`**; working tree back to `a11a28d6` + the pre-existing
  doc modification. Diff kept as `e11-entity-alloc.patch` here and in `docs/rag/receipts/patches/`
  (`sha256 8993cc449001ee114784…`), so the work is recoverable but not in the delivery path. Not pushed.

## What this round adds to the next decision

1. The **local choice itself is cheap and available** (1,305 eligible replacements in 240 cases at
   zero byte cost), but at this dose it does not hit gold: 84 replacements, 0 gains, 1 loss.
2. The binding constraint is not the idea, it is the **byte invariant I froze** (93.5 % refusal). Any
   follow-up must trade bytes explicitly — swap a larger dense window in and a smaller one out **within
   the same budget**, which is an exchange rule, not a cap (E9b's "evidence density" line), or it will
   measure the guard again.
3. `rust29` regressed 2 → 0: record it as a case to inspect before any second arm, not as noise.
