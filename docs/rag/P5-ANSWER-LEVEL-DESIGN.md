# P5 — answer-level evaluation harness (design)
Design only: nothing implemented, no model called, no code changed. §8 lists what I measured; prior numbers cite `RESULTS-SUMMARY-20261129.md`/receipts.

## 1. The question
P5 decides one thing:

> Over the same 240 frozen cases, does arm B leave the question **answerable from the delivered pack alone** in more cases than arm A, by more than the
> instrument's own noise, without regression on L2?

Two decisions it must not be able to make:
1. **It must not choose what to select.** The grader never sees `source_refs`, gold spans or `answer_key` (hand labellers do), and no per-case P5 error may
   become a selection rule: what P5 errors teach is a population-level hypothesis, preregistered and tested L2-first. Otherwise P5 becomes a 240-item gold map
   for the selector — what `run_quality.py` already is — and selection is tuned on the bytes it is graded against.
2. **It must not reorder.** The judge returns sufficiency plus one verbatim quote — never a ranking, a "best items" list or per-item scores.
   `first_support_item` is derived by the harness from the verified quote's item index: a diagnostic field, never the metric. Pure-reordering arms are
   therefore invisible to the primary metric by construction (§6); that is deliberate and must not be "fixed" by letting the judge pick.

## 2. Unit and metric
**Unit graded:** one case's *delivered pack* — not an assertion, not generated answer text (there is no generator).
**"Answered", operationally:** a grader reading only question + pack (items in delivery order, `path:lines` headers, no gold) can state a *complete* answer
where (a) every clause of the question is addressed, (b) every supporting statement is quotable verbatim from one delivered item, (c) nothing outside the pack
is needed. Related-but-incomplete = **partial** (reported, not answered). Scale 2/1/0; primary = 2.
**Metric:** `A = #{answered}` of 240 as a proportion with Wilson 95 % CI, but **decisions use the paired Δ**: paired bootstrap (10 000 resamples, seed
20261129), exact McNemar `b`/`c`, `MDE = 43.4·σ_diff` over 240 cases — the conventions of `receipts/statistics-20261129.md`. The marginal CI is not a decision
statistic (one case = 0.42 %; at `A≈186/240` Wilson is ≈ ±5 pts). 186/240 cases are all-hit today, i.e. 77 % of the assertion metric's own ceiling.
**Why assertion coverage and P5 disagree, in both directions** (numbers from the frozen runs):

| direction | evidence |
|---|---|
| count **up**, answers flat | **E12** depth 200: 770 → 800 hits, `net(T19) +15`, yet L2 stayed 124 → 124 (1 gain / 1 loss) with 240/240 packs changed: +30 hits bought 0 answers. |
| count **down**, pack better | **E17** early stop: 770 → **764** hits but precision 2.77 → **3.24 %** (+17 % rel.), slivers 2 522 → 1 764. A count cannot separate "removed dead bytes" from "removed a real answer" (`H1/HR16`, `H2/SR15`). |
| hit ≠ answer present | **71 of 770** hit needles (9.2 %) sit in only *partly* delivered gold spans, and **15** of the 186 all-hit cases have ≥1 such span: the needle is in the pack, the enclosing answer is clipped. |
| needle ≠ answer | 2–9 needles per case (33×2, 181×4): "3 of 4" and "1 of 1" are not commensurable, and 6 of the 54 failing cases fail by exactly one needle. |

## 3. Grader choice
| | A. deterministic extractive rubric | B. small local LLM judge | C. hosted judge |
|---|---|---|---|
| calls / 240 | 0 | 240 (+3 repeats) | 240 (+3 repeats) |
| tokens / pass | 0 | 1.85 M in, ~36 k out | 1.85 M in, ~36 k out |
| wall / pass | **< 1 min** (measured, §8) | *unmeasured*; 0.6–2.6 h **est.** | 20–60 min **est.** |
| marginal $ / pass | **0** | 0 | **$0.11** gpt-5-nano / **$0.55** gpt-5-mini / **$0.84** gpt-4.1-mini / **$4.2** gpt-4.1, batch −50 % (`developers.openai.com/api/docs/pricing`, read 2026-11-29) |
| variance | **0**, bit-identical | 2–5 % of cases flip even at T=0 (**est.**) | same, plus silent snapshot change |
| reproducibility | rubric sha256 + code sha | llama.cpp commit + GGUF sha256 + seed | pinned snapshot + prompt sha (fragile) |
| bias | **construct**: only shapes its templates describe; strict on multi-clause questions; blind to paraphrase and cross-item synthesis; gameable if tuned | **leniency** (topic presence ⇒ answered), 8 k-context degradation, lexical-overlap circularity with the selector's own signal | same + **contamination** (`clap_builder` is public code) + **export** of product C# source |

**A — extractive "answer-unit rule".** Parse entities from the question (0/240 cases have none); answered iff for **every** named entity/file one
delivered item holds its declaration *and* the body statements using the named inputs/relation: *what does X do with its inputs* → declaration + ≥1
statement per named input; *how does X work / key operations* → declaration + ≥2 body statements; *how is Y used* → the call site. **B — small local
LLM** (3–4 B, Q4, llama.cpp) is not runnable today: no `ollama`/`llama.cpp`/`torch`, 20 cores, 15 GB RAM (13 used), no GPU (§8) — needs an install, ~5 GB
headroom and a 10-case pilot to cost it. **C — hosted** is cheap but blocked by export (1.85 M tokens of product `Services/HRIS/…` source) and contamination.

**Recommend v1 = A**: the only option that is free, export-free, exactly reproducible and runnable this week, and it grades *answer units*, not gold bytes.
Switch to **B** if A's κ < 0.70 (§4) or if A saturates (> 90 % or < 10 % answered); to **C** if B cannot be installed within a day *and* the owner approves
exporting the C# cohort (Rust-only judging would not represent the 240).

## 4. Calibration
1. **Subset:** 60 of the exposed 240 — 5 cohorts × 12, and inside each 20 all-hit / 20 partial / 20 zero-hit cases of the current arm, so labels cover the
   region where arms actually move.
2. **Labelling:** two raters, all 60 (≈3 h each; the second rater gives the human ceiling). They see question + pack + `answer_key`, learn the arm only after
   labelling, record level + quote. A 0-vs-2 disagreement gets a third pass, else level 1; level 1 under both arms is a tie, not a loss.
3. **Agreement:** Cohen's κ on the binary with bootstrap CI, Gwet's AC1 (skewed marginals deflate κ), raw and per-cohort agreement.
4. **Thresholds:** human–human **κ ≥ 0.70** first — if two people cannot agree, "answered" is undefined and §2 is revised before any grader is judged. Then
   grader–human **κ ≥ 0.70** (this is Y, §7). On failure: revise the rubric, re-label 20 *fresh* cases, at most twice, then burn the version.
5. **Instrument controls** (gold allowed: they can only fail the instrument): 20 empty packs (expect 0), 20 wrong-case packs (expect 0), 20 gold-saturated
   packs (expect ≥ 19, ceiling).
6. **When grader and assertion metric disagree, the calibrated grader wins** — assertion coverage is a proxy with a documented non-transfer record (E12; the
   `+19/+16/+36` exposed gains that died on L2). The count stays a **tripwire that can only veto**: `ARM_INVALID` if net hits ≤ −12 while P5 net gain ≤ 3, or
   if a case loses both `answered` and hits.

## 5. Minimal v1 (this week)
Grade the two existing pack sets — `profile-baseline-20261129/arm-fragment` (770 hits) and `arm-default` (645) — a pair with a **known large difference** (36
losses / 1 gain, total −125). If P5 cannot separate 770 from 645 it is broken; if it separates them by ~30 cases it has resolution where arms live.

| step | model calls | tokens | wall | $ |
|---|---|---|---|---|
| rubric v1 over 480 packs (2 arms × 240) | 0 | 0 | ~1 min | 0 |
| 60 hand labels × 2 raters | 0 | 0 | ~3 h/rater | 0 |
| agreement + paired analysis | 0 | 0 | minutes | 0 |
| *optional* hosted cross-check, 60 cases | 60 | 0.49 M in | ~5 min | $0.03 (nano) … $1.05 (gpt-4.1), needs export approval |

Artifacts — data in `~/.cache/zvec-grep/p5-answer-level-20261129/`: `p5-config.json` (rubric/prompt sha256), `rubric-v1.md`, `grades/<arm>/<case_id>.json`,
`grades-<arm>.jsonl`, `scores-<arm>.json`, `paired-fragment-default.json`, `calibration/labels.csv`, `calibration/agreement.json`, `REPORT.md`; receipt
`docs/rag/receipts/p5-answer-level-v1-20261129/RECEIPT.md`. v1 buys a validated number, an MDE and a self-flip rate — no product claim.

## 6. What P5 will not tell you
1. **Not answer quality.** It grades evidence sufficiency, not a generated answer: there is no generator, so "can the pack answer" is the strongest claim the
   system supports today.
2. **Not order.** Phase D MMR / file-diversity arms are byte-identical sets (`BORROW-CHECK.md`), so `Δ_A = 0` by construction. Order needs its own instrument
   (declared secondary `answered@8 KiB`-prefix, or a position-sensitivity harness); do not retrofit.
3. **Not small effects.** MDE ≈ 9 cases at 10 discordant pairs, ≈15 at 30. E11 moved 1 case, E14 1, E17 2 — below any instrument's floor at n=240. Arms must
   aim at ≥10 cases; an arm expected to move 1–3 should not be run.
4. **Not much from L2.** The gate partition is at 124/132 (94 %): it can veto a regression, barely show a gain (−1 case = −2.5 pts).
5. **Not transfer.** All 240 cases name an identifier and 143 a file — a template-specific benefit — and E1–E19 were all measured on this exposed
   cohort (family-wise risk). Prereg + L2 stay mandatory.

**Risk register.** *Judge drift* → pin snapshot/commit, record the serving `model_version`, re-run the 60 labelled cases on any pin change. *Prompt
sensitivity* → freeze the rubric sha, 20-case wording ablation, never edit mid-arm. *Tuning against P5* → prereg before grading, hold 30 of the 60 calibration
cases unopened until the decision, L2 one-shot, burn after two rubric iterations. *Contamination* → a verbatim, substring-checked quote stops a judge
"remembering" `clap_builder`. *Label drift* → the 60 labels are frozen with a sha and reused across arms.

## 7. Decision gate
Preregistered before grading, with rubric sha, arm env and analysis frozen.
**How X and Y are set — from the calibration run, not from taste.** (1) From the v1 fidelity run take `D = b + c` and `σ_diff`; `X := max( ceil(43.4·σ_diff), 8 )`,
where 8 is the smallest net Δ exact McNemar calls at `p < 0.05` for `D` ≈ 10–16 (9/1 → 0.021, 10/2 → 0.039; at D=16 the floor is 10). (2) `Y := max(0.60, κ̂ −
½·CI width)` from the 60-case calibration — the lower confidence bound on grader agreement, floored at 0.60.

**Accept B over A iff all four hold:** (i) `Δ_A ≥ X`; (ii) exact McNemar `p < 0.05` with `b > c`; (iii) a run-time 30-case spot check reaches `κ ≥ Y` with
quote-verified ≥ 99 %; (iv) one L2 opening gives hits ≥ 124 **and** `Δ_A(L2) ≥ −1 case`, §4.6's tripwire unfired. **Reject/close** on `Δ_A ≤ 0` at the
preregistered dose, or on (i)+(ii) passing while L2 regresses — the E12 signature: exposed-cohort gain, non-transferable.

## 8. Measured inputs (this session, read-only)
| input | value | how |
|---|---|---|
| cases / assertions | 240 (32+64+48+48+48) / 927; 2–9 needles per case | five frozen benchmark JSONs |
| pack tokens / case | mean **7 697**, p50 7 870, p90 8 951, max 10 995; **1 847 161** total | `count_tokens_full` + `tokenizer.json`, `[path:lines]`+content, 240 packs |
| pack corpus / speed | 9 756 items, 5.82 MB text, 11 MB JSON; load **0.06 s**, regex slot scan **0.21 s**; retrieval 1.383 s/case fragment (5.5 min/240), 0.742 s/case default | `arm-fragment` packs, `arm-{fragment,default}.log` |
| current outcome | 770/927 hits, **186/240** all-hit, 54 fail (6 by one needle) | `arm-fragment/RESULTS.json` |
| clipped answers | 71/770 hits (9.2 %) in partly delivered spans; 15 of 186 all-hit cases | recomputed from packs + gold spans |
| answer-unit pilot | 75/240 strict, 216/240 any-identifier (crude regex) | **feasibility only, not a result** |
| L2 gate / host | 124/132 on 40 cases; 20 cores, 15 GB RAM (13 used), no GPU, no ollama/llama.cpp/torch | `EVAL-RESULTS.md`, `nproc`/`free` |
