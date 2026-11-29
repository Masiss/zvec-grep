# E14 — overlap-aware admission inside a file (RECEIPT)

Run 2026-11-29. Prereg frozen before the code: `E14-PREREG.md`, sha256
`91f7eda73733edc292a719da5d3e4f3051c2e30ee0af2cd4a7543739807c2b40` (text not edited).

Flag `ZVEC_RAG_WINDOW_COVERAGE` (strict boolean, default off) implemented in the fragment fit loop
(`fragment_recovery::baseline_select`, where `accept_with_caps` decides), inside `SelectionPolicy`.
Environment otherwise frozen: `PREFLIGHT-v3.1` base + TES + answerability + `DIRECT_FILE_HEADERS=1`,
`--limit 50 --mode direct --refresh off`, 24,576 B / 64 items, 240 cases, 0 errors per arm.

## Verdict

**NEGATIVE** — the prereg's own falsifier fires.

| gate | requirement | measured | |
|---|---|---|---|
| 1 POSITIVE | `net(19) ≥ +5` | **0** | ✘ |
| 1 POSITIVE | `loss(other 221) ≤ 3` | 1 | ✔ |
| 1 POSITIVE | `gains ≥ losses` | 0 vs 1 | ✘ |
| 1 POSITIVE | `total ≥ 0` | **−4** | ✘ |
| 4 DOSE_NULL | deferrals in `< 60` requests | **234 / 240** | not null |
| 5 ARM_INVALID | median bytes `< 99 %` of off | 24,480 / 24,500 = **99.92 %** | not invalid |
| 6 NEGATIVE | `net(19) ≤ 0` or `gains < losses` or `total < 0` | all three | **NEGATIVE** |

Verbatim prereg rules that decided it: rule 5 (`net(19) ≤ 0` … `total < 0`) and rule 6
(`NEGATIVE if net(19) ≤ 0 or gains < losses or total < 0, with the CI and MDE reported`).

Gate 2 (`NODRIFT_OK`) and gate 3 (L2 partition `≥ 124`) were **not run**: gate 1 failed, and the
prereg makes them conditional on it. The 20-case reserve stays closed.

## Result

| | off | on | Δ |
|---|---|---|---|
| hits (240 cases) | **770** | **766** | **−4** |
| assertions | 927 | 927 | 0 |
| T19 (19 cases) | 9 | 9 | **0** (0 gained, 0 lost) |
| other 221 | — | — | 0 gained, **1 lost** (`v31/H3R10` 5 → 1) |
| median delivered bytes | 24,500 | 24,480 | −20 (−0.08 %) |
| median items | 40 | 38 | −2 |
| distinct files / pack (median) | 19 | 19 | 0 |
| cases over 24,576 B / over 64 items | 0 / 0 | 0 / 0 | — |
| packs differing (bytes or items) | — | 140 / 240 | — |
| errors | 0 | 0 | — |

The off arm is the frozen 24 KiB baseline, reproduced exactly (770 hits / 927 assertions).

## Statistics (ledger rule 6)

Per-case paired difference over 240 cases: mean **−0.0167**, 95 % bootstrap CI **[-0.05, 0.00]**
(20,000 resamples, seed 20261129; the interval touches 0 from below), `σ_diff = 0.258` ⇒
**MDE = 43.4·σ ≈ 11.2 hits**. The observed −4 is well inside the arm's own MDE, so the *total* is
statistically indistinguishable from zero; the **T19 criterion is decisive on its own** (0 vs the
required +5) and does not depend on the MDE.

## Deferral instrumentation (the dose is real)

One extra unscored pass over the same 240 cases with the same binary and the same environment
(`dose.py`, records only the `--trace` `selection:` counters; `dose-on/DOSE.json`, sha256
`90f45afe…`):

| | |
|---|---|
| cases with ≥ 1 deferral | **234 / 240 (97.5 %)** |
| deferrals, total | 2,409 |
| deferrals per case: median / max | 9 / 49 |
| admitted after deferral | 78 candidates (3.2 %) |
| deferred, not admitted | 2,331 candidates (96.8 %) |
| `items_cap_bound` cases in this pass | 3 |

Distribution (deferrals per case → cases): 0→6, 1→7, 2→5, 3→13, 4→12, 5→20, 6→17, 7→14, 8→17, 9→10,
10→18, 11→21, 12→21, 13→10, 14→9, 15→5, 16→7, 17→8, 18→1, 19→3, 20→2, 21→1, 22→2, 23→1, 25→2,
26→2, 27→1, 29→1, 37→1, 44→1, 46→1, 49→1.

So the rule acted broadly: on 97.5 % of requests it moved overlapping windows out of the ranked walk,
and on 96.8 % of the deferrals the budget was already full when the backfill ran — i.e. the rule
**replaced** windows rather than growing the pack (median bytes −20 B, items −2, nothing over cap).

## Falsifier interpretation

The prereg's falsifier of the hypothesis is: `net(19) ≤ 0` **with a deferral rate above 25 %** — "the
overlapping windows are not what the budget is being spent on, and window choice is not reachable by
re-arranging admission inside the file". That is exactly this arm: a 97.5 % dose, 0 T19 movement, one
4-hit loss, median bytes flat. Because admission already clips each candidate against the delivered
set (`clip_fragment_overlap` removes the overlapping bytes before the caps are applied), a window that
is ≥ 80 % covered costs at most its 20 % tail: deferring it frees ~nothing and the freed bytes go to
another *covered* window rather than to the missing span. That also explains the direction of the one
loss (`v31/H3R10` 5 → 1): the off pack already had the gold bytes in the tail pieces.

## Provenance (read this before reusing the numbers)

- Patch: `e14-window-coverage.patch`, 993 lines, sha256
  `46d7149a04c0ae7cbe10068f680be72ec10e887903f1b4a3870f9975bd298c48`.
- Commits on `work/recover-rag-evidence-20261126`: **`dd4c40df`** (experiment) and, because the verdict
  is not POSITIVE, **`f5a895f3`** (`git revert --no-edit` of `dd4c40df`, same minute). Base HEAD
  `46870624`. No push, no tag, no default change.
- Binary used by the arms: `84ae17d3c4c4ebf6da696bf355d3a28f532ac2b7a6b4db5ac1022b6885ab7ad1`
  (recorded in both `RESULTS.json`), `strings | grep -c ZVEC_RAG_WINDOW_COVERAGE` = 1.
  **Caveat:** an incidental rebuild landed 4 minutes into the arm run, so the first ~110 cases of each
  arm executed build `81888bf9831c216e8634ad674db43c89f680b69554dfd31a164a97a8e189ae78` instead. Between
  the two builds the only source differences were `#[cfg(test)]` code and an additive
  `#[derive(Debug)]`; `crates/zg/build.rs` also stamps `buildTimestamp` (no `SOURCE_DATE_EPOCH`), which
  alone changes the `sha256`. The off arm reproduced the frozen baseline exactly (770 / 927), which is
  the consistency check available for the mixed stamp.
- Arm outputs: `~/.cache/zvec-grep/e14-window-coverage-20261129/{arm-off,arm-on}` (packs + `RESULTS.json`),
  gate arithmetic `ANALYSIS.json`, dose `dose-on/DOSE.json`, `dose.py`, `analyse.py`.
  `arm-off2` / `arm-on2` are incomplete redundant re-runs, killed; do not read them.

## What is NOT computed

- **Span-coverage change for the delivered files** (prereg's mandatory instrumentation): needs the gold
  spans and is only computable offline by the loss analysis; not derived here, so the c1/c0 class delta
  (the quantity the hypothesis is really about) is unmeasured.
- `NODRIFT_OK` and the L2 gate partition: not run (gate 1 failed; prereg makes them conditional).
- Wall/CPU cost per case: not captured (the arms ran concurrently with the counter pass).
- Per-case pack diff beyond the (bytes, items) comparison: 140/240 is a lower bound on the changed
  surface.

## Tests (before the revert)

`cargo test --release -p zg-engine --lib`: 888 passed, 1 failed
(`config::tests::config_permissions_are_private_on_creation_and_preserved_on_update`), 28 ignored;
`-p zg-cli --lib`: 183 passed. The engine failure is the documented pre-existing `config::tests`
environment flake: the same suite on the reverted (pristine `46870624`) tree fails one *other*
`config::tests` test, and the failing test passes in isolation. The seven new E14 tests
(`window_coverage_*` in `fragment_recovery`/`selection`) all pass: flag-off inert, deferral for an
uncovered lower-ranked region, backfill, the exact 80 % boundary, no growth past the budget, counters
on the selector outcome.
