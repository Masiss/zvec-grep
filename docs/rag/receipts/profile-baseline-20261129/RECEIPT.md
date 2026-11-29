# Selection-profile baseline — how far is the product default from the measured flag profile? (RECEIPT)

Run 2026-11-29, **measurement only**. No product code changed, no experiment flag added, no hypothesis
tested, no default changed, nothing pushed. Binary `67e290f8a0e50c924ac3398f4d95aba192d8fa45be2e08f315ba98440e19d0c6`
on `work/recover-rag-evidence-20261126` @ **`f5a895f3`**.

## What was measured

Every frozen RAG number in this programme (770 assertion hits / 927 assertions over 240 cases) was produced
with the `PREFLIGHT-v3.1` + arm overlay environment:

```
ZVEC_GREP_DEVICE=cpu
ZVEC_RAG_FRAGMENT_FLOW=1  ZVEC_RAG_FRAGMENT_RELEVANCE=1  ZVEC_RAG_RANK_RRF_ONLY=1
ZVEC_RAG_FRAGMENT_SELECT_RANK_ONLY=1  ZVEC_RAG_BUDGET_SELECT=1
ZVEC_RAG_BYTE_BUDGET=24576  ZVEC_RAG_ITEM_BUDGET=64
+ ARM_ENV: ZVEC_RAG_TARGETED_EVIDENCE=1 ZVEC_RAG_ANSWERABILITY_RESERVE=1 ZVEC_RAG_DIRECT_FILE_HEADERS=1
```

`selection.rs::SelectionPolicy::from_lookup` resolves the mode from those switches and with **none** of them
set returns `SelectionMode::Legacy`. The product default path was therefore never measured. This run measures
it with the same binary, corpora, cases and `--limit 50`:

| arm | environment | resolved mode (240/240 packs, from `--trace`) |
|---|---|---|
| `arm-fragment` | `PREFLIGHT-v3.1` + `ARM_ENV` (unchanged frozen profile) | `fragment` |
| `arm-default` | the same merged environment with every `ZVEC_RAG_*` key removed | `legacy` |

Both arms report the same resolved caps in the footer (`budget=24576B/64i`), i.e. the delivered-size policy
is identical in code; only the selector family and the candidate pool differ.

`arm-fragment` reproduced the frozen total **exactly**: 770 hits / 927 assertions, 0 errors, bytes median
24,500, `items_cap_bound` 7/240 — same as the stored E10/E11/E9b/E12 off arms. The harness is therefore not
at fault and the two arms are comparable.

## Harness option (script only, uncommitted)

`rust/scripts/rag-arm.py` gained `--strip-env PREFIX` (repeatable). It is applied **after** `base_env`,
`ARM_ENV` and `--extra-env` are merged and **before** the case loop, so `run_case` still adds its own
mandatory variables (`ZVEC_RAG_EVIDENCE_PACK_FILE`, `ZVEC_GREP_HOME`, `ORT_DYLIB_PATH`, …). The inherited
`os.environ` is stripped by the same prefixes because `run_case` starts from `dict(os.environ)`; without that,
an ambient `ZVEC_RAG_*` would silently re-enter the arm. `RESULTS.json` records `stripped_env_prefixes` and
`stripped_env_keys`. With no `--strip-env`, nothing runs and the default path is unchanged.

`git diff --stat` in the worktree (the receipt is committed from the main worktree, this script is **not**):

```
 rust/scripts/rag-arm.py | 19 ++++++++++++++++++-
 1 file changed, 18 insertions(+), 1 deletion(-)
```

Order proof — one real case (`H1/HR01`, real `zg`, wrapper dumps its exec-time environment then execs the
binary; the harness itself drives it with `load_cases` narrowed to that case):

```
stripped_env_prefixes ["ZVEC_RAG_"]
stripped_env_keys ZVEC_RAG_ANSWERABILITY_RESERVE ZVEC_RAG_BUDGET_SELECT ZVEC_RAG_BYTE_BUDGET
                  ZVEC_RAG_DIRECT_FILE_HEADERS ZVEC_RAG_FRAGMENT_FLOW ZVEC_RAG_FRAGMENT_RELEVANCE
                  ZVEC_RAG_FRAGMENT_SELECT_RANK_ONLY ZVEC_RAG_ITEM_BUDGET ZVEC_RAG_RANK_RRF_ONLY
                  ZVEC_RAG_TARGETED_EVIDENCE
exec env        LD_LIBRARY_PATH ORT_DYLIB_PATH ZVEC_GREP_DEVICE ZVEC_GREP_HOME ZVEC_GREP_MODEL_CACHE
                ZVEC_GREP_OBSERVABILITY ZVEC_GREP_OBSERVABILITY_CAPTURE ZVEC_GREP_OBSERVABILITY_HOME
                ZVEC_GREP_OBSERVABILITY_MODE ZVEC_PI_OBSERVABILITY ZVEC_RAG_EVIDENCE_PACK_FILE
checks          no_ZVEC_RAG_except_pack_file true · pack_file_points_at_case true · ZVEC_GREP_home_kept true
                ZVEC_GREP_MODEL_CACHE_kept true · ZVEC_GREP_OBSERVABILITY_kept true · ZVEC_GREP_DEVICE_kept true
                ORT_DYLIB_PATH_kept true · LD_LIBRARY_PATH_kept true · pack_written true
result          errors 0, selection mode "legacy", 24501 B / 36 items / 4 hits
```

So the pack file survives the strip (it is not a selection switch), every `ZVEC_GREP_*`/ORT/LD variable is
intact, and the case produced a scored pack. (`HR01` happens to be hit-neutral: 4 hits at 24,155 B / 34
items / 15 files under the flag profile vs 4 hits at 24,501 B / 36 items / 25 files by default — the profile
distance is not only in hits.)

Build: `cargo build --release -p zg`, 1m28s, `ORT_DYLIB_PATH` =
`LD_LIBRARY_PATH` = `/home/masis/.cache/zvec-grep/rag-answerability-20261128/port/lib`; one build, both arms.

## Arm summaries

| | `arm-fragment` | `arm-default` | Δ |
|---|---|---|---|
| hits (240 cases) | **770** | **645** | **−125 (−13.5 %)** |
| assertions | 927 | 927 | 0 |
| delivered bytes: median | 24,500 | 24,531.5 | +31.5 |
| p90 / min / max | 24,572.1 / 19,175 / 24,576 | 24,569.1 / 12,523 / 24,576 | — |
| packs over 24,576 B | **0** | **0** | — |
| delivered items: median | 40 | 34 | −6 |
| p90 / min / max | 54.1 / 17 / 64 | 48 / 18 / 50 | — |
| packs over 64 items | **0** | **0** | — |
| `items_cap_bound` (items == 64, bytes < cap) | **7** | **0** | −7 |
| distinct files / pack: median | 19 | 28 | +9 (p90 33 → 42) |
| median item size | 382.5 B | 422 B | +39.5 |
| max windows in one file: median / p90 / max | 8 / 14 / 43 | 3 / 5 / 11 | — |
| items delivered in total (240 packs) | 9,756 | 8,437 | −1,319 |
| candidate pool (`selection: candidates`) | 305 / 380 / 788 (min/med/max) | 50 in 240/240 | — |
| wall / case: median / mean | 1.183 s / 1.383 s | 0.710 s / 0.742 s | −40 % |
| total wall (240 cases) | 331.8 s | 178.1 s | −153.7 s |
| errors | 0 | 0 | — |

## `compare()` block, verbatim (`compare.json`, baseline = `arm-fragment/RESULTS.json`)

```json
{
 "baseline": "/home/masis/.cache/zvec-grep/profile-baseline-20261129/arm-fragment/RESULTS.json",
 "shared_cases": 240,
 "net_t19": -3,
 "t19_gains": 3,
 "t19_losses": 3,
 "gain_other": 1,
 "loss_other": 36,
 "total_net": -125,
 "packs_differing": 240,
 "gains": [
  {
   "key": [
    "B64",
    "rust2"
   ],
   "off": 2,
   "on": 3
  }
 ],
 "losses": [
  {
   "key": [
    "B64",
    "csharp10"
   ],
   "off": 2,
   "on": 1
  },
  {
   "key": [
    "B64",
    "csharp7"
   ],
   "off": 4,
   "on": 3
  },
  {
   "key": [
    "B64",
    "rust3"
   ],
   "off": 4,
   "on": 2
  },
  {
   "key": [
    "B64",
    "rust5"
   ],
   "off": 4,
   "on": 2
  },
  {
   "key": [
    "B64",
    "rust9"
   ],
   "off": 2,
   "on": 0
  },
  {
   "key": [
    "H1",
    "HC18"
   ],
   "off": 4,
   "on": 0
  },
  {
   "key": [
    "H1",
    "HC21"
   ],
   "off": 4,
   "on": 0
  },
  {
   "key": [
    "H1",
    "HC23"
   ],
   "off": 4,
   "on": 0
  },
  {
   "key": [
    "H1",
    "HR02"
   ],
   "off": 4,
   "on": 0
  },
  {
   "key": [
    "H1",
    "HR05"
   ],
   "off": 4,
   "on": 0
  },
  {
   "key": [
    "H2",
    "SC19"
   ],
   "off": 4,
   "on": 0
  },
  {
   "key": [
    "H2",
    "SC22"
   ],
   "off": 4,
   "on": 0
  },
  {
   "key": [
    "H2",
    "SR02"
   ],
   "off": 4,
   "on": 0
  },
  {
   "key": [
    "H2",
    "SR10"
   ],
   "off": 4,
   "on": 0
  },
  {
   "key": [
    "H2",
    "SR15"
   ],
   "off": 4,
   "on": 0
  },
  {
   "key": [
    "H2",
    "SR18"
   ],
   "off": 4,
   "on": 0
  },
  {
   "key": [
    "H2",
    "SR19"
   ],
   "off": 4,
   "on": 0
  },
  {
   "key": [
    "H3",
    "TC19"
   ],
   "off": 4,
   "on": 0
  },
  {
   "key": [
    "H3",
    "TC20"
   ],
   "off": 4,
   "on": 0
  },
  {
   "key": [
    "H3",
    "TR02"
   ],
   "off": 4,
   "on": 0
  },
  {
   "key": [
    "H3",
    "TR04"
   ],
   "off": 4,
   "on": 0
  },
  {
   "key": [
    "H3",
    "TR07"
   ],
   "off": 4,
   "on": 0
  },
  {
   "key": [
    "H3",
    "TR18"
   ],
   "off": 4,
   "on": 0
  },
  {
   "key": [
    "H3",
    "TR19"
   ],
   "off": 4,
   "on": 0
  },
  {
   "key": [
    "H3",
    "TR22"
   ],
   "off": 4,
   "on": 0
  },
  {
   "key": [
    "v31",
    "H3C08"
   ],
   "off": 7,
   "on": 4
  },
  {
   "key": [
    "v31",
    "H3C09"
   ],
   "off": 5,
   "on": 0
  },
  {
   "key": [
    "v31",
    "H3C11"
   ],
   "off": 4,
   "on": 3
  },
  {
   "key": [
    "v31",
    "H3C12"
   ],
   "off": 6,
   "on": 0
  },
  {
   "key": [
    "v31",
    "H3C13"
   ],
   "off": 5,
   "on": 2
  },
  {
   "key": [
    "v31",
    "H3C14"
   ],
   "off": 4,
   "on": 1
  },
  {
   "key": [
    "v31",
    "H3C16"
   ],
   "off": 6,
   "on": 4
  },
  {
   "key": [
    "v31",
    "H3R08"
   ],
   "off": 3,
   "on": 1
  },
  {
   "key": [
    "v31",
    "H3R10"
   ],
   "off": 5,
   "on": 0
  },
  {
   "key": [
    "v31",
    "H3R13"
   ],
   "off": 6,
   "on": 3
  },
  {
   "key": [
    "v31",
    "H3R16"
   ],
   "off": 2,
   "on": 0
  }
 ]
}
```

`packs_differing = 240/240` at byte level: **no case** is delivered identically by the two profiles.

## Per-cohort hits

| cohort | cases | `arm-fragment` | `arm-default` | Δ | Δ % |
|---|---|---|---|---|---|
| B64 | 64 | 149 / 192 | 147 / 192 | **−2** | −1.3 % |
| H1 | 48 | 160 / 192 | 136 / 192 | **−24** | −15.0 % |
| H2 | 48 | 161 / 192 | 129 / 192 | **−32** | −19.9 % |
| H3 | 48 | 164 / 192 | 132 / 192 | **−32** | −19.5 % |
| v31 | 32 | 136 / 159 | 101 / 159 | **−35** | −25.7 % |
| total | 240 | 770 / 927 | 645 / 927 | **−125** | −13.5 % |

T19 block: 9 → 6, `net_t19 = −3`, 3 gains / 3 losses. Moves: `B64/rust14 0→2`,
`B64/rust22 0→2`, `B64/rust25 0→2`, `B64/rust31 1→0`, `H1/HC22 4→0`, `H2/SC24 4→0`. The blind/compiled
cohort is the one that *improves* slightly; every natural-language cohort loses.

## Ten largest per-case changes

| case | frag hits | default hits | Δ | gold file still delivered | bytes frag→default | items frag→default | files frag→default |
|---|---|---|---|---|---|---|---|
| `v31/H3C12` | 6 | 0 | **−6** | yes | 24,312 → 24,410 | 26 → 37 | 11 → 32 |
| `v31/H3C09` | 5 | 0 | **−5** | yes | 24,492 → 24,434 | 33 → 28 | 12 → 22 |
| `v31/H3R10` | 5 | 0 | **−5** | yes | 24,354 → 24,534 | 38 → 32 | 13 → 26 |
| `H1/HC18` | 4 | 0 | **−4** | yes | 24,191 → 24,521 | 27 → 34 | 21 → 32 |
| `H1/HC21` | 4 | 0 | **−4** | yes | 24,529 → 24,491 | 25 → 34 | 16 → 34 |
| `H1/HC22` | 4 | 0 | **−4** | **no** | 24,220 → 24,483 | 34 → 29 | 25 → 28 |
| `H1/HC23` | 4 | 0 | **−4** | yes | 24,539 → 24,550 | 33 → 31 | 24 → 30 |
| `H1/HR02` | 4 | 0 | **−4** | yes | 24,568 → 24,521 | 39 → 29 | 18 → 24 |
| `H1/HR05` | 4 | 0 | **−4** | yes | 24,510 → 17,856 | 48 → 50 | 21 → 33 |
| `H2/SC19` | 4 | 0 | **−4** | yes | 23,614 → 24,182 | 43 → 42 | 37 → 42 |

Shape of the loss (delivered-surface counts, no attribution claimed): 39 cases worse (28 of them down to
**0** hits), 4 better, 197 unchanged. Of the 39, the gold file is still in the pack in **36** (and in **25 of
the 28** zeroed ones), and 8 cases lose the gold file entirely while 6 gain it. So this is again the
window-level problem — *which span of the right file* is delivered — not a coverage collapse, the same
signature the E12 losses showed at 4 cases, here at 39.

Two surface facts accompany it: the default selector delivers **fewer, larger items across more files**
(median 34 items / 28 files / 422 B per item, max 3 windows per file) where the fragment profile delivers
**more, smaller items concentrated in fewer files** (median 40 items / 19 files / 382.5 B, median 8 windows in
the busiest file) — and the legacy path only ever sees the `--limit 50` rank prefix (50 candidates in
240/240 cases) while the fragment profile works from a 305–788 candidate pool. **These two differences are
measured together, not separated**: this receipt states the distance between profiles, it does not attribute
the 125 hits to either cause.

Dispersion (ledger rule 6, computed from the two `RESULTS.json` files, no extra run): per-case paired
difference mean **−0.521**, `σ_diff = 1.372`, 95 % bootstrap CI **[−0.696, −0.354]** (10,000 resamples,
excludes 0) ⇒ MDE ≈ 60 hits over 240 cases, so the observed −125 is about **2× its own MDE**.

## Invariant check: is ≤ 24 KiB / ≤ 64 items held by the default path?

By measurement on these 240 cases, **yes**, with a caveat that matters for the contract:

- over 24,576 B: **0/240**; over 64 items: **0/240**; max bytes is exactly **24,576** in both arms.
- The default path holds the cap because `legacy_baseline_select` *skips* an item that does not fit
  (`if used + cost > byte_budget { continue; }`) while filling to the item cap — the same skip-not-stop
  semantics the fix lane (FIX-3) applied to `BudgetCursor`. It therefore cannot overshoot; it can
  **under-fill**: the smallest default pack is 12,523 B (the fragment arm's minimum is 19,175 B), 11/240
  default packs are under 23,000 B and 4/240 under 20,000 B. The 24 KiB is treated as a ceiling, not a
  target.
- The item cap is never the binding constraint in the default path (max 50 < 64, `items_cap_bound` 0/240);
  it binds in 7/240 flag-profile requests.

So the delivered-size contract is intact on the default path, but the "fill the budget with evidence" intent
behind the flag profile is not: the default path spends the byte budget on a wider, shallower selection.

## What this changes

**The frozen 240-case result describes the flag profile, not the product.** With the same binary, cases,
corpora and `--limit 50`, the product's default path scores **645/927 against the recorded 770/927 (−125,
−13.5 %)**, differs on **240/240 packs**, and moves the T19 wrong-file set from 9 to 6. Every published
number for this system (770, 800 at depth 200, the E10/E11/E9b/E12 arms, the L2 holdout partitions) is a
measurement of `FRAGMENT_*`/`BUDGET_SELECT`/`TES`-configured behaviour; none of them is a measurement of
what a user gets with no environment set. Two consequences follow directly:

1. **Baselines are only length-comparable inside the flag profile.** An arm-to-arm delta (E10 +4, E11 −242,
   E12 +15, …) is a statement about the instrumented pipeline. Nothing in the programme establishes that a
   win there transfers to the default path — and the one comparison that exists now shows the default path
   starts 125 hits lower, so a 13 %-of-total gap sits unmeasured underneath every conclusion the ledger has
   drawn about the product.
2. **"The 24 KiB / 64-item contract holds" is now measured, not assumed** — for the default path it holds
   trivially (0 over-cap, max exactly 24,576) but by under-filling rather than by filling (min pack
   12,523 B); the flag profile holds it by construction (0 over-cap, 7 item-cap-bound). Any future claim that
   a delivery change "keeps the contract" has to say which of the two profiles it keeps it for.

Nothing here authorises a default change: the gap is a measurement, and choosing whether the default path
should use the fragment profile is a product decision (CPU per request −40 % on the default side of the
ledger, and the quality difference is not decomposed).

## Not computed (stated, not estimated)

- **Precision against gold bytes** (delivered bytes that are gold vs delivered total) — the scorer reports
  assertion hits, not precision; not computed here.
- **CPU share of embedding** in the wall-time difference (1.183 → 0.710 s/case). The two profiles also differ
  in candidate pool (380 vs 50 median), so the wall delta cannot be attributed to the selector alone. Only
  wall/case from the harness is recorded; no `perf`/RSS capture was taken.
- **Statistical dispersion** — computed for the total only (mean, `σ_diff`, bootstrap CI, MDE; see above),
  not per cohort. T19's 9 → 6 with 3/3 moves is 6 cases of change on 19 and is not read as an effect here.
- **Whether the 125 hits are recoverable** inside the default path (rank-prefix depth, window granularity,
  per-file cap) — the two candidate explanations were deliberately not separated.
- No reindex, no model change, no default change, no push.

## Files

`RECEIPT.md` · `compare.json` (harness `compare()` output, verbatim above) · `changes.json` (per-case
fragment→default deltas) · `arm-fragment/{RESULTS.json,*-*/pack.json,arm-fragment.log}` ·
`arm-default/{RESULTS.json,*-*/pack.json,arm-default.log}` · `proof/{prove-strip-env.py,env-at-exec.txt,one-case/}`
— all under `/home/masis/.cache/zvec-grep/profile-baseline-20261129/` (22 MB, cache only; the 480 packs are
not copied into the repository).

Harness change: `rust/scripts/rag-arm.py` `--strip-env`, **uncommitted** in
`/home/masis/src/zvec-grep-rust-rag-20261126` (18 insertions, 1 deletion); this receipt is committed alone.
