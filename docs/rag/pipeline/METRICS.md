# How this pipeline is measured — and the traps that already fooled us

Four metrics exist. They are **not interchangeable**, and most of the wasted effort in this folder came
from quoting one while arguing about another.

| metric | definition | what it can decide |
|---|---|---|
| **gold-byte coverage** | delivered gold bytes ÷ 212 667 total (240-case set) | where bytes are lost in the pipeline. Blind to usefulness |
| **complete answers** | cases where every gold span of the case is delivered | the answer-level effect. Coarse: one missing span fails the case |
| **owner coverage** | gold bytes inside entities the pipeline loaded, ÷ 212 667 | whether recall reached the right unit, independent of delivery |
| **strict first-pack success** | a blind reader answers **and** the deciding code is inside the pack | whether the pack is *useful*. Task-level, small n |

Measured anchors (240-case set, L3 arms): 161 751 B delivered (76,1 %) / 171 complete; 196 255 B in
loaded owners (92,3 %) / 198 complete. Ceiling with perfect choice among loaded owners: 194 684 B / 173.
Ceiling over the whole index: 210 866 B / 203. Details: `PIPELINE-LOSS-STATE.md` §1, §9.

## Traps, each with the cost it already imposed

1. **A placebo must be able to differ from the treatment.** `potion-code-16M` is a mean-pooled static
   embedding, so a *shuffled-token* control returns byte-identical vectors. The behaviour-query arm and
   its "placebo" produced identical results for that reason alone. Use a control that changes the
   mechanism, not the token order.
2. **Measure headroom before freezing a confirmatory set.** Holdout L2 had control 57 / oracle 58 spans —
   one span of headroom — so the arm could not win and the instrument was spent. Pilot measures headroom;
   dev closes rules; test fires once.
3. **Gold coordinates are on-disk byte offsets. Never apply the engine's `delta` to them.** Doing so
   produced a wrong method description that survived a day.
4. **Spans ≠ hits.** The default relevance branch gave +2 spans and −7 hits. Always name the denominator.
5. **An oracle proves a ceiling exists, not that a selector reaches it.** Oracle deltas are upper bounds.
6. **Harness wall ≠ product latency.** The 240-case harness writes traces and a sandboxed HOME: 2,28 s per
   case against ≈1,0 s for the CLI alone.
7. **Do not compare across pool depths.** `--limit 200` dumps are a different candidate pool from the
   depth-50 numbers; cross-checking them as if they were the same pool invalidates the conclusion.
8. **A gold span that *is* the delivered unit inflates that unit's arm.** The declaration-unit pilot
   measured +6 349 B on C# product questions largely because the gold span was the declaration. The
   cross-declaration batch (13 C# cases, 20 zed cases) removed the effect: `D − P` fell to 275 B and 0.
9. **Single runs carry ±15 % on this host.** State repetitions or mark the figure single-run.
10. **The runner deletes its own evidence and caches silently.** `run_pool.py` unlinks dumps after parsing,
    and a cache hit skips a row while the summary still reports `N−1` cases. Recompute from `compact/`.
11. **Quote the build, not the branch.** `main` has 13 RAG flags, the experiment branch 30. A number
    without its arms and build is not a measurement (`FLAGS.md`).
12. **n = 8 readers is a signal, not a verdict.** The dogfood pilot moved strict success 2/8 → 4/8 with a
    prose cap; one repository, one reader per pack, LLM scoring. Replicate before shipping.

## Minimum report for any future arm

```
arm name · build (branch + commit) · flag set (every ZVEC_RAG_*) · corpus + manifest hash
metric: gold bytes / complete answers / owner coverage / strict first-pack success (name it)
denominator · per-case mean Δ with paired bootstrap CI · repetitions · load average
placebo with a mechanism that can differ · peak RSS · verdict one of
POSITIVE / PARTIAL / NEGATIVE / NO DETECTABLE EFFECT (below own MDE) / GATE_MISSED
```
