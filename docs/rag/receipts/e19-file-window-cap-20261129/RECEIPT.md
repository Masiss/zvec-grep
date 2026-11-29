# E19 — per-file window cap before selection (RECEIPT)

Run 2026-11-29. Prereg frozen before the code: `E19-PREREG.md`, sha256
`f8324139030ce555c079040949d77e3afe156e6aba6ab21e635cbaa4c1c34a12` (text not edited).

Flag `ZVEC_RAG_FILE_WINDOW_CAP` (integer, unset or `0` = off; `8` is the registered dose) applied in the
fragment flow **after** `rank_fragments` and **before** the fit walk (`pipeline.rs`, between
`ranking::rank_fragments` and the later `fragment_recovery::select`): the ranked candidates are grouped by
`relative_path`, the first `k` of each are kept, and the survivors keep their original relative order.
Nothing else changed — no recall depth, no re-fill, no per-file byte share, no writer, no ranker, no
default. Scores and ranks of survivors are bit-identical to the uncapped list by construction (the result
is a subsequence), asserted in a unit test.
Environment otherwise frozen: `PREFLIGHT-v3.1` base + TES + answerability + `DIRECT_FILE_HEADERS=1`,
`--mode direct --refresh off`, 24,576 B / 64 items, 240 cases, 0 errors per arm.
Arms: `base50` (`--limit 50`), `cap8@50` (`--limit 50` + cap 8), `cap8@200` (`--limit 200` + cap 8),
run **sequentially** on one binary.

## Verdict

**NEGATIVE** — both cap arms fail the prereg's own POSITIVE gates; neither is INERT.

| arm | gate | requirement | measured | |
|---|---|---|---|---|
| `cap8@50` | 1 POSITIVE | hits `≥ 765` | **733** | ✘ |
| `cap8@50` | 1 POSITIVE | full-span `≥ 169` | **161** | ✘ |
| `cap8@50` | 1 INERT | packs byte-identical to `base50` in `≥ 95 %` of cases | **109 / 240 = 45.4 %** | ✘ (not inert) |
| `cap8@200` | 2 POSITIVE | hits `≥ 785` | **773** | ✘ |
| `cap8@200` | 2 POSITIVE | full-span `≥ 165` | 176 | ✔ |
| `cap8@200` | 2 POSITIVE | median candidates `≤ 70 %` of depth-200's 1 468 (≤ 1 027.6) | **991** (67.5 %) | ✔ |
| `cap8@200` | 2 POSITIVE | median wall `≤ 4.15 s` | **1.698 s** | ✔ |
| `cap8@200` | 4 NEGATIVE | "`cap8@200` fails any of its four conditions" | hits 773 < 785 | **fires** |

Verbatim prereg rules that decided it:

> 1. **`cap8@50`**: POSITIVE only if `hits ≥ 765` **and** `full-span ≥ 169`; **INERT** if its packs are
>    byte-identical to `base50` in ≥ 95 % of cases …; NEGATIVE otherwise.
> 2. **`cap8@200`**: POSITIVE only if `hits ≥ 785` **and** `full-span ≥ 165` **and** median candidates
>    ≤ 70 % of depth-200's 1 468 **and** median wall ≤ 4.15 s.
> 4. **NEGATIVE** if `cap8@50` loses hits/full-span, or `cap8@200` fails any of its four conditions.

`cap8@50` is decisively negative on both clauses (and far from inert: only 45.4 % of packs are
byte-identical, so the cap *is* a delivery-time lever at depth 50 — it just costs 37 hits). `cap8@200`
is the most interesting arm of the three: it clears candidates (991 vs 1 468) and wall (1.698 s vs
4.15 s) comfortably and gains full span (171 → 176), but it does **not** reach the required hit
count (773 vs 785). Rule 3 (`L2 ≥ 124`) was not run: `cap8@50` does not raise hits, and `cap8@200`
fails its own POSITIVE hit threshold, so the conditional gate cannot change the verdict (same
convention as E14/E17).

## Result

| | `base50` | `cap8@50` | `cap8@200` |
|---|---|---|---|
| hits (240 cases) | **770** | **733** (−37) | **773** (+3) |
| assertions | 927 | 927 | 927 |
| T19 (19 cases) | 9 | 9 (**net 0**) | **24 (net +15**, 5 gained / 0 lost) |
| other 221 | — | 2 gained / **13 lost** | 6 gained / 9 lost |
| `net_t19` | — | **0** | **+15** |
| total net hits | — | **−37** | **+3** |
| packs differing (bytes or items) | — | **131 / 240** | **231 / 240** |
| packs byte-identical (sha256 of `pack.json`) | 240 | **109 / 240 (45.4 %)** | 2 / 240 (0.8 %) |
| median candidates (`selection:` footer) | **380** | **293.5** (−22.8 %) | **991** (−32.5 % vs 1 468) |
| median distinct files (pack) | 19 | 19.5 | 19 |
| median delivered bytes | 24,500 | 24,505.5 | 24,492 |
| median delivered items | 40 | 39 | 39 |
| delivered items total | 9,756 | 9,629 | 9,554 |
| mean item size | 597.9 B | 606.9 B | 611.7 B |
| median wall / case | 1.069 s | 1.085 s | 1.698 s |
| mean wall / case | 1.297 s | 1.247 s | 2.229 s |
| `items_cap_bound` (items == 64, bytes < cap) | 7 | 5 | 8 |
| packs over 24,576 B / over 64 items | 0 / 0 | 0 / 0 | 0 / 0 |
| errors | 0 | 0 | 0 |

`base50` reproduces the frozen 24 KiB baseline exactly (770 hits / 927 assertions / median 24,500 B /
40 items / 19 files / full-span 171), which is the arm's provenance check.

## `compare()` blocks, verbatim (`--baseline arm-base50/RESULTS.json`)

`cap8@50`:

```json
{
 "baseline": "arm-base50/RESULTS.json",
 "shared_cases": 240,
 "net_t19": 0,
 "t19_gains": 0,
 "t19_losses": 0,
 "gain_other": 2,
 "loss_other": 13,
 "total_net": -37,
 "packs_differing": 131
}
```

`cap8@200`:

```json
{
 "baseline": "arm-base50/RESULTS.json",
 "shared_cases": 240,
 "net_t19": 15,
 "t19_gains": 5,
 "t19_losses": 0,
 "gain_other": 6,
 "loss_other": 9,
 "total_net": 3,
 "packs_differing": 231
}
```

## Every changed case (imported scorer, per case)

`cap8@50` — 15 cases change; six lose **all four** assertions, and the total loss is −37 hits while the
median pack is 5.5 B *bigger* than the uncapped arm:

| case | assertions | base50 hits | cap8@50 hits | bytes | items | Δhits |
|---|---|---|---|---|---|---|
| `B64/csharp30` | 2 | 1 | 2 | 24,528 → 24,571 | 40 → 42 | +1 |
| `B64/rust26` | 2 | 2 | **0** | 24,481 → 24,524 | 31 → 34 | −2 |
| `B64/rust3` | 4 | 4 | 3 | 24,575 → 24,491 | 37 → 36 | −1 |
| `B64/rust9` | 4 | 2 | **0** | 24,548 → 24,205 | 36 → 30 | −2 |
| `H1/HC03` | 4 | 4 | **0** | 23,395 → 24,080 | 22 → 30 | −4 |
| `H1/HR10` | 4 | 4 | **0** | 24,366 → 24,569 | 47 → 46 | −4 |
| `H2/SR18` | 4 | 4 | **0** | 24,172 → 24,094 | 35 → 35 | −4 |
| `H3/TR02` | 4 | 4 | **0** | 20,962 → 24,543 | 64 → 38 | −4 |
| `H3/TR18` | 4 | 4 | **0** | 24,370 → 24,576 | 44 → 46 | −4 |
| `H3/TR19` | 4 | 4 | **0** | 24,515 → 24,541 | 47 → 49 | −4 |
| `v31/H3C03` | 6 | 0 | 2 | 24,478 → 24,022 | 28 → 35 | +2 |
| `v31/H3C09` | 5 | 5 | 3 | 24,492 → 23,904 | 33 → 34 | −2 |
| `v31/H3R08` | 3 | 3 | 1 | 24,317 → 24,508 | 33 → 30 | −2 |
| `v31/H3R10` | 7 | 5 | 1 | 24,354 → 24,098 | 38 → 33 | −4 |
| `v31/H3R13` | 6 | 6 | 3 | 24,561 → 24,568 | 37 → 36 | −3 |

`cap8@200` — 20 cases change, and the T19 movement is entirely the acquisition tail coming into recall
at depth 200:

| case | assertions | base50 hits | cap8@200 hits | bytes | items | Δhits |
|---|---|---|---|---|---|---|
| `B64/rust2` | 4 | 2 | 3 | 23,979 → 24,528 | 44 → 39 | +1 |
| `B64/rust23` *(T19)* | 2 | 0 | 2 | 24,568 → 24,572 | 32 → 33 | +2 |
| `B64/rust3` | 4 | 4 | 3 | 24,575 → 23,969 | 37 → 35 | −1 |
| `B64/rust31` *(T19)* | 2 | 1 | 2 | 24,264 → 24,141 | 39 → 38 | +1 |
| `B64/rust7` | 4 | 2 | 4 | 24,526 → 24,033 | 33 → 36 | +2 |
| `B64/rust9` | 4 | 2 | **0** | 24,548 → 24,214 | 36 → 30 | −2 |
| `H1/HC03` | 4 | 4 | **0** | 23,395 → 24,080 | 22 → 30 | −4 |
| `H1/HC20` *(T19)* | 4 | 0 | 4 | 24,509 → 24,575 | 56 → 48 | +4 |
| `H1/HR07` *(T19)* | 4 | 0 | 4 | 24,396 → 24,436 | 32 → 27 | +4 |
| `H1/HR10` | 4 | 4 | **0** | 24,366 → 24,535 | 47 → 52 | −4 |
| `H2/SR01` | 4 | 0 | 4 | 24,554 → 24,569 | 43 → 38 | +4 |
| `H2/SR18` | 4 | 4 | **0** | 24,172 → 24,571 | 35 → 38 | −4 |
| `H3/TC22` | 4 | 0 | 4 | 24,561 → 24,161 | 34 → 29 | +4 |
| `H3/TR02` | 4 | 4 | **0** | 20,962 → 24,491 | 64 → 39 | −4 |
| `H3/TR11` | 4 | 1 | 4 | 24,256 → 24,273 | 54 → 62 | +3 |
| `H3/TR17` *(T19)* | 4 | 0 | 4 | 24,502 → 24,570 | 34 → 32 | +4 |
| `v31/H3C03` | 6 | 0 | 2 | 24,478 → 23,272 | 28 → 29 | +2 |
| `v31/H3R08` | 3 | 3 | 1 | 24,317 → 24,514 | 33 → 37 | −2 |
| `v31/H3R10` | 7 | 5 | 1 | 24,354 → 24,098 | 38 → 31 | −4 |
| `v31/H3R13` | 6 | 6 | 3 | 24,561 → 24,540 | 37 → 36 | −3 |

The T19 gains are `rust23`, `rust31`, `HC20`, `HR07`, `TR17` — five of the twelve acquisition cases the
pre-pool simulation lists as reachable **only past rank 200** (`SIM.md` §3). They are a depth effect,
not a cap effect: the cap arm is the only depth-200 arm in this experiment, so nothing here separates
"depth 200 with cap 8" from "depth 200 without cap". The three cases that lose 4 hits at *both* depths
(`HC03`, `HR10`, `SR18`) and the two lost at depth 50 as well (`TR02`, plus `TR11`'s +3) show the cap's
own price separately.

## Scorer-free coverage (`profile-coverage.py` copied into the task dir and pointed at all three arms)

| | `base50` | `cap8@50` | `cap8@200` |
|---|---|---|---|
| cases with gold spans | 240 | 240 | 240 |
| gold files all present | 228 | 227 | 229 |
| span ≥ 1 byte | 211 | 203 | 212 |
| **full span** | **171** | **161** | **176** |
| median gold coverage % | 100.0 | 100.0 | 100.0 |
| precision (Σ gold bytes / Σ delivered bytes) | 0.0277 | 0.0268 | 0.0279 |
| gaps by code | `{}` | `{}` | `{}` |

Paired against `base50`:

| | `cap8@50` | `cap8@200` |
|---|---|---|
| full span lost | **11** | 7 |
| full span gained | 1 | 12 |
| cases where gold coverage dropped | 14 | 11 |
| cases where gold coverage rose | 2 | 16 |

The cap at depth 50 changes which windows of a file survive, so it moves gold coverage in both
directions on 16 cases and loses full span on 11 — consistent with the simulation's own prediction
(`k = 8` keeps 270/301 spans, i.e. it removes gold by design). At depth 200 the extra recall more than
pays for the removals (full span 171 → 176), which is why the arm's *quality* gates are fine and only
the hit count fails.

Ten largest byte drops are recorded in `COVERAGE.txt`; on `cap8@50` all ten are ≤ −1.4 kB and 6 of
them keep gold coverage unchanged — the cap mostly removes redundant windows, exactly the local
mechanism hypothesised, and it still costs 37 hits globally.

## Why the cap costs hits at depth 50

The cap is applied to the *ranked candidate list*, and the fit walk is rank-ordered with a byte budget.
A file that contributes 20 windows at depth 50 is a file whose head windows already consumed bytes; its
9th–20th windows are the ones the walk reaches when the pack is squeezed. Removing them removes the
pack's remaining source of *new files*: the pack then refills with more windows of the fat head, which
is why median bytes/items barely move (24,500 → 24,505.5 B, 40 → 39 items) while hits fall 37 and
distinct files rise slightly (19 → 19.5). `H3/TR02` is the clean example: 64 items (items-cap-bound)
at 20,962 B off, 38 items at 24,543 B on, 4 → 0 hits.

## What this does *not* show

- **Not** that the depth-200 candidate reduction is worthless: `cap8@200` reaches 991 candidates
  (−32.5 %, matching the simulation's −32.9 %) at 1.698 s median wall instead of E12's 4.15 s, and
  gains full span. It fails only the preregistered hit threshold (773 vs 785).
- **Not** an attribution of the T19 +15 to the cap: no depth-200-no-cap arm ran here, and all five
  gained T19 cases are the acquisition tail the simulation already identified as depth-bound.
- **Not** a cost statement: no answer-level or token-cost harness ran; wall is a single-run median.
- **Not** transferable to the product default path: all three arms run the fragment profile
  (`FRAGMENT_FLOW`, `FRAGMENT_RELEVANCE`, `RANK_RRF_ONLY`, `BUDGET_SELECT` + TES/answerability/
  direct-file headers).
- One run per arm, exposed cohorts, `k = 8` is the preregistered dose (not tuned). No confidence
  interval is reported: the gates are hard counts and pack differences are deterministic.

## Provenance

- Prereg: `~/.cache/zvec-grep/e19-file-window-cap-20261129/E19-PREREG.md`, sha256
  `f8324139030ce555c079040949d77e3afe156e6aba6ab21e635cbaa4c1c34a12` (unchanged).
- Patch: `e19-file-window-cap.patch`, sha256
  `320104fcb432c4e36c4da2d20034d0b2ce2870df6f174199614be00052b2cef1`, 3 files
  (`ranking/mod.rs` +45, `pipeline.rs` +8/−2, `ranking/tests.rs` +61).
- Code committed on `work/recover-rag-evidence-20261126` as **`dd30e4a2`** (experiment) and, because the
  verdict is not POSITIVE, reverted with `git revert --no-edit` as **`00ee48cd`** (no push, no tag, no
  default change). Base HEAD `106105898a24e94f3b5bc36fb87c4a73a78aa5b2`.
- Binary used by all three arms:
  `e7884fe9996aab5323ad1e85d81c80852c8c0d54e3abc05f90dcedd631503587`
  (`~/.cache/zvec-grep/rust-target-recovered-20261105/release/zg`, recorded in every `RESULTS.json`),
  `strings | grep -c ZVEC_RAG_FILE_WINDOW_CAP` = 1. Built once with `cargo build --release -p zg`
  (1m03s) at HEAD `106105898a` plus the E19 patch, `ORT_DYLIB_PATH` = `LD_LIBRARY_PATH` =
  `~/.cache/zvec-grep/rag-answerability-20261128/port/lib`.
- Arm outputs: `~/.cache/zvec-grep/e19-file-window-cap-20261129/{arm-base50,arm-cap8-50,arm-cap8-200}`
  (240 packs + `RESULTS.json` each), `ANALYSIS.json` (medians, byte-identical counts, `compare()`
  blocks), `COVERAGE.txt` (`profile-coverage.py`, no answer scorer), arm log `/tmp/e19-arms.log`.
- Arm wall clock: `base50` 5m12s, `cap8@50` 5m00s (sequential), `cap8@200` 8m56s.

## Tests

- `cargo test -p zg-engine --lib -- ranking::tests::file_window_cap`: **2 passed** —
  `file_window_cap_keeps_a_scored_subsequence` (capped list is a subsequence of the ranked input with
  identical scores, ranks and paths; every path appears ≤ 2 times at `k = 2`) and
  `file_window_cap_off_and_above_the_population_keep_every_candidate` (`k = 0` and `k >` population
  return the input unchanged).
- `cargo fmt --check -p zg-engine` clean on the three touched files.
- `cargo test -p zg-engine --lib`: **883 passed, 1 failed, 29 ignored**. The failure is the known
  config lock flake (`config::tests::config_permissions_are_private_on_creation_and_preserved_on_update`,
  `ZG.ENGINE.RESOURCE_BUSY` on a shared lock under parallel tests); it passes alone (`1 passed`), and none
  of the three touched files is in `config.rs`/`workspace/lock.rs`.
