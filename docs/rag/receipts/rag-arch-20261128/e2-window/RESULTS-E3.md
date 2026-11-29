# E3/E4 — anchored delivery size (measured)

Baseline arm D = E2 `runs-D` (window 1024, binary `332826d0`, frozen env + TES + answerability +
`DIRECT_FILE_HEADERS=1`, `--limit 50`, 24,576 B / 64 items). All arms differ only in
`ZVEC_RAG_DIRECT_WINDOW_BYTES`.

| Window | Assertion hits (240) | Gained | Lost | Net | Cases changed | Gate |
|---|---:|---:|---:|---:|---:|---|
| 1024 (baseline) | 773 | — | — | — | — | — |
| 2048 | 789 | 16 | 0 | **+16** | 6 | POSITIVE |
| 4096 | 809 | 41 | 5 | **+36** | 14 | INCONCLUSIVE (loss 5 > 3) |
| 4096 + "no other delivered region" guard | 786 | 13 | 0 | +13 | 4 | POSITIVE but dominated |

Loss detail at 4096: `v31/H3C04` −5. Cause verified in the packs: the anchored file
(`EmailTaskCommand.cs`) already had three other delivered regions in the 1024 pack; the 4 KiB window
replaced the 1 KiB one, consumed 3 KiB more of the fixed budget and pushed out the item that held the
asserted lines. This is displacement, not retrieval.

Guard result: shrinking the widened window whenever the file already had a delivered region prevented
that loss but also removed 28 of the 41 gained assertions, so it is strictly worse than simply using
2048. Guard reverted; the knob keeps the 1024 default.

**Qualified settings (opt-in, no default change):** 2048 = +16 with zero losses; 4096 = +36 with one
5-assertion loss. Neither is promoted; promotion needs a fresh holdout and an owner decision.
