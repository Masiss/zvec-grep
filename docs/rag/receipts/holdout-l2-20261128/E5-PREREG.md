# E5 — definition/aspect rank anchor (PREREG, frozen before running)

## Question

For questions that name no file, a gold fragment sits in the depth-200 pool at rank 38–698 while the
24 KiB budget is spent by rank ~20–60 (anchorless anatomy, 7/8 cases). Does an opt-in, bounded
**definition/aspect** relevance term move such fragments into the delivered head without a net loss?

## Change under test

`ZVEC_RAG_DEFINITION_ANCHOR=1` adds `anchor_bonus` to fragment relevance in `rank_fragments`:
`0.25 × 1.0|0.4` per question identifier whose definition site is in the fragment (specific = defined in
≤5 pool files), plus `0.15 × max(0, aspect_density − 0.30)`, capped at `0.60`. Off by default.

## Arms (same binary `a19ac3d8`, same env)

- `off`: no flag.
- `on`: `ZVEC_RAG_DEFINITION_ANCHOR=1`.

Env otherwise identical: frozen base environment + TES + answerability + `DIRECT_FILE_HEADERS=1`,
`--limit 50`, `--mode direct`, `--refresh off`, 24,576 B / 64 items.

## Population and metrics

- 19 exposed all-or-nothing cases (`wrongfile.json`) + the 240 exposed cases.
- Assertion hits via `run_quality.score(..., 'v3.1')`, per-case gains/losses, gold-file delivery.

## Frozen gates

- **POSITIVE** if `net(19) >= +8` and `loss(240) <= 3`.
- **NEGATIVE** if `net(19) <= +2`.
- **INCONCLUSIVE** otherwise.
- A positive result is then re-checked on the **L2 gate partition (40 cases)** and, only if it also holds
  there, on the untouched **20-case reserve**.

## Limits

Exposed cohorts; single run per arm; score proxies assertion coverage, not answer quality; no default
change (flag stays off); no promotion without the reserve check.

## Result (measured)

Same binary `a19ac3d8` for both arms, 240 exposed cases / 927 assertions, 0 errors:

| Arm | Hits |
|---|---:|
| off | 770 |
| on (`ZVEC_RAG_DEFINITION_ANCHOR=1`) | 774 |

- On the 19 all-or-nothing targets: **0 gained, 0 lost — not a single target moved.** Gate is NEGATIVE
  (`net(19) = 0 <= +2`).
- Whole set: +14 gained / −10 lost across 8 cases (`H1-HR18` +4, `H2-SR07` +4, `H3-TR11` +3, `v31-H3R03`
  +2, `B64-rust2` +1; losses `B64-rust26` −2, `v31-H3R10` −4, `H3-TR19` −4) = +4, i.e. noise with
  real losses on two four-assertion cases.
- Why: a bounded additive term (≤0.60) cannot lift a fragment at rank 449 past the crowd of fragments
  that share the same query terms; the boost also lifts competitors (every `main`/`arg`/`fmt` definition).
- Consequence: the L2 partition was **not** re-run (the prereg forbids it after a NEGATIVE), the reserve
  was not opened, and the code was reverted (`/tmp/e5-anchor.patch` keeps the rejected diff).

Baseline note: this binary also contains the ambiguous-stem fix, which costs 3 assertions on the exposed
set (773 → 770) while gaining 4 on L2 (120 → 124). Net across both populations: +1, with the loss class
removed.
