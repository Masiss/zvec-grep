# Answerability reserve signal — report (2026-11-28)

Scope: isolated offline experiment. No engine patch, no reindex, no model,
default, schema, cap or production change; no commit/merge/push/deploy.
Receipt root: `~/.cache/zvec-grep/rag-answerability-20261128/`.

## Verdict

| Object | Verdict |
|---|---|
| **Mechanism** (a query-aspect coverage signal computed over the existing pool) | **GO** — replicated discrimination on 3 independent cohorts; the current fused ranking is anti-correlated with "this fragment proves the assertion" (AUC 0.03–0.10 vs 0.79–0.93) |
| **Bounded reserve policy** (opt-in, ≤3 fragments / 4096 B, unchanged 24,576 B / 64 item caps) | **GO for a default-off engine port**, owner decision — 2/2 fresh holdout batches positive, **0 assertions lost** on both; effect size 3–8 % |
| **Default-on promotion** | **NO-GO** — the gain is small, 2 assertions were displaced on the exposed B64 cohort, and the surviving opportunity is mostly recall-depth, not selection |
| **Small model / new representation** | not reached — the lexical-structural signal was sufficient to move the metric; a learned reranker is the next lever, not a prerequisite |

## 1. Diagnosis of the 351-assertion baseline

Reproduced independently with the audited replay (`rag-fusion-replay-20261128`,
`replay.py` 4c9a86db…): A0 = the frozen TES pack delivers **255/351**
assertions, **61/96** cases complete. 96 assertions are missed; **64 of them have
a complete occurrence of the gold literal inside one existing pool fragment** —
so they are selection failures, not extraction or boundary failures.

| Observation (96 exposed cases) | Value |
|---|---|
| Within-case AUC of fused rank for "proves a missed assertion" vs fragments actually packed (24 cases with a proving fragment in the pool) | **0.037** |
| Same for the best raw route rank | 0.107 |
| Fused rank of the proving fragment | **31–367** (median 80) |
| Fragments packed | 28–55 items |
| A0 delivered bytes | 24,551–24,576 of 24,576 (median headroom **8 B**) |

Two facts follow. First, the engine's ranking is not weak but *inverted* for this
decision: the fragment that proves the assertion is almost always ranked below
the fragments it needs to replace. Second, because the pack is always at the byte
cap, **every reserve is a displacement** — the question is which fragment to
demote, and no earlier arm (route-rank reserve A1/A2, coverage reorder arm 3,
potion rerank, body-boundary slicing) had a feature that answered it.

Root cause for the anti-correlation, from the miss sample: questions mix generic
English ("implement", "behavior", "key operations") with a locator (a file name
and/or symbol names). Similarity is dominated by the generic words, while the
proving fragment is a **small definition** (196–1,800 B) that is lexically sparse
but contains the asked operation. Of the 64 pool-present misses, 38 are in a
file named by the question and 26 are not.

## 2. The signal

`work/policy.py` (b0f4df03…), query-derived only, no case id, gold literal or
benchmark branch:

```
probes  = file stems + identifier tokens + content words of the question
idf(w)  = ln((N+1)/(df(w)+0.5)) over the corpus source tree (N = source files)
cov     = Σ idf(p) for distinct probes present in the fragment / Σ idf(p) over probes
decl    = #question identifiers declared in the fragment (fn/struct/enum/class/
          interface/record/impl ... for NAME, signature `type NAME(`)
mention = #question identifiers present anywhere
file    = 1 iff the fragment file stem is named in the question
value   = cov + 1.50·min(decl,1) + 0.50·min(mention,3) + 0.75·file
```

Selection: skip fragments already fully covered by A0, skip `cov < 0.15`; sort by
`value`; accept while ≤3 fragments and ≤4096 incremental bytes; offer them ahead
of the A0 items and let the audited replay clip overlap and enforce 24,576 B /
64 items. No llama inference, no network, no index or model input.

Distinct from earlier NO-GO arms: it is **not** a similarity, rank-fusion, budget
or window-boundary transform (A1/A2, potion rerank, body-boundary), and **not**
the arm-3 global coverage reorder (that replaced the ordering; this keeps the
TES pack and adds ≤3 carved-out reserves). The `cov` term is set-coverage of
*distinct* aspects weighted by corpus IDF — term frequency, ID-similarity and
embedding cosine are not used anywhere.

## 3. Discrimination (the prototype gate)

Within case, positives = pool fragments that fully contain a currently-missed
assertion; negatives = the fragments actually packed (hard negatives).

| Cohort | Cases w/ positives | mean AUC `value` | mean AUC `−fused` |
|---|---:|---:|---:|
| v3.1 (exposed) | 7 | **0.810** | 0.100 |
| B64 (exposed) | 17 | **0.837** | 0.067 |
| holdout-1 (fresh) | 4 | **0.930** | 0.032 |
| holdout-2 (fresh) | 6 | **0.790** | 0.065 |

## 4. End-to-end effect at unchanged budget

A0 = frozen TES pack; policy = same pack with ≤3 reserves carved in; scoring by
the frozen v3.1 scorer; gold never enters the selector.

| Cohort | Kind | assert. | A0 | policy | net | gained | lost | sufficient |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| v3.1 | exposed | 159 | 127 | 138 | **+11** | 11 | 0 | 23→26 |
| B64 | exposed | 192 | 128 | 144 | **+16** | 18 | 2 | 38→40 |
| holdout-1 | **fresh** | 192 | 148 | 156 | **+8** | 8 | **0** | 37→39 |
| holdout-2 | **fresh** | 192 | 145 | 149 | **+4** | 4 | **0** | 36→37 |
| fresh total | | 384 | 293 | 305 | **+12** | 12 | **0** | 73→76 |

Gates (preregistered in `PREREG.md`, `PREREG-holdout2.md`) pass on both fresh
batches: G1 net > 0, G2 `lost ≤ gained/3` and `sufficient ≥ sufficient₀`, G3 net
≥ 0 per split (holdout-1 Rust +4 / C# +4; holdout-2 Rust +4 / C# 0), G4 zero
integrity errors and caps respected (only the known Proxima read-cache file
changes), G5 cost below the 10 % bound (§6).

Opportunity accounting (important, and less favourable than the exposed cohorts):

| Cohort | missed | present in pool | recovered | recovery |
|---|---:|---:|---:|---:|
| exposed (96 cases) | 96 | 64 (67 %) | 29 (+2 lost → net 27) | 45 % |
| holdout-1 | 44 | 16 (36 %) | 8 | 50 % |
| holdout-2 | 47 | 23 (49 %) | 4 | 17 % |

Recovery on fresh data is 12/39 (31 %) of the addressable set. An oracle reserve
of the same 3 fragments / 4096 B recovers **all 16** holdout-1 opportunities and
**all 23** holdout-2 opportunities (6 cases, 0 lost), so **selection, not budget,
is what remains** inside the current pool.

## 5. Where it works, where it fails

- Gains are concentrated: 4 assertions per recovered case (whole-function
  recovery). holdout-1: `HR02` (locator, `help_template.rs`) and `HC23`
  (behavioural, `CbCompanyCommand.cs`).
- Both B64 losses came from reserves chosen in a *different* file than the
  question's and from declaration false positives (`rust2`: `value_enum.rs`,
  `into_app.rs`, 2 assertions displaced; `csharp30`: `OrganizationMany.cs`, 1
  displaced).
- Remaining fresh-batch misses are mostly not addressable by selection: on
  holdout-2, of 47 misses, 23 are in the 50-fragment pool, **16 appear only at
  `--limit 200`**, 8 appear at neither (index/scope). The four depth-only cases
  are whole-case gaps (`SR01`, `SR23`, `SC22`, `SC24`).

Component ablations (same selector, one term zeroed; unchanged caps):

| Variant | exposed net (96) | holdout-1 net | verdict |
|---|---:|---:|---|
| `cov` only (no anchors) | +16 | +4 | the new signal carries real weight |
| `cov + file` | **+29** | **+8** | file anchor is the largest single term |
| `cov + decl + file` (frozen primary) | +27 | +8 | `decl` adds nothing measurable |
| `cov + decl` | +20 | +4 | — |
| `−fused` (route rank reserve, prior A1/A2 shape) | 0 | 0 | reproduces the earlier NO-GO |

Two negative results worth keeping:

1. **DF-filtered probes fail.** A v2 that drops probes whose corpus document
   frequency exceeds 5 % (`work/policy_v2.py`, d4b8ebe7…) scores +0 / +0 / +12
   on holdout-1 / v3.1 / B64 versus +8 / +11 / +16. It removes the queried
   symbol itself when that symbol is corpus-common (`new` in `Command::new`),
   and its declaration regex admitted a 16-byte `mod.rs` snippet. Not run on
   holdout-2.
2. **The declaration term is not confirmed.** AUC 0.587 alone; removing it does
   not change holdout results. The confirmed signal is *aspect coverage + file
   anchor*.

## 6. Cost

- Python signal (upper bound; unoptimised, single core): 0.096–0.133 s per case
  over 337–816-file corpora, i.e. **8.5–9.0 % of per-case wall time** (median
  engine query 1.20–1.23 s, mean 1.36–1.47 s). It is text scanning over the pool
  (~40–200 fragments, 2 KB each) with a corpus DF table computed once; a Rust
  implementation in the engine's existing tokenizer would be far below this, but
  **the engine-side port was not implemented or measured**, so no engine-overhead
  claim is made.
- Reserve cost: 2.6–2.7 KB of the 24,576 B pack per case (111–113 reservations
  over 48 cases; 146 over the 64 B64 cases), taken from the lowest-ranked A0
  remainder, which is where the 2 B64 losses originate.
- Diagnostic only — augmenting the pool to `--limit 200` costs 4.1× wall
  (mean 5.58 s vs 1.36 s, total 268 s vs 65 s for 48 cases) and raises A0 by 4
  assertions (C# 84→88, sufficient 21→22) on holdout-2. Not a promotion
  candidate; recorded because it locates the remaining headroom.

## 7. Risk and trade-offs

- **Effect size.** +12 assertions / +3 complete cases on 384 fresh assertions is
  a 3 % movement. Against the mission's 64-assertion target it recovers 31 % of
  the addressable subset.
- **Two exposed losses.** Displacement at the byte cap can cost assertions. The
  fresh batches show 0 lost, but the failure mode is real and any port needs a
  loss guard (e.g. require file match, or a minimum value margin over the A0
  fragment being demoted).
- **Overfitting.** The weights (1.5/0.5/0.75), `cov ≥ 0.15`, K=3 and 4096 B were
  fixed before both holdout runs and reused byte-for-byte; all six ablation
  variants of the same family are net positive, so the family is not a
  knife-edge. The absolute numbers nevertheless rest on 39 addressable fresh
  assertions.
- **Question mix.** The fresh batches are template-generated (locator / symbol /
  behavioural). Hand-written behavioural questions with no identifier are the
  hardest class and were not recovered (`HR18`, `HR21`).

## 8. Recommended next action (requires owner decision)

1. **If the owner wants the measured gain:** port `work/policy.py` behind a new
   default-off flag as a *reserve* stage over the existing pool, add the loss
   guard from §7, and re-qualify on the frozen v2.1 (32) + fresh batches with the
   existing latency and integrity gates. Expected: +3–8 % assertions, zero
   displacement loss with the guard, ≈1–3 ms marginal CPU (to be measured in
   Rust, not estimated).
2. **Otherwise:** treat this as the campaign's first positive selection signal
   and fund the actual bottleneck — recall depth. On fresh data, 16/47 misses
   exist in the index but outside the 50-fragment pool and 8 not at all; a
   `--limit 200` pool alone moved A0 by +4 assertions at 4.1× wall, which is a
   cost/budget decision, not a selector decision.
3. Do not re-run arm-3-style global coverage reordering, DF-filtered probes,
   declaration-only anchors, or route-rank reserves: each is falsified above.

## 9. Artifacts

- Prereg/freeze: `PREREG.md` (d9c8941e…), `FREEZE.json`, `PREREG-holdout2.md`
  (7fb256e2…), `FREEZE-holdout2.json`.
- Benchmarks: `benchmark-holdout.json` (0f91740e…, 48 cases / 192 assertions),
  `benchmark-holdout2.json` (133d24e9…, 48 cases / 192 assertions, zero file
  overlap with holdout-1).
- Code: `work/policy.py` (frozen), `work/evaluate.py`, `work/analyze.py`,
  `work/sensitivity.py`, `work/make_holdout.py`, `work/make_holdout2.py`,
  `work/run_depth.py`, rejected `work/policy_v2.py`.
- Runs: `run/` (holdout-1), `run2/` (holdout-2), `run-depth/` (diagnostic),
  each with `RESULTS.json`, traces, packs and before/after corpus snapshots.
- Results: `artifacts/eval-{v31,b64,holdout,holdout2}.json`,
  `artifacts/analysis-holdout{,2}.json`,
  `artifacts/sensitivity-holdout.json`, `artifacts/signals-v2.json`,
  `artifacts/frontier.json`, `artifacts/variants.json`,
  `artifacts/reserve-precision.json`.
- Host snapshots: `host-before.txt`, `host-after.txt`. Disk 13 GiB free
  throughout; receipt root 448 MB (`run` 76 MB, `run2` 72 MB, `run-depth`
  290 MB traces, `artifacts` 11 MB).
