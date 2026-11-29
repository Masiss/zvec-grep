# E2 — anchored window selection (PREREG, frozen before running)

**Date:** 2026-11-28 · **Status:** preregistered

## Question

After E1b made the anchored path reachable, 6 of the 9 delivered gold files still scored **0** because the
window always started at the file's declaration and therefore missed the asserted lines. Does choosing the
window *inside the anchored file* by the question's identifiers convert those cases without a net loss?

## Change under test (single mechanism, opt-in path only)

`densest_window_start`: candidate starts are line starts of occurrences of the question's identifiers
(lowercased, ≥ 4 chars, excluding the file stem). A candidate wins only when its 1 KiB region covers at least
**two** of those identifiers and strictly more than the declaration region. Budget, cap, verification and
ordering are unchanged; nothing outside `ZVEC_RAG_DIRECT_FILE_HEADERS=1` is affected.

## Arms

| Arm | Binary | Window policy |
|---|---|---|
| D | `332826d0…` (E1b build) | declaration, then 1 KiB |
| W | this build | densest identifier region, else declaration |

Both arms: frozen base env + `ZVEC_RAG_TARGETED_EVIDENCE=1` + `ZVEC_RAG_ANSWERABILITY_RESERVE=1`
+ `ZVEC_RAG_DIRECT_FILE_HEADERS=1`, `--limit 50`, `--mode direct`, `--refresh off`, 24,576 B / 64 items.

## Population and metrics

- 240 regression cases (v3.1 32, B64 96, H1 48, H2 64, H3 48) scored with `run_quality.score(..., 'v3.1')`.
- The 19 all-or-nothing cases, plus the 6 delivered-but-zero-hit cases called out separately.
- Metric: assertion hits per arm, per-case gains/losses, gold-file delivery.

## Frozen gates

- **POSITIVE** if `net(W − D) >= +5` on the 240 and losses ≤ 3.
- **NEGATIVE** if `net <= +1`.
- **INCONCLUSIVE** otherwise.

## Limits

Exposed cohorts (regression evidence, not fresh validation); all-or-nothing case scoring is diagnostic, not
answer quality; no promotion, no default change, no reindex.
