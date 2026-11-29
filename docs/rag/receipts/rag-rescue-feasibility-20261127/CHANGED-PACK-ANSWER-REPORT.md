# Blind answer check for changed packs (TES vs selector) and stop decision

## Which 11 packs

No receipt in this workspace records exactly “11 changed packs on B64”. The 11 used here are the union of saved selector decisions: 4 final blind_v4 cases on v3.1 (`H3R11,H3C02,H3C03,H3C06`), 2 earlier blind_v3-draft cases on v3.1 (`H3R16,H3C11`), and 5 blind_v4 cases on v2.1 (`H2R14,H2R15,H2C10,H2C15,H2C16`). Frozen in `changed-answer-inputs/MANIFEST.json`. No rule was edited.

## Blind grading (two graders, A/B shuffled, gold joined only after answering)

Answer model `deepseek/deepseek-flash`, fixed prompt/budget; graders `deepseek/deepseek-flash` and `openai-codex/gpt-5.6-luna`. `changed-answer-results.json` SHA `03bcf5e8…`.

| Case | File hint | Consensus answer result | Assertion delta |
|---|---|---|---:|
| H3R11 | yes | tie | 0 |
| H3C02 | yes | tie | 0 |
| H3C03 | yes | tie | 0 |
| H3C06 | yes | tie | 0 |
| H3R16 | no | **CHANGED better**, +assertion 2, no loss | 0 |
| H3C11 | yes | **TES better**, CHANGED lost assertion 8 | 0 |
| H2R14 | no | tie | 0 |
| H2R15 | yes | tie | 0 |
| H2C10 | yes | grader disagreement (g1 TES better, g2 tie) | 0 |
| H2C15 | yes | grader disagreement (g1 CHANGED better, g2 tie) | 0 |
| H2C16 | yes | **CHANGED better**, +assertions 5,8, no loss | 0 |

Answer to the first question: **2 of 11** cases are truly better without losing a correct point (`H3R16` no-file, `H2C16` file-hint). Six are tied, one is worse (`H3C11`), and two have grader disagreement. **All 11 have zero assertion delta**, confirming that unchanged score is not equivalent to unchanged answer — including the six tied no-gain packs that were explicitly graded.

## Independent confirmation

`CONFIRM-BLINDV4-FROZEN.json` SHA `e1ced9d0…`: 6 file-hint cases from v4.1 and 5 no-file cases from v2.1, frozen by sha256(case_id), excluding already-graded/design cases. blind_v4 was run unchanged: **it abstained on all 11**, so TES and “CHANGED” packs have identical item multisets (only ordering differs). Results `confirm-blindv4-results.json` SHA `27ed877f…`:

- file-hint: one pair gain (`H4C01`), zero losses; not attributable to the selector because the evidence was identical.
- no-file: zero consensus gains, one apparent loss (`H2R12`); likewise ordering/sampling noise, not an evidence change.

Therefore the earlier gains did **not** repeat as a selector effect. Per the stop rule: **stop blind_v4 as a replacement for TES**. At most one could argue for a narrow file-hint fallback, but this confirmation produced no actual changed pack in that group, so there is no support even for a scoped fallback.

## Remaining hard cases — three distinct layers, not one fix

| Layer | Evidence | Action |
|---|---|---|
| Index / discovery-extraction | H3R10: two `clap_complete/src/env/*.rs` files excluded by default-ignore discovery; fixed only in the external v3.1 corpus erratum | Fix discovery/extraction defaults or manifest policy; do not touch selector |
| Recall / candidate pool | H3R15, H3R16 (and H3C03 indices 1,2,3): no covering fragment in the trace pool although the source is indexed | Fix recall/candidate generation; no schema change, no selector tuning |
| Pack / selector | H3R03, H3R09, H3C05, H3C09, H3C11 (and H3C03 indices 0,4,5): useful fragment exists in pool but pack omits it | Selector work only; blind_v4 failed here and is now stopped |

Keep these as separate work items; do not bundle them into one “index fix”.

No engine/source/index/model/daemon/TES change; no port; worktree still at `3178c8f` with the two pre-existing untracked plan docs.
