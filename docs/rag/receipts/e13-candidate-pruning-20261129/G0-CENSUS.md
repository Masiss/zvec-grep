# G0 census — the pool at `--limit 200`, measured from stage dumps (zero arms)

Run 2026-11-29. Method: one `zg query` per case (240 cases) at `--limit 200` with
`ZVEC_DISCOVERY_TRACE_FILE` set, then parse the `ranked` stage rows (`path`, `rank`) per case. No code
change, no arm, no delivered-behaviour difference: the packs produced here are the same ones E12 measured.
Wall: 39 m 55 s total (contended with a parallel build + arm), mean 7.53 s/case.
Dumps: 240 files, 1.1 GB, kept in the cache only (`dumps/`), not in the repo.

## Result

| measure | value |
|---|---|
| cases | 240, **1 error** (`H1/HC10`, rc −7 with 958 fragments parsed — recorded as an error, not scored) |
| pool fragments | median **1,468**; every case > 1,000 |
| pool files | median **271.5**, min 149, max 637 |
| cases with ≥ 200 pool files | 182 / 240 |
| gold file present in pool | **239 / 240** (only `B64/rust20` absent, the known retrieval hole) |
| gold **file** rank ≤ 10 | **179 / 239** |
| ≤ 40 | 199 / 239 |
| ≤ 100 | **214 / 239 (89.6 %)** |
| ≤ 150 | 220 / 239 |
| ≤ 200 | 224 / 239 |
| gold **file** rank, median | **2** |
| windows on the busiest file | median **102**, max **282** |

Compare with the fragment-level facts already recorded: gold *fragment* rank median **449** (38–1266).
So the same evidence is at file rank 2 and at fragment rank 449 — the pool is **file-concentrated**: a
handful of files supply 100–282 windows each, and the ranking is nearly saturated at the file level.

## Evaluation against the frozen decision rule

The rule (frozen in `18-…md` §6 P0 and in the source review) was: *proceed to D2 only if gold-file rank
≤ 100 in **≥ 16/18** gold-in-pool cases **and** pool files **≥ 300**; otherwise record that pool ≈100 is
unsupported.*

- gold-file rank ≤ 100: **passes** (214/239, and 89.6 % ≫ the 16/18 bar).
- pool files ≥ 300: **fails** (median 271.5; only 182/240 cases reach 200 files, none of the medians reach 300).

**Therefore D2 as preregistered is not authorised**, and I am not loosening the guard after seeing the
data. What the census *does* establish is a different and sharper hypothesis, which must be preregistered
from scratch:

1. **File-level ranking is cheap to cut** — the gold file is at rank 2 (median) and inside the top 100 in
   89.6 % of cases, while the gold *window* sits at fragment rank 449. Cutting *files* therefore costs
   almost no gold coverage; it is the window choice inside a file that decides delivery.
2. **Window choice is where the population is** — a median of 102 candidate windows on the busiest file
   (max 282) means "which 600 B of this file" is asked with ~100 options, not 2. E11 asked it with 2
   options per entity and E10 forbade asking it at all; both measured the guard, not the question.
3. **A file-first allocator is the natural design**: keep the top-N *files* by their best fragment rank,
   then spend bytes inside each file with a density/declaration rule, at the unchanged 24 KiB. That is
   different from D2 (which admitted all windows of the top files in rank order — with 282 windows that
   would simply reproduce the rank prefix inside one file).

## Not established by this census

- Whether cutting the pool to 100 **files** changes delivered hits at all (needs an arm; D2 was the arm
  for that and is not authorised at this threshold).
- The 1 error case (`H1/HC10`, rc −7) was not diagnosed; it is recorded, not interpreted.
- The dumps are cache-only; re-running the census needs the same binary and the same flags.

## Files

`census.json` (per case: pool fragments/files, gold-file rank, max windows/file, wall) · `dumps/*.jsonl`
(240, cache only) · this receipt. Prereg context: `docs/rag/18-EVIDENCE-CONSOLIDATED-AND-PLAN-20261129.md`
§6 P0.
