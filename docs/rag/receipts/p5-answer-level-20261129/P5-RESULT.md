# P5 — answer-level calibration v1 (first numbers, 240 frozen cases)

2026-11-29. Offline: no engine/index/profile-flag change, **0 model calls, $0**. Rubric `rubric-v1.md` sha256
`b4e3d71f…`, code `rubric_v1.py` `729fad4c…`, assertions from the frozen `h3r10…/run_quality.py` (`8fcb6e36…`,
imported, never reimplemented). Graded read-only: `profile-baseline-20261129/arm-{fragment,default}`. O1 = gold-span
packs **re-synthesised with the oracle's own `oracle.py`** (926/927 hits, 239/240 all-hit, 0 integrity errors — identical to `oracle.json`). O2/O3 are **not** graded: they need `/tmp/oracle/dumps` (depth-200 stage dumps), deleted in the tmpfs cleanup and not reconstructible without a depth-200 engine run.

## Calibration table (assertion rate vs P5 answer rate)

| cohort | n | arm | asserts hit | cases all-hit | P5 answered (of gradable) | ungradable |
|---|---|---|---|---|---|---|
| B64 | 64 | default / fragment / O1 | 147 / 149 / **192** | 40 / 41 / 64 | 48 / 49 / **61** | 0 |
| v31 | 32 | default / fragment / O1 | 101 / 136 / **159** | 17 / 25 / 32 | 9 / 9 / 6 (of 10/10/8) | **22 / 22 / 24** |
| H1 | 48 | default / fragment / O1 | 136 / 160 / **192** | 34 / 40 / 48 | 38 / 42 / **46** | 0 |
| H2 | 48 | default / fragment / O1 | 129 / 161 / **192** | 32 / 40 / 48 | 38 / 44 / **47** | 0 |
| H3 | 48 | default / fragment / O1 | 132 / 164 / **191** | 32 / 40 / 47 | 39 / 44 / **47** | 0 |
| **all** | 240 | default | 645 (69.6 %) | 155 | **172** | 22 |
| **all** | 240 | fragment | 770 (83.1 %) | 186 | **188** | 22 |
| **all** | 240 | O1 gold | 926 (99.9 %) | 239 | **207** | 24 |

## Cross-tab — assertion all-hit × P5 answered (ungradable excluded, n=218/218/216)

| arm | all-hit & answered | **all-hit & NOT answered** | **not-all-hit & answered** | not-all-hit & NOT answered |
|---|---|---|---|---|
| default | 143 | **3** | **29** | 43 |
| fragment | 168 | **2** | **20** | 28 |
| O1 gold | 206 | **9** | **1** | 0 |

Off-diagonals, fragment vs default: **2** vs **3** (assertion says answer, pack cannot) and **20** vs **29** (pack
answers, assertion says not). Paired P5 Δ(fragment−default) = **+16** (b=20, c=4, exact McNemar p=0.0015); same pair
on assertions **+31 cases** (b=33, c=2, p=3.7e-8) ⇒ **one assertion all-hit gain ≈ 0.52 answerable cases**. O1 −
fragment: P5 +19 (p=1.6e-4) vs assertions +53. Controls (§4.5): empty 0/20, wrong-case 0/20, gold-saturated 19/20
(floor 19) — the grader is not "any item ⇒ answered".

## Grader vs human: 20 labelled cases, ONE rater (design wants 2 × 60)

4 per cohort, stratified all-hit / partial-hit / zero-hit on the fragment arm (`calibration/sample.json`, seed
20261129); labels `calibration/labels.csv`, stats `calibration/agreement.json`. Raw agreement **16/20 (80 %)**, Cohen
κ **0.55** (bootstrap 95 % 0.17–0.89), Gwet AC1 0.66 → **below §4's 0.70 gate**. Cells: both-answered 12, grader-only
4, rater-only **0**, neither 4. **All four disagreements are grader false positives**, one class: the pack holds a
*different* symbol with the same name (`complete` in the nushell test helper, `iter_to_vals` in a macro quote,
`get_name()` in the wrong function, an `into()` call outside `new`). By assertion state: all-hit **11/11 agree**
(every all-hit pack was judged answerable); assertion-miss 5/9, rater accepted **1/9**. No second rater was
available, so human–human κ — the ceiling that must be met *first* — is **not measured**; this is not a calibration
claim beyond these 20 cases.

4/4 sampled "not-all-hit & answered" cases were false positives, so the fragment reverse cell is estimated at **≈5 of
48** (18×¼ partial-hit + 0/5 zero-hit), not 20 (95 % CI 0–23, so not proof the cell is empty); 3 of the 4 false
positives are identical in the default arm and cancel in the paired Δ.

## Gaps in the frozen design (stated, not silently resolved)

1. **§3's "0/240 cases have none [entities]" is false**: 22/240 (all `v31`) name a file and prose only ("how are
   template tags split"); nothing in the question is declared by any delivered item, so v1 marks them `ungradable` and the v31 column rests on 10 cases — v1 grades *bound* questions only.
2. **Body threshold is template-driven** (`k=2` only when the question demands plural "key operations"); flat `k=2`
   fails complete one-statement bodies (gold `as_os_str`, `H3R01`) — it would measure the rubric, not the pack.
3. **`SURROUNDING`** ("how does the surrounding code…", 4 cases) has no entity by construction; it fails on all 4 gold
   packs. **`USE`** ("how is Y used") accepts *any* delivered call site — 2 of the 4 grader false positives.

Files: `p5-result.json`, `rubric-v1.md`, `rubric_v1.py`, `synth_o1.py`, `p5_grade.py`, `analysis.py`, `calibration/{sample.json,labels.csv,agreement.json}`; per-case `grades-*.jsonl` (720 rows) stay in `~/.cache/zvec-grep/p5-answer-level-20261129/`.
