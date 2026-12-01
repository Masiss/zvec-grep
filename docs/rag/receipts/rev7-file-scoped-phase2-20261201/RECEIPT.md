# Rev7 file-scoped FTS, phase 2 — gate verdict

**2026-12-01.** Real engine run, 240 frozen cases, fragment profile, `--limit 50`, 24 KiB / 64 item.
Treatment: up to 2 shortlisted files × 4 new FTS fragments inserted before fusion. Verdict:
**SIGNAL_MET, positive.**

| gate | result |
|---|---|
| C0 parity (treatment off reproduces the frozen baseline) | **PASS** — 240/240 packs identical byte-for-byte, no missing case |
| C1 provenance (`raw` stage unchanged by the work) | **PASS** — 98 000 `raw` rows, 0 added, 0 removed, 0 changed; the 846 new candidate rows exist only as `file_scoped_v1` rows |
| C2 work bounds (≤2 files, 1 call per file, ≤200 rows, ≤4 admissions per file, ≤8 total) | **PASS** — 240/240 requests shortlisted exactly 2 files, 480 calls, `returned_max` 200, 0 violations, 0 zero-shortlist requests |
| C3 delivery (≤24 576 B, ≤64 items, no gaps, status OK) | **PASS** — max delivered bytes **24 576**, max items **64**, no gap, no non-OK status, item sum equals union |
| C4 signal floor (`G_new ≥ 990 B`) | **PASS** — **G_new 1 699 B** |

## What moved

| quantity | off | on | Δ |
|---|---:|---:|---:|
| assertion hits / 927 | 770 | **782** | **+12** |
| full spans / 301 | 229 | **235** | **+6** |
| integrity errors | 0 | 0 | 0 |

Byte attribution against gold, same coordinates as the waterfall receipt:
`G_new 1 699`, `G_lost 0`, `G_net +1 699`; of the new bytes, **1 663 were absent from the old
candidate pool** and 36 were already reachable. 7 cases carry all the gain; 0 cases lose gold.

Displacement is real even though the net is positive: **73 items entered, 85 items left** the pack,
and 31 825 `context_group_items` rows changed rank order while 0 changed substantively — the arm
re-orders far more than it adds.

## Reading limits

- The 240 cases are **exposed**; this is not a transfer or product claim, and no answer-quality
  (P5) claim follows.
- `G_new` is a byte-union over gold spans, not a span count. +6 full spans is the span-level view of
  the same run and is the smaller number; do not quote 1 699 B as if it were 1 699 B of answered text.
- Item churn (73 in / 85 out) exceeds the assertion gain, so "the pack got better" is not a licence
  to assume nothing was displaced harmfully; the guard is `G_lost = 0` on these cases only.

## Provenance

| item | value |
|---|---|
| prereg | `~/.cache/zvec-grep/rev7-file-scoped-live-20261201/phase2/prereg/PREREG-PHASE2-AUTHORIZED-20261201.md` (`22f3856d…`) |
| binary | `.../phase2/bin/zg-file-scoped-phase2` (`6dc3312c…`) |
| arms | `.../phase2/arms/{off,on}` — 240 cases each, 0 errors, wall 396,7 s / 404,5 s |
| analysis | `~/.cache/zvec-grep/rev7-phase2-verdict-20261201/analyze.py` (`a00cec42…`), `result.json` (`21965e8d…`), wall 16,0 s, peak RSS 67 MB |
| parent spot-check | top 3 displaced cases recomputed from dumps: `B64-csharp31` 36/0/0, `B64-rust13` 130/0/130, `B64-rust7` 196/0/196 — identical to the reported values |

The gate analysis ran as a delegated worker over `result.json`; the parent re-derived
the three largest displacement numbers independently and confirmed the off-arm control (770 hits /
229 full spans) matches the frozen baseline before accepting the verdict.
