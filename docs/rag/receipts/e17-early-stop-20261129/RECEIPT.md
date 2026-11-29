# E17 — early stop on clipped slivers (RECEIPT)

Run 2026-11-29. Prereg frozen before the code: `E17-PREREG.md`, sha256
`20a843b073f4a8525a3a85aabdeeae62fa1dfb3e40ecee35e92edf4793a0567b` (text not edited).

Flag `ZVEC_RAG_EARLY_STOP` (strict boolean, default off) implemented in the fragment fit loop
(`fragment_recovery::baseline_select`, where `accept_with_caps` decides admission), parsed in
`SelectionPolicy` and carried in `RecoveryOptions`. A candidate's *new* bytes are what
`clip_fragment_overlap` leaves of it after the already-delivered ranges of the same file; the walk ends
(keeps what it has, no re-fill) when that is `< 128 B` and the two preceding candidates were also
`< 128 B`. Byte/item caps, order, scores and the writer are untouched.
Environment otherwise frozen: `PREFLIGHT-v3.1` base + TES + answerability + `DIRECT_FILE_HEADERS=1`,
`--limit 50 --mode direct --refresh off`, 24,576 B / 64 items, 240 cases, 0 errors per arm.

## Verdict

**NEGATIVE** — the prereg's gate 2 fires on two independent clauses.

| gate | requirement | measured | |
|---|---|---|---|
| 1 POSITIVE | hits `≥ 765` | **764** | ✘ |
| 1 POSITIVE | full-span cases `≥ 169` | 170 | ✔ |
| 1 POSITIVE | total delivered bytes `≤ 23,500` (`≥ 4 %` down) | median **24,315** (off 24,500, **−0.75 %**) | ✘ |
| 1 POSITIVE | no case loses `≥ 2` hits | **2 cases lose 4 each** | ✘ |
| 2 NEGATIVE | hits `< 765` | 764 | **fires** |
| 2 NEGATIVE | any case loses `≥ 3` hits | `H1/HR16` 4→0, `H2/SR15` 4→0 | **fires** |
| 2 NEGATIVE | full-span `< 166` | 170 | does not fire |
| 3 DOSE_NULL | median items fall by `< 1` | 40 → **34** (−6) | dose is real |

Verbatim prereg rules that decided it:

> 1. **POSITIVE (efficiency)** iff **hits ≥ 765** (non-inferiority within 5 of 770), **full-span
>    cases ≥ 169** (within 2 of 171), **total delivered bytes ≤ 23,500** (≥ 4 % down), and **no case
>    loses ≥ 2 hits**.
> 2. **NEGATIVE** if hits < 765, or any case loses ≥ 3 hits, or full-span < 166.
> 3. **DOSE_NULL** if median item count falls by < 1 item: the rule does not fire and there is nothing
>    to conclude.
> 4. No default change, no push.

The byte gate's `23,500` matches the *median* of the off arm (24,500), so it is read as a per-pack
median; the literal "sum over 240 packs" reading is unsatisfiable even for the off arm (5,833,342 B),
and the on arm's sum (4,956,180 B, −15.0 %) fails it under that reading too. Both readings therefore
reject the byte gate, and neither is needed for the verdict: **hits < 765 and two 4-hit losses decide
it on their own**.

## Result

| | off | on | Δ |
|---|---|---|---|
| hits (240 cases) | **770** | **764** | **−6** |
| assertions | 927 | 927 | 0 |
| T19 (19 cases) | 9 | 9 | **0** (0 gained, 0 lost) |
| other 221 | — | — | 2 gained, **2 lost** |
| delivered bytes: median | 24,500 | **24,315** | −185 (−0.75 %) |
| p10 / min / max | 23,874 / 19,175 / 24,576 | **7,702** / 1,708 / 24,576 | — |
| delivered bytes: total | 5,833,342 | 4,956,180 | −877,162 (−15.0 %) |
| delivered items: median | 40 | **34** | **−6** |
| p10 / min / max | 29 / 17 / 64 | **13** / **6** / 64 | — |
| delivered items: total | 9,756 | 7,835 | −1,921 |
| median item size | 612.5 B | 715.1 B | +102.6 B |
| items `< 128 B` delivered (slivers) | 2,522 (25.9 % of items) | 1,764 (22.5 %) | −758 |
| precision (gold bytes / delivered bytes, scorer-free) | 0.0277 | 0.0324 | +17 % |
| cases with `< 10` items | 0 | 15 | — |
| cases with `< 10 kB` | 0 | 31 | — |
| `items_cap_bound` (items == 64, bytes < cap) | 7 | 1 | −6 |
| packs over 24,576 B / over 64 items | 0 / 0 | 0 / 0 | — |
| packs differing (bytes or items) | — | **102 / 240** | — |
| wall / case: mean | 1.481 s | 1.455 s | −0.026 s |
| errors | 0 | 0 | — |

Off reproduces the frozen 24 KiB baseline exactly (770 hits / 927 assertions / median 24,500 B /
40 items), which is the arm's provenance check.

The rule fires far more often than "a few slivers at the tail": on 102/240 packs it changes the
delivered set and in 31 cases it cuts the pack below 10 kB. Median item size *rises* because what is
left is the non-redundant prefix.

## `compare()` block, verbatim (`arm-on/RESULTS.json`, baseline = `arm-off/RESULTS.json`)

```json
{
 "baseline": "/home/masis/.cache/zvec-grep/e17-early-stop-20261129/arm-off/RESULTS.json",
 "shared_cases": 240,
 "net_t19": 0,
 "t19_gains": 0,
 "t19_losses": 0,
 "gain_other": 2,
 "loss_other": 2,
 "total_net": -6,
 "packs_differing": 102
}
```

## Every hit loss and gain (imported scorer, per case)

| case | assertions | off hits | on hits | bytes off → on | items off → on | gold span off → on |
|---|---|---|---|---|---|---|
| `H1/HR16` | 4 | **4** | **0** | 24,547 → 2,745 | 48 → 11 | 1,247 → **0** of 1,247 |
| `H2/SR15` | 4 | **4** | **0** | 22,368 → 3,136 | 64 → 6 | 464 → **0** of 468 |
| `B64/csharp15` | 4 | 3 | 4 | 24,548 → 6,734 | 36 → 9 | 2,800 → 1,987 of 2,800 |
| `B64/csharp30` | 2 | 1 | 2 | 24,528 → 12,381 | 40 → 18 | 447 → 1,915 of 447 |

Both losses are **total**: the gold span of the file disappears from the pack, because the walk stopped
before reaching a later-ranked candidate of another file. `H2/SR15` was `items_cap_bound` in the off arm
(64 items, 22,368 B) — exactly the case the prereg expected the rule to help, and it loses all four
assertions. The two gains are the same mechanism in reverse: on those cases an early stop kept the pack
small, and nothing about the rule explains why the hits rose except that the gold bytes happened to be
in the retained prefix (the rule cannot create evidence).

## Scorer-free coverage (`profile-coverage.py` copied into the arm root and pointed at both arms)

| | off | on |
|---|---|---|
| cases with gold spans | 240 | 240 |
| gold files all present | 228 | 227 |
| span ≥ 1 byte | 211 | 209 |
| **full span** | **171** | **170** |
| median gold coverage % | 100.0 | 100.0 |
| precision (Σ gold bytes / Σ delivered bytes) | 0.0277 | 0.0324 |
| gaps by code | `{}` (none) | `{}` (none) |

Paired: full-span lost on `H1/HR16` and `H2/SC20`, gained on `B64/csharp30`; coverage fell on 4 cases
(`B64/csharp15`, `H1/HR16`, `H2/SR15`, `H2/SC20`) and rose on 1 (`B64/csharp30`).

## Ten largest byte drops (pack.json, `bytes` off → on)

| case | bytes | items | gold span covered |
|---|---|---|---|
| `H3/TC15` | 24,563 → 1,708 (−22,855) | 63 → 6 | 0 → 0 of 1,189 |
| `H2/SR11` | 24,557 → 1,816 (−22,741) | 57 → 8 | 668 → 668 of 953 |
| `H1/HR16` | 24,547 → 2,745 (−21,802) | 48 → 11 | 1,247 → **0** of 1,247 |
| `H2/SR24` | 24,053 → 2,502 (−21,551) | 49 → 8 | 0 → 0 of 277 |
| `B64/rust5` | 24,482 → 3,332 (−21,150) | 34 → 6 | 1,159 → 1,159 of 1,159 |
| `v31/H3C07` | 24,419 → 3,493 (−20,926) | 43 → 7 | 197 → 197 of 197 |
| `H1/HR11` | 24,415 → 4,174 (−20,241) | 44 → 10 | 357 → 357 of 357 |
| `H2/SR03` | 24,535 → 4,425 (−20,110) | 40 → 7 | 264 → 264 of 264 |
| `H2/SR05` | 23,874 → 4,272 (−19,602) | 47 → 10 | 404 → 404 of 404 |
| `H2/SR15` | 22,368 → 3,136 (−19,232) | 64 → 6 | 464 → **0** of 468 |

Most of the tail the rule removes is *redundant* (gold coverage unchanged on 6 of these 10 cases), so
the mechanism does what the hypothesis says locally. The verdict is about the price: ending the whole
ranked walk also ends the exploration that was still going to reach other files.

## Why the walk ends instead of skipping one file

The rule is preregistered as "stop admitting (end the walk)", and this arm measures exactly that: the
sliver run is usually a *stale file* whose windows are exhausted, not the end of the candidate list, so
the same stop that cuts dead bytes cuts every later-ranked file. `H1/HR16` (1,247 → 0 gold bytes) is the
clean example: 48 items in 20 files off, 11 items in 4 files on, and the gold file sits behind the run.

## What this does *not* show

- **Not** that the sliver tail is unavoidable. It shows that *one* stopping rule — global, order-preserving,
  three consecutive sub-128 B remainders — costs 6 hits while saving a median of 185 B. A per-file stop
  (skip the exhausted file, keep walking) is a different arm and is not measured here.
- **Not** the value of the 758 slivers that were removed: no answer-level or token-cost harness ran, so
  "dead tail bytes" is a claim about redundancy at the pack level (gold coverage held on most cases), not
  a measured cheapening of the downstream answer.
- **Not** a cost statement: wall mean moved 1.481 s → 1.455 s, inside one-run noise; nothing was
  re-indexed.
- **Not** a promotion decision: the flag is off by default and the code is **reverted** (see provenance).
- **Not** transferable to the product default path: both arms run the fragment profile
  (`FRAGMENT_FLOW`, `FRAGMENT_RELEVANCE`, `RANK_RRF_ONLY`, `BUDGET_SELECT` + TES/answerability/direct-file
  headers), so the finding is about this profile only.
- One run per arm, exposed cohorts, the 128 B / 3-consecutive constants are the preregistered dose, not
  tuned. No confidence interval is reported: the gate is a hard hit count, and the two decisive losses are
  deterministic pack differences, not sampling noise.

## Provenance

- Prereg: `~/.cache/zvec-grep/e17-early-stop-20261129/E17-PREREG.md`, sha256
  `20a843b073f4a8525a3a85aabdeeae62fa1dfb3e40ecee35e92edf4793a0567b` (unchanged).
- Patch: `e17-early-stop.patch` (337 lines, commit `bcfffbce`), sha256
  `65b64d5670ebae4b025b7cf1f789d7430a641163935f544764c606a0f88af62d`.
- Commits on `work/recover-rag-evidence-20261126`: **`bcfffbce`** (experiment) and, because the verdict
  is not POSITIVE, **`c7884d4b`** (`git revert --no-edit`, no push, no tag, no default change). Base HEAD
  `f5a895f3`.
- Binary used by both arms: `757d292aa6464fe03a670cce6d9864e037a9b50383184153128758dd2146e127`
  (`~/.cache/zvec-grep/rust-target-recovered-20261105/release/zg`, recorded in both `RESULTS.json`),
  `strings | grep -c ZVEC_RAG_EARLY_STOP` = 1. Built once with
  `cargo build --release -p zg` (1m18s) at HEAD `f5a895f3` plus the E17 patch,
  `ORT_DYLIB_PATH` = `LD_LIBRARY_PATH` = `~/.cache/zvec-grep/rag-answerability-20261128/port/lib`.
  One whitespace difference between the built tree and the committed patch: `rustfmt` wrapped the
  `select_with_facet_source` call to `baseline_select` across lines after the build; no semantic change.
- Arm outputs: `~/.cache/zvec-grep/e17-early-stop-20261129/{arm-off,arm-on}` (240 packs +
  `RESULTS.json` each), `profile-coverage.py` (adapted copy of
  `profile-baseline-20261129/profile-coverage.py`, no answer scorer).

## Tests (experiment content, before the revert)

Run on the experiment tree as built and measured (the later `rustfmt` wrap of one call is the only
difference from committed `bcfffbce`).

`cargo test -p zg-engine --lib`: **885 passed, 2 failed, 28 ignored**. Both failures reproduce on the
reverted tree and are environmental:

- `config::tests::updates_preserve_other_settings_and_do_not_erase_model_fields` — the documented
  `~/.zvec-grep` symlink/TMPDIR flake; passes with `TMPDIR=/tmp`.
- `models::backends::transformers::native_runtime::tests::sessions_can_reload_and_process_exits_cleanly`
  — `ORT_DYLIB_PATH` must name the `.so`, not its directory ("dlopen failed"); unrelated to selection
  and fails identically after the revert.

Five new E17 tests, all passing: `early_stop_is_a_strict_switch_off_by_default` (strict parse),
`early_stop_off_keeps_the_sliver_tail` (flag off admits `base, s1, s2, s3, big` — the pre-rule set),
`early_stop_ends_the_walk_on_the_third_consecutive_sliver` (`base, s1, s2`; the third sliver is not
admitted), `one_sliver_does_not_stop_the_walk` (`base, s1, big`), and
`a_large_remainder_between_slivers_resets_the_count` (`base, s1, s2, big, s3, s4`, with the 256 B item
admitted after two slivers). `rustfmt --check` clean on both touched files.
