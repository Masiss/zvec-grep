# E3 — anchored delivery size (PREREG, frozen before running)

**Question:** E1b delivered the gold file for 9/19 target cases but only 3 of them scored; the 1 KiB
window around the declaration misses the asserted lines. Does widening the anchored window to 4 KiB
convert those cases without a net loss at the unchanged 24,576 B / 64 item pack budget?

**Change under test (opt-in only):** `ZVEC_RAG_DIRECT_WINDOW_BYTES` (clamped 256..12288; default 1024,
so unset behaviour is unchanged).

**Arms:** D = E2 `runs-D` (binary `332826d0`, window 1024, same env; reused as the paired baseline) vs
S = binary `a8ee380d` with `ZVEC_RAG_DIRECT_WINDOW_BYTES=4096`. Everything else identical:
frozen base env + TES + answerability + `DIRECT_FILE_HEADERS=1`, `--limit 50`, `--mode direct`,
`--refresh off`.

**Metrics:** assertion hits (240), gold-file delivery, per-case gains/losses, pack bytes.

**Frozen gates:** POSITIVE if net(S − D) >= +5 with losses <= 3; NEGATIVE if net <= +1;
INCONCLUSIVE otherwise.

**Limits:** exposed cohorts; reusing the D receipts is valid because the scorer, corpora and env are
identical, but it means the comparison is not a fresh two-arm run; no promotion, no default change.
