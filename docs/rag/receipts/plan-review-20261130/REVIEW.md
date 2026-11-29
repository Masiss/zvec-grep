# Plan 20 — adversarial review, before execution

2026-11-30. Read-only: no code, no arms, no edits to the plan. Plan reviewed at sha256 `046cd1df4204a553d8f3628d6acbcc23bcccb334535e996ef336497cd35a5240`; `checks.jsonl` `6df85d95…`. `python3 rust/scripts/verify.py` → **14 pass / 1 fail** (`writer.emulation.control`, the deliberate one). Artifacts re-read: `layer0.json`, `RECEIPT.md`, `fate-classes.json`, `FATE.md`, `P5-RESULT.md`, the graded JSONL (720 rows), the drop-one `RESULTS.json` set, `e7`/`e10`/`e12`/`e17`/`e21` receipts, the 5 benchmark files, and `fragment_recovery.rs`/`selection.rs`.

**Verdict: APPROVE-WITH-CHANGES** — the diagnosis and the layer order are right and the three retractions are correctly excluded, but L2/h1, the step everything else waits on, cannot be executed as written (D1–D3). Ship the minimum change set first; the rest of the plan can stand.

## Defects

1. **blocker — the h1 falsifier sits inside its own bound.** §5: "if the oracle-through-engine reaches **≥ 270 spans**, the ≤34 estimate is wrong". 240 + 34 = **274**, so 270–274 is precisely what a bound-confirming run produces; the plan would read its own success as refutation and jump to h2. *Fix:* falsify only on `oracle − 240 > 34`; pre-declare 258–274 as "consistent with the bound".
2. **blocker — "16 in-ceiling" is not "ranked inside the prefix but not delivered".** In `fate-classes.json` the 16 have 15 627 B of span and only **4 934 B lost** (coverage 68,4 %); **12 of 16 are missing ≤ 26 B each** (58 B in total). `FATE.md`'s own d50 table labels the same spans differently — `delivered-partial` 23 + `refused-in-ceiling` **2 spans / 3 736 B** — and that table and the addendum both sum to 301 spans / 30 391 B, i.e. two classifications of one loss. Also, selection is a greedy utility walk (`baseline_select`, `swap_remove` + `max_by(utility)`), not a prefix, and the fate script's "ceiling" is merely `max(delivered rank)`. *Consequence:* the residue is **17 near-miss spans missing 84 B + 17 material spans missing 17 089 B** (8,0 % of 212 667 B gold); an oracle scored in spans will collect 240 + 17 = **257 spans for 84 bytes** and look like a win. *Fix:* report lost gold **bytes** and the near-miss histogram; decide h1 in bytes, with the span count as a diagnostic only.
3. **blocker — h1 as specified cannot be built, and the obvious build is a no-op.** "Puts gold-bearing candidates first and changes nothing else": (a) re-ordering the candidate vector does **nothing** — `baseline_select` re-picks by utility every iteration, so only exact ties move; a sort-based implementation yields 240 again and reads as "no headroom". (b) The frozen 770 profile runs with the ARM_ENV trio, so `fragment_recovery::select` takes the `targeted_evidence || answerability_reserve` branch and the final pack is `accept_actions(answerability ++ TES ++ baseline)`; an override inside `baseline` is re-ordered behind the reserves and must be injected as *actions* to survive. (c) There is no way to key gold: the engine sees only the query, and **4 question strings are duplicated** across the 240 cases; 2 pairs name a different file (`H2/SR10` env/mod.rs vs `H2/SR14` engine/custom.rs; `H1/HR15` vs `H2/SR09`) and 2 a different span of the same file (`H1/HR04` 3917–4125 vs `H3/TR02` 4558–4758). (d) Under `LOOP-PROTOCOL.md` §2 it is not a prereg: no artifact/sha, no unit+n, no cost ceiling, no dose check. *Fix:* prereg naming injection point, keying by (cohort, case_id), expected band, dose check.
4. **major — "add-one (already running)" does not exist.** `~/.cache/zvec-grep/flag-ablation-20261129/driver5.log` (00:55) records `CONTROL FAILED add-none=… — arms not run` although add-none measured **672 = expect**; `driver6.log` (01:06) restarts and stops at the legacy-645 control; no `add-flow`/`add-relevance`/`add-both`/`add-all` directory exists and nothing is running. §6 step 2 and L5 depend on it. *Fix:* repair the `tail -1` control read in `run-add-one.sh`, re-run (≈ 5 arms × 4 min).
5. **major — §4's headroom ("+156 hits … +19 cases") is an emulation.** O1 = `oracle.py`, the in-memory packer that `checks.jsonl:oracle.908.provenance` annotates "optimistic IN-MEMORY packer … **NOT the engine writer**". §3 retracts the +65 for exactly this class of error, then §4 quotes an emulated ceiling as the target. *Fix:* label it "emulated upper bound; replace with h1's in-engine number before it justifies h2/L3".
6. **major — "+19 … conversion 0,36" is unpaired.** 207/216 vs 188/218 are different denominators. On the 216 shared gradable cases the graded rows give **186 → 207 = +21**, and conversion **21/53 = 0,40**, not 0,36. (Also: 0,36 and 0,52 are per *all-hit case*, not per hit — 19/156 = 0,12 — so the sentence "assertions move +156 hits; conversion 0,36" invites a wrong multiplication.)
7. **major — "L2 ≥ 124" is a non-inferiority test, not a transfer test.** L2 is 124/132, so the gate tolerates −8 hits and passes a candidate that gains nothing. E12 is the proof: +30 exposed, L2 124 → 124, correctly called non-transferable — yet under this rule it would **pass**. *Fix:* require L2 ≥ 124 **and** a stated minimum L2 gain for any layer claiming a selection gain (or score the exposed gain only through its L2 effect).
8. **major — L3's precision premise is a non-finding, and the arm that tested it is missing from §2.6.** 2,77 % = 674 B gold/case ÷ 24 306 B delivered; because the pack fills to ~24,5 KiB, precision is 1/bytes by construction. E17 proves it: precision 2,77 → 3,24 % came with **−15,0 % total bytes and −6 hits**, not with better displacement. And E10 — per-file cap, byte-neutral reallocation, i.e. L3's own mechanism — measured **−242 hits, 75 cases down** and is *not* in the "seven failed" list. *Fix:* delete the precision motivation; cite E10 as the prior negative for L3(a)/(c).
9. **minor — provenance labels wrong on four numbers.** `27→5 / 18→28 / 16→9` cited "(same files)": the layer-0 RECEIPT contains only d50; d200 is in `FATE.md`'s addendum + the JSON. `L2 124 (E12)`: E12's RECEIPT says "**L2 gate partition: not yet run**"; the number lives in `RESULTS-SUMMARY-20261129.md` and `l2-exploratory-RESULTS.json` (124/132 both arms). `2,77 %` and `~1,5 s/case` carry no citation at all (truth: `e7` 2,7729 %; `control-full` 1,526 s median). "Seven prior-style arms failed": **eight** with E10; and E9b is `DOSE_NULL`, not `NEGATIVE`. "The other two inert": drop-`FRAGMENT_SELECT_RANK_ONLY` = **769 (−1)**, items 40 → 34 — it fires, it just buys nothing.
10. **minor — "guarded by a test-only build and `checks.jsonl`" is not a guard.** `verify.py` checks artifact values, never a binary; the engine has no test-only build (the only precedent is the `e4-experiment` cargo feature, `zg-engine/Cargo.toml:22`); env flags are read at runtime in release (`selection.rs:117`), and the module contract is explicitly "**Both policies are gold-blind**" (`fragment_recovery.rs:3`). *Fix:* `oracle-gold` cargo feature, `default = []`, plus a check that no release profile enables it.
11. **minor — the two fate checks cannot fail.** `verify.py:check_sum` with a dict artifact returns "prose artifact: only the parts-sum could be checked" — it verifies 240+27+18+16 = 301 and ignores the `d50.counts` pointer. If the split were wrong the check would still pass. *Fix:* a `json`-pointer check that compares each class count.

## Every number re-verified

| # | number in plan | recomputed | source | |
|---|---|---|---|---|
| 1 | 240 / 301 (d50) | 240, 301 | `layer0.json:engine_sel_full_spans`; `fate-classes.d50.counts` | ✓ |
| 2 | 259 / 301 (d200) | 259, 301 | `fate-classes.d200.counts` | ✓ |
| 3 | no-window 27 → 5 | 27, 5 | d50/d200 counts | ✓ |
| 4 | outside-slice 18 → 28 | 18, 28 | d50/d200 counts | ✓ |
| 5 | in-ceiling 16 → 9 | 16, 9 | d50/d200 counts | ✓ count / ✗ label D2 |
| 6 | 92,3 % exact candidate range | 9 009 / 9 756 = 92,34 % | layer-0 RECEIPT | ✓ |
| 7 | 9 756 items | 9 009+520+107+99+21 = 9 756 | layer-0 RECEIPT | ✓ |
| 8 | only 6/240 in rank order | 6 | `layer0.json` | ✓ |
| 9 | engine converts "80 %" of gold spans | 240/301 = 79,7 % | d50 counts | ✓ |
| 10 | 188 / 218 answered | 168+20 = 188; 240−22 | `P5-RESULT` + crosstab check | ✓ |
| 11 | 207 / 216 (gold-only) | 206+1 = 207; 240−24 | same | ✓ |
| 12 | "+19 cases" | 207−188 = 19 **unpaired**; paired 186→207 = **+21** | `grades-{fragment,o1}.jsonl` | ✗ D6 |
| 13 | conversion 0,52 (default→fragment) | 16/31 = 0,516 | `P5-RESULT` | ✓ |
| 14 | conversion 0,36 (ceiling) | 19/53 = 0,358; paired 21/53 = 0,40 | derived | ✗ D6 |
| 15 | "+156 hits" headroom | 926 − 770 = 156 | `P5-RESULT` (O1 = 926) | ✓ |
| 16 | 770 / 927 assertions | 770 / 927 | `checks.jsonl` + `E17` | ✓ |
| 17 | precision 2,77 % | 161 751 / 5 833 342 = 2,7729 % | `e7` RECEIPT table | ✓ (uncited) |
| 18 | legacy / trio / profile = 645 / 672 / 770 | 645, 672, 770 | `checks.jsonl`, `RESULTS.json` | ✓ |
| 19 | drop-one −87 / −112 / −7 | 683, 658, 763 | `RESULTS.json` | ✓ |
| 20 | "the other two inert" | 770 / **769** | `RESULTS.json` | ✗ D9 |
| 21 | residue "≤ 34 spans (≤ 11 %)" | 34, 11,3 % | arithmetic | ✓ count / ✗ evidence D2 |
| 22 | L2 transfer 124 | 124/132 both arms | `l2-exploratory-RESULTS.json` | ✓ number / ✗ label D9 |
| 23 | "seven arms failed" | **eight** incl. E10 | `e10…/RECEIPT.md:9` | ✗ D9 |
| 24 | E21 "5–18× enrichment, one span" | +1 span, 204/240 packs differ | `e21…/RECEIPT.md:10,48` | ✓ |
| 25 | ~1,5 s/case | 1,526 s median (1,807 mean) | `control-full/RESULTS.json` | ✓ (uncited) |
| 26 | 24 576 B / 64 items | policy defaults, 0 over-cap cases | `selection.rs`, `RESULTS.json` | ✓ |
| 27 | verify.py 14 pass / 1 fail | 14 / 1 | `rust/scripts/verify.py` | ✓ |

## Minimum change set (before h1 runs)

1. Falsifier → `oracle − 240 > 34`; decision reported in **gold bytes**, with near-miss (≤ 32 B) and material spans split; predicted landing zone 252–257 stated in advance.
2. Prereg for h1 per `LOOP-PROTOCOL.md` §2: injection point **inside `baseline_select`'s utility, as actions that survive `accept_actions`**; keying by (cohort, case_id); control 770 hits / 240 spans / packs byte-identical to `profile-baseline-20261129/arm-fragment`; dose check `packs_differ > 0` and gold rank-in-delivery ≈ 1; cost ceiling ≤ 4 min; artifact + binary sha.
3. Rewrite §4's residue paragraph: 17 near-miss (84 B) + 17 material (17 089 B, 8,0 %), no "ranked inside the prefix".
4. Label O1 926/207 as an emulated bound; drop the precision motivation in L3 and add E10 (−242) as the prior negative.
5. Restate the L2 gate as non-inferiority ≥ 124 **plus** a declared minimum L2 gain; fix the "seven" count and the E9b class.
6. `oracle-gold` cargo feature (default off) instead of the non-existent "test-only build"; re-run the add-one sweep before L5 is scheduled.

## What the plan gets right — do not "fix" these away

The retraction discipline is correct and rare: "+65", file memorisation and "depth does not deliver evidence" are named, explained and excluded, and no sentence in the plan depends on any of them (checked line by line — D5 is a *new* instance of the emulation error, not a leak of the old ones). The 240/301 and 259/301 numbers, the 6/240 signature of a non-rank-order selector, the 92,3 % writer finding and the 645/672/770 lattice all reproduce exactly from their artifacts, and the insight that "the recoverable residue is small, so stop buying ordering priors" is well founded by eight negatives, one of them (E21) with a real 5–18× signal. L5's "named profile, not loose flags" is right for a code-level reason the plan only half-states: `mode` is a precedence ladder (`selection.rs:133-140`), so `FRAGMENT_RELEVANCE=1` alone *is* Fragment mode — the five "selectors" are not five independent knobs and add-one can never be a contribution table. Keep the diagnosis; change the instruments.

## Coverage status

Directly checked: every number in the table, all cited artifacts, `verify.py`, the engine selection/admission code, the drop-one and add-one cache, the 240-case set (301 spans, 4 duplicate question strings). Uncertain: the 20-case calibration labels were not re-adjudicated (no second rater available — that is L4); `fate-rows.json` was not re-derived from dumps. Not done: no arm run, no code change, no edit to the plan.
