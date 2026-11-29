# E9a — fit by clipping instead of skipping: receipt

Worktree `/home/masis/src/zvec-grep-rust-rag-20261126`, branch
`work/recover-rag-evidence-20261126`, base HEAD `a11a28d6` (clean except the pre-existing
`rust/docs/rag-fragment-flow-status-20261126.md` and untracked docs, all left alone).

This file was started **before any measurement**. The prereg below is frozen as written at
2026-11-29T11:07+07:00. The experiment code is **not in the tree**: reverted after the run,
patch kept at `e9a-fit-by-clip.patch` (sha256 `b5e4c1dfb531b478929deaa0bf870aedca8841ca82cb4086f99e608ba99f03e4`).

## 1. Frozen gates (written before measuring)

**Question.** E7 measured that the acceptance path skips a correct-but-large piece when it does
not fit the byte cap (80,606 pieces / 68 MB skipped across the 240 exposed cases; 125 carrying
gold, 120,214 B; 65/240 cases affected; on T19 alone 9 gold pieces / 5,929 B across 6/19 cases).
Does delivering the **largest prefix that fits** (opt-in) convert the 19 all-or-nothing targets
without a regression on the other 221 exposed cases?

**Change under test (opt-in only).** `ZVEC_RAG_FIT_BY_CLIP=1` (default off; unset behaviour is
byte-identical to the current branch). When a piece does not fit the remaining byte budget but
at least `MIN_CLIP = 384` bytes remain, deliver the largest prefix that fits: last `\n` before the
limit when that prefix is at least `MIN_CLIP`, otherwise the last valid UTF-8 boundary. The
delivered range end is shortened to match the prefix, so the `060192c` verification path
(`read_source_range(start,end) == content`) still holds. If the prefix would be below
`MIN_CLIP`, the piece is skipped exactly as before. Item budget, deterministic order and the
single byte budget are unchanged.

**Arms.** Same binary for both arms; only the flag differs.
- `OFF` = `/tmp/zg-e9a` with `ZVEC_RAG_FIT_BY_CLIP` unset.
- `ON` = `/tmp/zg-e9a` with `ZVEC_RAG_FIT_BY_CLIP=1` and
  `ZVEC_RAG_CLIP_DIAG_FILE=<on-dir>/clip-diag.jsonl`.

Harness: `python3 ~/.cache/zvec-grep/rag-arch-20261128/e2-window/run_arm.py <BINARY> <OUTDIR>
<extra-env>`, frozen `base_environment` of `PREFLIGHT-v3.1.json` (24576 B / 64 items, fragment
flow, relevance, rank-only, budget select) plus the harness defaults (`TARGETED_EVIDENCE=1`,
`ANSWERABILITY_RESERVE=1`, `DIRECT_FILE_HEADERS=1`), `--limit 50 --fuse --mode direct --refresh
off`. `summary.hits` / `summary.assertions` from `run_quality.score(..., 'v3.1')`.

**Sets.**
- `T19` = the 19 ids in `~/.cache/zvec-grep/rag-arch-20261128/wrongfile.json`.
- `R221` = the other 221 cases of the same 240-case run.
- `net(T19) = hits_ON(T19) - hits_OFF(T19)`; likewise for every case.

**Gates.**
- **POSITIVE** iff `net(T19) >= +5` **and** the other 221 cases lose at most 3 assertions in
  total (`net(R221) >= -3`).
- **NEGATIVE** iff `net(T19) <= +1`.
- **INCONCLUSIVE** otherwise.
- **Default path unchanged**: `python3 ~/.cache/zvec-grep/rag-arch-20261128/nodrift_gate.py`
  run synchronously in one bash call (`timeout 2400`) with the flag unset must print
  `NODRIFT_OK` (off 128/128, on 240/240 byte-identical to the frozen receipts). If the process
  dies after all packs exist but before `SUMMARY.json`, the verdict is recomputed from the packs
  and the receipt says so.
- **Invariants in both arms**: 0 arm errors; every pack within 24,576 B delivered union and 64
  items (`run_quality` integrity errors = 0); every delivered piece matches its source range.
- **Out of scope**: L2 holdout and the 20-case reserve are not run or opened. No reindex, no
  default change, no push.

**Reporting rule.** Both arms' totals, per-case deltas with case ids (never only the net), the
clip instrumentation table (per case: clipped pieces, original/clipped bytes, clipped pieces
carrying gold, whether the surviving prefix contains the gold span), and the binary hash used by
both arms. If NEGATIVE, revert the code, keep the patch with its sha256, and say so.

## 2. Implementation (reverted after the run)

Four files, all behind `ZVEC_RAG_FIT_BY_CLIP`; `git diff` is the patch above.

1. `fragment_recovery.rs` — `accept_with_caps` split the item-cap and byte-cap branches (same
   behaviour when the flag is off). On a byte-cap refusal with the flag on, it computes
   `room = byte_budget - used`, calls `clip_piece_to_room` and delivers the clipped piece when
   384 B ≤ prefix; otherwise it skips as before. `clip_cut` prefers the last `\n` whose prefix is
   ≥ `MIN_CLIP`, else floors to a UTF-8 boundary (never cuts a character). `clip_piece_to_room`
   reuses `context::text_range_for_slice` so `content_range`/`excerpt_range` end and
   `end_byte_offset` move with the content (Byte ranges are adjusted too; File ranges are never
   clipped). The flag is read once per selection (`select_inner`) and threaded through every
   `accept_with_caps` caller: `baseline_select`, `accept_actions`, `select_with_companions`,
   `select_with_facet_source`, and the answerability reserve's trial acceptance.
2. `fragment_recovery.rs` — `ClipReport` counts pieces/original/clipped bytes and records each
   event; `write_clip_report` appends one JSON line per selection to `ZVEC_RAG_CLIP_DIAG_FILE`
   (inert when unset, one line per case so case pairing is exact).
3. `context.rs` — `select_reported` returns `(items, ClipReport)`; `fragment_budget_select`
   forwards it; `build_context_result` emits a `DeliveredClipped` gap with the counts when any
   piece was clipped (status becomes `partial` only in that case).
4. `api/context.rs` — additive `ContextGapCode::DeliveredClipped` variant (emitted only with the
   flag on and a clip; default path unchanged).

Tests added (6, all passing while the code was in the tree):
`fit_by_clip_cuts_at_a_line_boundary`, `fit_by_clip_falls_back_to_a_utf8_boundary`,
`exactly_fitting_piece_is_unchanged`, `remaining_room_below_the_minimum_clip_still_skips`,
`clipped_pieces_never_exceed_the_byte_budget`, `clipping_does_not_change_the_item_count`.

## 3. Verification

**Provenance lesson (important).** The first gate run and the first arm pair used
`f57a309c…`, the stale `target/release/zg` from 11:03 that predates the code, because the build
used `cargo build --release -p zg-cli` while the `zg` binary lives in the separate `zg` package.
Those runs were **discarded**: the arms were byte-identical and `clip-diag.jsonl` never appeared.
The reported numbers below are from the correct binary, **`800775dd6da7af5982acbb4701acd86ab48287ec4daf648d5a5c4b0f008edd8f`**
(`cargo build --release -p zg`; `strings` confirms `ZVEC_RAG_FIT_BY_CLIP` is present), copied to
`/tmp/zg-e9a`, used by both arms.

- **NODRIFT_OK** on `800775dd…` with the flag unset: off 128/128, on 240/240 identical,
  0 differs, 0 errors (`rag-arch-20261128/nodrift/SUMMARY.json`). The earlier `f57a309c…`
  `NODRIFT_OK` is not evidence for this change.
- Engine suite: **880 passed / 0 failed / 28 ignored** with the experiment code in the tree;
  after revert **874 passed / 0 failed / 28 ignored** (the 6 new tests are gone with the patch).
- Both arms: 240 cases, 0 errors, 927 assertions, **integrity errors = 0** in all 480 packs
  (every delivered piece still equals its source range — the clip range update keeps the
  verification contract). Delivered bytes: OFF 5,833,342 B, ON 5,834,051 B.
- `diff -rq arm-off arm-on` → 164 packs differ + the ON-only diag file (165 lines): the flag
  genuinely fired.
- One-case probe before the arms: `B64/rust14` with the flag on produced a diag line with
  2 clips and no integrity errors.

## 4. Measurements

### 4.1 Arm totals and per-case deltas

| Arm | Cases | Errors | Hits | Assertions | T19 hits |
|---|---:|---:|---:|---:|---:|
| OFF (flag unset) | 240 | 0 | 770 | 927 | 9 / 62 |
| ON (`ZVEC_RAG_FIT_BY_CLIP=1`) | 240 | 0 | 770 | 927 | 11 / 62 |

**Assertion delta = 0 (770 → 770).** Only four cases moved, all with clips; every other case is
assertion-identical:

| Case | T19 | OFF → ON | vectors off → on | clip pieces in the case |
|---|---|---:|---|---:|
| `v31/H3R03` | | 3 → 5 (+2) | `11100` → `11111` | 1 (`src/_faq.rs`) |
| `B64/rust9` | | 2 → 0 (−2) | `0011` → `0000` | 2 (`clap_builder/src/builder/command.rs`) |
| `B64/rust25` | yes | 0 → 2 (+2) | `00` → `11` | 2 (`clap_mangen/examples/man.rs`) |
| `B64/rust26` | | 2 → 0 (−2) | `11` → `00` | 1 (`clap_builder/src/macros.rs`) |

Totals: `net(T19) = +2 / −0`; `net(R221) = −2`; R221 loss cases = 2 (≤ 3). Frozen-gate verdict:
**INCONCLUSIVE** (`net(T19) = +2` is between NEGATIVE ≤ +1 and POSITIVE ≥ +5). For the mechanism
the conclusion is **NEGATIVE**: net assertion gain across all 927 assertions is **0**, and no
clipped piece carried gold bytes (below), so promotion is not supported.

**T19 note (measured, not the steering's `+0/−0`).** The artifacts score T19 as 9 → 11, not
+0/−0: `arm-off/RESULTS.json` and `arm-on/RESULTS.json` both contain `B64/rust25` with vectors
`[false,false]` and `[true,true]` respectively, and `run_quality.score` on the two stored packs
reproduces it (`examples/tutorial_builder/04_02_parse.rs`, the only source ref, is absent from
the OFF pack and present in the ON pack). The +2 is **not clip recovery**: rust25's two clipped
pieces are in `clap_mangen/examples/man.rs`, not in the gold file. It is a second-order effect of
threading `fit_by_clip` through the answerability reserve's *trial* acceptance
(`accept_actions(trial, …, fit_by_clip)`), which changes which reserve candidate wins. The same
second-order reshuffle explains `H3R03` (+2) and the two losses. None of these four cases has a
clipped piece in its gold file.

### 4.2 Clip instrumentation (per case in `tables.md`; joined with the scorer's gold matcher)

- **267 pieces clipped across 174 / 240 cases**; original 375,448 B → delivered prefix 236,432 B
  (**63.0 %** of the refused bytes delivered).
- **0 / 267 clipped pieces contained gold bytes.** 0 / 267 had a delivered prefix that kept a
  gold span (`gold kept/orig = 0/0 B` on every row).
- T19: **21 clipped pieces across 14 / 19 cases; 0 gold-bearing, 0 prefixes keeping gold.**
- `tables.md` lists every case with clips (pieces, original/kept bytes, gold pieces, prefix-keeps,
  gold bytes kept/original, assertions off→on).

Why so few gold opportunities: E7's own diag puts the **room-at-skip distribution** at
n=80,606 skips, p10 = 0 B, p25 = 3 B, p50 = 7 B, p75 = 22 B, p90 = 44 B, max 1,844 B; only
**960 skips (1.19 %)** had `room ≥ 384`, and only **7 of those 960** carried gold (E7 overall:
125 / 80,606 = 0.16 %). At E7's rate, 267 clips would be expected to contain ≈ 2 gold-bearing
pieces; the measured set contains 0. The policy is therefore not inert (267 clips fired), but the
pieces that reach ≥ 384 B of leftover room are almost never the gold-bearing ones, and none of
the 267 delivered prefixes moved an assertion.

### 4.3 What this establishes

Clipping recovers previously-refused **bytes** (139 KB, 63 % of the refused original bytes) but
not **evidence**: none of the 267 clipped prefixes carried gold bytes, and total assertions did
not move. The four ±2 movements are reserve/displacement reshuffles caused by the trial
acceptance modeling clipping, not by clipped content; they cancel to 0 overall. Keeping a flag
that cannot convert evidence would add public surface (`DeliveredClipped`) and second-order
selection effects for no gain, so the code was reverted.

## 5. Revert and artifacts

- Code reverted with `git checkout --`; tree back at `a11a28d6` (only the pre-existing docs
  modification/untracked files remain). Patch:
  `e9a-fit-by-clip.patch`, sha256 `b5e4c1dfb531b478929deaa0bf870aedca8841ca82cb4086f99e608ba99f03e4`;
  `git apply --check` against the base tree passes.
- Artifacts in this directory: `arm-off/`, `arm-on/` (RESULTS.json, per-case pack.json,
  `clip-diag.jsonl`), `analysis.json` (rescored per-case rows + clip/gold join), `tables.md`
  (per-case clip table), `analyze.py`, `probe/` (single-case probe), `e9a-fit-by-clip.patch`.
- Binary used by the reported gate and arms: `800775dd…`; stale pre-code binary `f57a309c…`
  runs discarded. L2 holdout and the reserve were not opened.
- After the revert the shared `rag-arch-20261128/target/release/zg` was rebuilt from the base tree
  (`bfbe0ea7…`, no `ZVEC_RAG_FIT_BY_CLIP` literal) so the gate's default binary path cannot
  silently run the experiment code; `/tmp/zg-e9a` (800775dd…) is kept as the experiment binary.
