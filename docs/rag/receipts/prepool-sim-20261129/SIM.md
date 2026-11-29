# Pre-pool simulation — 240 cases from the depth-200 stage dumps (read-only, zero arms)

Basis `[computed]` from `e13-candidate-pruning-20261129/dumps-20261129.tar.gz`; `ranked` stage = the pool
(1468 fragments / 271.5 files median). Gold spans from v3.1 / B64 / H1 / H2 / H3. `fragment_range` is
**entity-relative** → abs = entity start + offset (`Full` = whole entity), validated against file bytes for
205/205 spans carrying frozen `text`. No build, no `zg` run, no code change. "Pool rank" = `ranked.rank`.
Baselines: 1468 frags / 271.5 files ✓ · gold file present 239/240 ✓ (`B64/rust20` absent) · gold-file rank
median 2, ≤10 = 179/239 ✓ · the 12 d50-absent cases ✓ (identical list; `census.json` matches my parse 240/240).
**Not reproduced: "gold fragment rank median 449".** Here the best gold-*overlapping* fragment sits at median
rank **3** (containment 8; ≥90 % byte coverage 4; FTS-leg 13; vector-leg 9; unadjusted-coordinate variant 4;
max 1266 in all variants). 296/301 spans have an overlapping fragment; 5 cases have none (`rust20, HR19, HR20,
SC23, SR20` — the last two hold the file at rank 163/132 with no covering window: sampling, not acquisition).
Reported, not adjusted: 449 must use another rank space/env, or count only lost spans.

## 1. File gating — top-N files by summed fragment RRF
| N | gold file kept | ≥1 gold-overlapping frag | all spans covered | all spans, full cover | pool frags (median) |
|---|---|---|---|---|---|
| 10 | 146/240 (60.8 %) | 147 (61.2 %) | 146 (60.8 %) | 124 (51.7 %) | 471.5 |
| 20 | 188 (78.3 %) | 189 (78.8 %) | 188 (78.3 %) | 161 (67.1 %) | 676 |
| 30 | 205 (85.4 %) | 206 (85.8 %) | 205 (85.4 %) | 174 (72.5 %) | 794.5 |
| 50 | 217 (90.4 %) | 217 (90.4 %) | 215 (89.6 %) | 183 (76.2 %) | 965 |
| 100 | 228 (95.0 %) | 226 (94.2 %) | 226 (94.2 %) | 192 (80.0 %) | 1161 |
Head-concentrated: 10 files carry 471 windows, 50 files 965, 100 files 1161 — gating does **not** decouple
depth from fragment count. Ordering files by *best fragment rank* is strictly better at small N (gold file
186/200/207/216/225): summed RRF lets one fat file outvote the gold file.

## 2. Per-file window cap (keep the k best-ranked fragments per file)
| k | pool frags (median) | shrink | spans with a kept gold frag | cases with all spans kept |
|---|---|---|---|---|
| 8 | 985.5 | −32.9 % | 270/301 (89.7 %) | 210/240 (87.5 %) |
| 12 | 1181 | −19.6 % | 282/301 (93.7 %) | 222/240 (92.5 %) |
| 16 | 1284.5 | −12.5 % | 287/301 (95.3 %) | 226/240 (94.2 %) |
| 32 | 1402 | −4.5 % | 291/301 (96.7 %) | 230/240 (95.8 %) |
In-file rank of the best gold fragment: median **1**, p75 2, p90 7, max 98; **91.2 % ≤ 8**, 97.0 % ≤ 16,
98.3 % ≤ 32 — "449 global" would fit no k ≤ 32, the computed distribution fits k = 8. Shrink is small because
only head files are fat (5.4 frags/file overall vs 100+ on the busiest file).

## 3. Depth 50 / 100 / 200 on the 12 acquisition cases
| case | gold file rank (d200) | best gold-overlapping frag rank | in d50 | in d100 | in d200 |
|---|---|---|---|---|---|
| B64/rust20 | absent | absent | no | no | no |
| B64/rust23 | 262 | 262 | no | no | yes |
| B64/rust30 | 630 | 630 | no | no | yes |
| B64/rust31 | 315 | 315 | no | no | yes |
| H1/HR07 | 1266 | 1266 | no | no | yes |
| H1/HR20 | 628 | none (file only) | no | no | file yes |
| H1/HC20 | 449 | 449 | no | no | yes |
| H1/HC22 | 460 | 460 | no | no | yes |
| H2/SC23 | 848 | none (file only) | no | no | file yes |
| H2/SC24 | 558 | 558 | no | no | yes |
| H3/TR09 | 698 | 858 | no | no | yes |
| H3/TR17 | 628 | 1259 | no | no | yes |
**Depth 100 suffices for 0/12**; all twelve are past rank 200 for the *file*, so no uniform cut short of ~1300
reaches them — only a second tier (other query/granularity) or a non-ranked route can.

## 4. Adaptive trigger from gold-free signals only
| signal (from the dumps) | acq median | other median | AUC | best rule at TP ≥ 10 (FP budget = 22) |
|---|---|---|---|---|
| score gap file#1 → file#2, relative | 0.319 | 0.247 | 0.57 | ≥ 0.173 → 10 TP / **151 FP** |
| files above 50 % of file#1 | 3 | 3 | 0.43 | ≤ 4 → 10 TP / **168 FP** |
| top file's score share | 0.113 | 0.088 | 0.63 | ≥ 0.049 → 10 TP / **162 FP** |
| both-route (FTS∧vector) share of pool | 0.171 | 0.135 | 0.64 | ≥ 0.130 → 10 TP / **118 FP** |
| windows on the busiest file | 151.5 | 74.5 | **0.68** | ≥ 59 → 11 TP / **134 FP** |
Best rule found: `windows(top file) ≥ 59` → TP 11, FN 1, **FP 134, TN 94** (precision 7.6 %, recall 91.7 %).
Across the full 3 024-rule grid (9 signals × every observed threshold × both directions) the **minimum FP at
TP ≥ 10 is 118**, six times the 22-case budget; a 300-draw permutation null (random 12-case positives) never
passed (0/300). **No such threshold exists** — the 12 are not signalled by concentration, margin or route
agreement; they fail like most cases, only further down the tail.

## 5. Identifier route
196/240 questions (81.7 %) carry a verbatim identifier (backticked, `snake_case`, `CamelCase` or dotted); 168
appear in gold span text, 109 in some pool `path`, 81 in both.

| step | count |
|---|---|
| questions with an identifier | 196 (81.7 %) |
| … gold file already reached by the FTS leg (`raw` stage) | 192 (98.0 %) |
| … FTS misses the gold file (marginal cases) | **4**: `HC22, HR07, SC24, SR01` |
| identifier fan-out over the corpora (`rg -l`, proxy of a symbol index) | median 3 files; 54.1 % ≤ 3, 76.5 % ≤ 10 |
| acquisition cases that even have an identifier | 7/12 (`rust20, rust30, HR20, TR09, TR17` have none) |
An exact-metadata route adds nothing the lexical leg does not already do **at file level** (98 % overlap); its
whole value is the 4 residuals, 3 of them in the acquisition set, 2 with a selective key (`SC24` 1 file,
`HR07` 4 files). `HC22`'s only identifier is `FirstOrDefault` (331 files) — useless.

## Recommendation — (expected gain) / (risk of breaking the additive-only rule)
None of the four can plausibly clear `net(T19) ≥ +5`: for 228/240 cases the pool already holds a gold window at
median rank 3, so pool shaping can only *remove* gold. Reference compositions: gate 50 + cap 16 → 548 frags,
206/240 all-span (85.8 %); gate 20 + cap 16 → 279 frags, 179/240 (74.6 %).

1. **Identifier / exact-metadata route — build this first.** Additive: adds candidates, removes none, so it
   cannot violate the additive-only rule. Gain 3/12 acquisition cases no depth cut under ~1300 reaches
   (`HR07`, `SC24`, `HC22`), 4/240 overall; cost a symbol/path index (FTS already indexes the text) plus a
   separate score bucket so metadata hits cannot displace RRF order. Risk: generic names (fan-out 331),
   mitigated by a fan-out cap ≈ 10.
2. **Per-file cap k = 12.** −19.6 % pool for 6.3 % span loss; pure subtraction, so upside is CPU/latency only
   and downside is recall. Cheap, mechanical, reversible, and it does not touch the 12.
3. **File gating N = 50.** −34 % pool but 10 % of gold files and 10.4 % of spans lost; N = 20 loses 22 %. Only
   defensible with best-fragment-rank ordering (186 vs 146 gold files at N = 10).
4. **Adaptive depth trigger — do not build.** No signal separates the target (min FP 118 vs budget 22;
   permutation 0/300). Any threshold from this set is an arbitrary gate over 59 % of the corpus.
