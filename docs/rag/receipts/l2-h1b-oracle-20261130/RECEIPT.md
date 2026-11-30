# L2/h1b — oracle override with the corrected denominator (RECEIPT)

2026-11-30. Prereg: `l2-h1-oracle-20261130/H1B-PREREG.md` @ `c11b5dd0` (main). **Verdict: POSITIVE — 11 066 B recovered of the frozen
16 617 B material residue (66,6 %), dose 15/15 (100 %), control reproduced exactly.** Code committed (test-only).

## Instrument and binaries

- Same patch as h1 (`l2-h1-oracle.patch`, re-applied): `ZVEC_RAG_ORACLE_SPANS` inside the `utility` closure of
  `baseline_select`, compiled only under `--features oracle-override`. Unit test: 43 passed (see `unit-test.log`).
- Product binary `5acec016…` sha-identical before and after the build and the run (`driver.log`).
- Arm binary `8c2bcf78cd8a7fe0…` built into a **separate** target dir (`l2-h1b-oracle-20261130/target`, fresh build
  2 m 10 s, `ORT_DYLIB_PATH` set so build-time ONNX preparation is skipped as in h1); its sha differs from h1's
  `545b11b1…` (fresh target dir) and behaviour is pinned by the byte-identical control.

## Denominator — stated before the run, from the window classifier

`fate-window.py` window map (e13 `ranked` `fragment_range`) re-run and byte-identical to the 01:46 map
(`rows sha256 2b770442…`): d50 `full 240 / outside-slice 17 / in-ceiling 16 / no-window 28`. Material = orderable
class with loss > 26 B (near-miss ceiling): **16 spans / 16 617 B / 15 cases**, outside-slice 12, in-ceiling 4.
Classifier row for the excluded case: `H3-TC22 no-window lost 472 a=3482 b=3954` — excluded by class, not by hand.

## Control (`arm-off`, 240 cases, `--limit 50`, PREFLIGHT-v3.1 + ARM_ENV)

**240/240 packs byte-identical** to `profile-baseline-20261129/arm-fragment`; **770 hits / 927 assertions**; 0 errors.

## Dose

**15/15 cases differ = 100 %** (gate ≥ 95 %); the only material-adjacent non-differing case, `H3-TC22`, is `no-window` and excluded.

## Decision — gold bytes against the frozen 16 617 B

Delivered residue 16 620 B off (pack basis; `H1-HC21` is 3 B wider than the classifier range) → 5 554 B on;
**recovered 11 066 B = 66,6 % ≥ 8 309 B (50 %) ⇒ POSITIVE**, above the 25 % NEGATIVE line by 6 912 B.
**12/16 material spans fully recovered**, 3 improved, 0 worsened; `H1-HC21`'s span is unchanged although its pack
differs. Hits 770 → 835; full spans in the delivered packs 229 → 256.

## P5 — provisional, κ 0,55 (never used to accept the arm)

Level 2: **188 → 196 of 218 gradable** (+8, 0 losses: `B64-rust1`, `B64-rust14`, `B64-rust18`, `B64-csharp30`, `H1-HR21`,
`H2-SR07`, `H2-SR24`, `H3-TC15`); +8 vs this grader's own noise at κ 0,55 is not established.

## Cost

Wall mean 1,619 → 1,594 s (ratio 0,985, no regression); delivered bytes median 24 500 → 24 507, max 24 576 both.
Host: load 8,77 at start (leftover `flag-ablation-20261129` arm); both h1b arms ran under that contention.

## State

Instrument commit + this receipt on `work/recover-rag-evidence-20261126`; artifacts in
`~/.cache/zvec-grep/l2-h1b-oracle-20261130/` (`denominator.json`, `analysis.json`, `h1b.json`, packs).

## ERRATA (same night, before acceptance) — verdict downgraded POSITIVE → INERT

The residue denominator was computed from `context_selected` ranges, which are **pre-clip**; the pack clips later items
against earlier ones. Recomputed with delivered coverage from `pack.json` and reachability from candidate windows
(`fate-v3.py`, `receipts/fate-trace-20261129/fate-v3.json`):

| class | spans | lost bytes |
|---|---|---|
| full | **229** (was 240) | 0 |
| outside-slice | 27 | 21 037 |
| in-ceiling | 16 | 16 086 |
| no-window | 29 | 13 793 |

**Material residue at depth 50: 33 spans / 37 055 B over 30 cases** — not 16 spans / 16 617 B. The recovery measured here
(**11 066 B / 12 spans**) is unchanged, because it was computed from packs; against the corrected residue it is **29,9 %**,
inside the frozen **INERT** band (25–50 %). The POSITIVE line (8 309 B = 50 % of 16 617 B) inherited the bad denominator and
cannot stand.

What the run still establishes: the instrument works (control 240/240 byte-identical; dose 15/15), and **ordering knowledge
recovers only ~30 % of the real material residue**. The other ~26 KB is unreachable by re-ordering the same candidates ⇒
layer 3 (budget/clipping), not a better scorer.

## ERRATA 2 — verdict is ARM_INVALID, not INERT

The 16 617 B denominator and its 8 309 B POSITIVE cutoff were derived from a classifier that used entity ranges, not
`content_range`/packed delivery. The measurement gate is invalid. **Do not substitute a corrected denominator after the
run and call the result INERT**; the preregistered threshold is no longer valid. Verdict: **ARM_INVALID**. The 11 066 B
recovery, dose 15/15 and P5 188→196 remain exploratory. A fresh preregistration and run would be required after the
correct denominator is recomputed and frozen.
