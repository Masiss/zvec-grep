# Chunking ceiling: the four numbers that decide whether index-time "small-to-big" is worth building

Read-only. No code changed, nothing built, no `zg` run. Inputs: 240 stage dumps (`e13-candidate-pruning-20261129/dumps-20261129.tar.gz`,
extracted to `/tmp/chunk-ceiling/`, deleted after use); gold spans from `benchmark-v3.1` (32) + `batch.json` (64) +
`benchmark-holdout{,2,3}` (144) = **301 spans / 240 cases**; corpora per `PREFLIGHT-v3.1.json`; packs from
`profile-baseline-20261129/arm-fragment/`. Raw distributions: `ceiling.json`, `ceiling-rows.json`.

## The numbers

| # | Quantity | Value |
|---|---|---|
| 1 | Gold spans intersecting a fragment present in the dump | 296 / 301 (98.4 %) |
| | Span bytes — median (p10 / p90) | **520** (199 / 1279) |
| | Containing fragment bytes — median (p10 / p90) | **1390** (223 / 1778) |
| | span ÷ fragment — median (p10 / p90) | **0.72** (0.18 / 1.00) |
| | **Share of spans ≤ 10 % of their fragment** | **0.34 % (1 span)** |
| | same, tie-break to the *largest* container / tightest container only (n=259) | 3.4 % / 0.39 % — answer is bracket-bounded |
| | Spans fully inside one fragment / spanning ≥2 | 259 / 37 |
| | Per case: gold-bearing fragment bytes vs gold bytes | 2 283 B vs 547 B → **1 770 B container overhead = 7.2 % of the 24 KiB budget** (p90 3 953 B) |
| 2 | Smallest covering entity > 3 600 chars | **32.9 % (99 / 301)** |
| | Smallest covering entity > 1 894 chars (the *active* ceiling, see correction below) | 49.2 % (148 / 301) |
| | No covering entity visible in any dump | **5.6 % (17 / 301)** — lower bound, see caveat |
| | Entity-covered but no ranked fragment overlaps | **0 % (0 / 284)** — structural: `ranked` = 99.85 % of `loaded` (387 728 / 388 317), so "ranked" ≈ "pooled" |
| 3 | Distinct fragments seen (pool, deduped) | 20 427 |
| | Fragment bytes — median / p90 / max | **271 / 1 787 / 2 076** |
| | Share > 3 600 bytes | **0.00 % (0)** |
| | Share > 1 894 bytes | 0.28 % (57 — all non-ASCII, all ≤ 1 894 UTF-16 units) |
| 4 | Fragment tokens — median / p90 / p99 / max | **73 / 412 / 594 / 834** |
| | **Fragments > 1 024 tokens** | **0 (0.00 %)**, 0 gold-bearing |
| | > 1 024 after a pessimistic metadata-prefix allowance | 3 (0.01 %) |
| | Gold-bearing fragments: n, median tokens | 581, 234 |
| 5 | Identifier tokenization (`from_string`, `fromOsString`) | **UNVERIFIED** — `jieba` not importable here (nor `tokenizers`) |

## What this means for small-to-big

**The index is already small.** Median pooled fragment is 271 B / 73 tokens; the pool-wide p99 is 594 tokens and the
single largest fragment is 834 tokens — **nothing** touches the model's 1 024-token input limit. A gold span's
containing fragment is typically only **1.4×** the span (ratio 0.72), and only **0.34 %** of spans are ≤ 10 % of their
container. Per case, all the bytes added by chunk-granularity around gold total **1 770 B, 7.2 % of the 24 KiB pack**
(p90 3 953 B = 16.1 %) — and that is the *upper bound* of what a perfect span-index could reclaim, before paying for
parent expansion, a second index, and a new embedding pass. Cross-check on the delivered side: 48 % of gold spans sit
fully inside one delivered pack item, the tightest containing item is 0.60× the span, and only 4.0 % of delivered pack
bytes (p90 9 %) overlap a gold span at all — the budget is already dominated by non-gold bytes, so squeezing the container is worth
at most ~7 % of a pack (median 1 770 B), not a new regime.

**The numbers say "big-to-small" is not the lever; "continuation" is.** 32.9 % of spans (49.2 % at the active 1 894
ceiling) live inside entities larger than one chunk, and 5.6 % have no visible covering entity at all. For the first
group the fix is fetching the *parent* range (a continuation/post-process, already probed by the A1 arm), not indexing
finer units; for the second group entity-level small-to-big cannot help by construction.

**The one number that would kill the idea: 0.34 %.** Small-to-big pays when there is a fat tail of small answers inside
big chunks — roughly ≥ 20–30 % of spans at ≤ 10 % of their container, as you get with 2–8 KB chunks over prose. At
0.34 % (3.4 % under the most favourable tie-break) the reclaimable surface is ~7 % of the pack, i.e. at most
~1.8 KB of a 24 KiB budget, and that is before any new cost. If a future corpus/config makes that share jump an order of magnitude, revisit; today
the measurement refutes the premise that finer indexing would unlock bytes.

**Correction to the brief — the chunk ceiling is 1 894, not 3 600.** Measured geometry: median window 1 761 B, max
2 076 B, stride 1 493 B, overlap **284 B = 15 %**, and **zero** fragments exceed 1 894 UTF-16 units. That is
`max_chunk_chars = 1024 × 185 / 100 = 1 894` with 15 % overlap (`pipelines/indexing/input_budget.rs:11-31`), not the
3 600 fallback in `extraction/code.rs:21-22`; metadata is subtracted from 1 894 first (`extraction/service.rs:145-158`).
"Fragments > 3 600 B" is therefore 0 % *by construction*; reasoning from 3 600 over-estimates headroom ~2×.

**Identifiers.** `jieba` and `tokenizers` are both absent, so I did not measure tokenizer output and will not guess it.
Verifiable: `FTS_CONFIG` is `tokenizer: "jieba", filters: ["lowercase"]` with **no `word_delimiter`**
(`domain/index.rs:260-264`), so no case/snake splitting is *configured*; 80/240 queries contain a snake_case identifier
(0 lowercase camelCase), gold spans contain 292 distinct snake identifiers, and the FTS route still reaches the gold file
in 97.1 % of cases (51/51 when the query identifier appears verbatim in a gold span). So verbatim identifiers do match
lexically today; whether `from_string` is one token or three remains unmeasured.

## Caveats

- **Pool-visible only**: dumps at `--limit 200` carry ~1 847 raw candidates/case and over-represent small entities.
  "No entity in any dump" (5.6 %) is a *lower bound* on non-coverage — an entity absent from the pool is
  indistinguishable from one that does not exist; likewise the 98.4 % intersection rate. Nothing measures the full index.
- Gold spans are the 301 `source_refs[].spans` of four frozen benchmarks (v31 = 32 of 240 cases). One dump
  (`H1-HC10.jsonl`) has a truncated final JSON line (1 line lost, earlier stages intact).
- Span→fragment ties (a span inside a nested entity is contained by both the leaf fragment and the enclosing window) are
  reported three ways (0.34 % / 0.39 % / 3.4 %); the conclusion holds in all three.
- Single measurement, one binary/config; no repeats. Token counts validated exact (28/28) against
  `count_tokens_full` + the model's `tokenizer.json` (sha256 `107bbdcb…`).
