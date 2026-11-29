# E12 — recall depth 200 at the same 24 KiB (RECEIPT)

Run 2026-11-29. Prereg frozen before the arm: `E12-PREREG.md`, sha256
`11112f29e3abeaebfa7ea85126fca1240640c927cdab343f339eb6126eb8d002` (no text edited).

Binary `8330df64333a0818aed9ad86884669f2bf306aa908ff3a3135180e6cded11176`; no code was changed for
this arm — it is the `--limit` request parameter (50 → 200 per query group), everything else frozen
(`PREFLIGHT-v3.1` base env + TES + answerability + `DIRECT_FILE_HEADERS=1`, 24,576 B / 64 items,
`--mode direct --refresh off`). 240 cases, 0 errors.

## Verdict

**GATE MISSED ON ONE CRITERION, with a strong positive direction.**
`net(T19) = +15` (prereg ≥ +5 ✔), `gains 9 ≥ losses 4` ✔, `total = +30 ≥ 0` ✔ — but
`loss(other 221) = 4`, and the frozen gate requires `≤ 3`, so by the prereg this is **not POSITIVE**.

The prereg's ladder (`NEGATIVE` if net ≤ 0 / `INCONCLUSIVE` for +1..+4) does not cover this case at all:
a `+15` net with one case over the loss budget. Recording it as a **new, explicitly named outcome**
(`GATE_MISSED_ON_LOSS`) rather than bending it into an existing class, and adding the class to the ledger
rules so a future prereg cannot inherit the gap.

## Result

| | off (`--limit 50`) | on (`--limit 200`) | Δ |
|---|---|---|---|
| total hits (240) | 770 | **800** | **+30** |
| assertions | 927 | 927 | 0 |
| T19 (19 cases) | 9 | **24** | **+15** (5 cases improved, 0 lost) |
| other 221 | — | — | **9 gained (+26)**, 4 lost (−11) |
| median delivered bytes | 24,500 | 24,487 | −13 |
| cases over 24,576 B | 0 | **0** | — |
| median items | 40 | 39 | −1 |
| distinct files / pack (median) | 19 | 19 | 0 |
| wall / case | 2.28 s (clean probe) | 4.53 s median, 6.61 s mean (contended) | ≈ +82 % CPU, **0 extra tokens** |
| `items_cap_bound` cases (items == cap, bytes < cap) | — | **8** | instrumented for the first time |

T19 movement: `HR07 0→4`, `HC20 0→4`, `TR17 0→4`, `rust23 0→2`, `rust31 1→2`; the other 14 T19 cases are
flat. The off arm is byte-for-byte the frozen 24 KiB baseline and per-case identical to the stored E10/E11/E9b
off arms.

## Statistics (ledger rule 6)

Per-case paired difference: mean **+0.125**, 95 % bootstrap CI **[+0.021, +0.233]** (excludes 0),
`σ_diff = 0.84` ⇒ **MDE ≈ 36 hits over 240 cases**. The observed **+30 is just under its own MDE**, so the
total is *directionally consistent but not individually decisive*; the T19 block (+15 with zero T19 losses,
5/19 cases moving) is the part that exceeds its own dispersion.

## The four losses are window-level, not coverage-level

For each loss case the gold file is **still in the on-pack**; what changed is *which window* of it was
delivered:

| case | Δ | gold files in off / on | items off → on | files off → on |
|---|---|---|---|---|
| `v31/H3R10` | −4 | 2 / 2 | 38 → 38 | 13 → 13 |
| `v31/H3R13` | −3 | 1 / 1 | 37 → 38 | 15 → 15 |
| `B64/rust9` | −2 | 1 / 1 | 36 → 38 | 7 → 10 |
| `H1/HC18` | −2 | 1 / 1 | 27 → 26 | 21 → 18 |

So a "top-1 pin" (the Sweet Search correction) would **not** address these four: nothing was displaced at
file level. They are the local-choice problem E11 attacked, now visible as collateral of a wider pool.
That is the direct justification for the next arm instead of a pin.

## Harness defect found and corrected (disclose, do not hide)

The ad-hoc runner I wrote for this arm recorded `bytes/items/files/sha` but **did not score hits**, so the
first reading of `RESULTS.json` was `on = 0 hits` — an artifact of the runner, not a result. The packs were
rescored offline with `run_quality.score` (same scorer as the frozen harness) and the figures above come
from the rescore (`arm-on/RESULTS-scored.json`). The fix lane
(`~/.cache/zvec-grep/fix-budget-instrumentation-20261129/`) must make a durable in-repo harness reproduce
exactly `770 → 800, net(T19) +15, 4 losses / 9 gains`, and the depth-200 completion of that check is a
required deliverable of that lane, not of this receipt.

## What this establishes

1. **The list is a lever after all** — the first arm in the whole programme with a T19 gain above its gate
   (+15 vs +5) and no T19 loss. Delivered tokens are unchanged, so this is the cheap kind of win.
2. The gain is carried by 5 T19 cases going from 0 to full; the collateral is 4 cases losing 2–4 hits via
   window substitutions inside a file that stays in the pack.
3. Depth 200 is **not free**: ≈ +82 % CPU per request (2.28 → 4.53 s median on this host, contended runs
   higher). That is a product decision, not a gate.
4. `items_cap_bound` fires in 8/240 delivered requests — the E12 instrumentation found the HR04-class waste
   in the wild, not only in one probe.

## Not done, and why

- `NODRIFT` against the frozen packs is **not applicable** to the `on` arm (it changes delivery by design);
  the applicability rule was frozen in the prereg. The default path is unchanged: no code changed, and the
  off arm reproduces the baseline per case.
- **L2 gate partition: not yet run.** It is the natural next check and the only transfer instrument that is
  not the reserve; it must be run as an explicitly exploratory check of this arm, labelled as such, because
  the frozen gate did not pass.
- The **20-case reserve stays closed**.
- No default change, nothing pushed.

## Files

`E12-PREREG.md` · `sha256.txt` · `arm-on/RESULTS.json` (raw runner output, no hits) ·
`arm-on/RESULTS-scored.json` (authoritative hits) · `arm-on/*/pack.json` (240 packs, cache only) ·
`run.log`

## Parent correction, 2026-11-29 (after the fix-lane harness re-measured)

The table's item medians were taken from my ad-hoc runner's summary (42 / 41). Recounted directly from
the 240 pack directories by both the parent and the durable harness (`rust/scripts/rag-arm.py --rescore`,
see `receipts/fix-budget-instrumentation-20261129/RESULTS-e12-rescore.json`): **off 40, on 39**, bytes
medians 24,500 / 24,487. Everything else in the table — hits 770 → 800, net(T19) +15, 9 gains / 4 losses,
CI, σ, MDE, latency — is unchanged and reproduced exactly by the harness.
