# E10 — per-file cap at constant bytes (PREREG, frozen before code)

Frozen 2026-11-29 by the parent session, before implementing the flag. sha256 recorded with the receipt.

## Question

The pack is depth-first by rank with no per-file limit: 19 distinct files per pack, but 8 windows on the
busiest file (p90 14, max 43), so a few files take 20–35 % of the bytes. A per-file cap was measured
negative **on the R4 cohort** (R4b `0c9ba7ed`: 0/4 spans recovered, 0.2778 vs 0.4167) and the interactive
round found fair-share *binding the first span* (0.4028/0.2778) while an oracle under the same caps still
reached 19/25 — i.e. on that population the cap was not the constraint. It has **never** been measured on
the 240 exposed RAG cases. Question: at **constant delivered bytes**, does moving windows off the busiest
files onto further distinct files change assertion hits on the 240 / T19?

## Why "constant bytes" is part of the hypothesis, not a detail

A plain cap-2 would evict 13.0 of 40.6 items and 6,612 B (27.3 %) per pack, while `--limit 50` leaves only
~9 candidates behind the prefix (`~/.cache/zvec-grep/e10-per-file-cap-20261129/PRIOR-EVIDENCE.md`). A
shrunk pack is a **parameter failure**, indistinguishable from "the cap hurt retrieval". So the arm must
reallocate the freed bytes, not drop them, or it cannot answer the question.

## Change under test

`ZVEC_RAG_PER_FILE_CAP=<N>` (integer, default **unset = off**; `N >= 1`; unparsable or `0` disables with a
warning, same strict-value convention as every other switch). Same seam as E11 v3: after every
selector/overlay and before the single request-budget choke point, only on the rendered-items surface.

1. **Cap.** Group delivered items by `relative_path`, order by rank, keep the first `N`, drop the rest
   (count them; do not silently delete).
2. **Refill.** Walk the candidate pool (`group_items` flattened, global rank order, skipping anything
   already delivered by `(relative_path, content_range)`) and admit candidates whose file has `< N`
   delivered windows and whose bytes fit the remaining budget. Stop when the budget (24,576 B / 64 items)
   is full or the pool is exhausted. Refill never admits a window the cap would immediately evict.
3. **Budget.** 24,576 B / 64 items stays the only budget owner; total delivered bytes must not exceed it.
   Delivered ranges are still re-verified afterwards.
4. Not in this arm: density choice (E11), body coalescing (E7), eviction scoring or an objective function
   (E9b), any change to ranking (`rank_fragments` untouched), any change to recall depth.

## Arms (same binary sha256)

- `off`: no flag (the frozen 24 KiB baseline).
- `on`: `ZVEC_RAG_PER_FILE_CAP=2`.

Env otherwise identical to E11/E8/E9c: frozen `PREFLIGHT-v3.1` base environment + TES + answerability +
`DIRECT_FILE_HEADERS=1`, `--limit 50 --mode direct --refresh off`.

## Population and metrics

- 19 exposed all-or-nothing cases (`wrongfile.json`) + the 240 exposed cases via
  `rag-arch-20261128/e2-window/run_arm.py`; assertion hits via `run_quality.score(...,'v3.1')`.
- **Mandatory instrumentation** per case: distinct files delivered, windows per file (max), pieces dropped
  by the cap, dropped bytes, refill candidates available, pieces admitted, bytes before/after, and whether
  the cap bound at all.

## Frozen gates

1. **POSITIVE** only if `net(19) >= +5` **and** `loss(other 221) <= 3`.
2. Then `NODRIFT_OK` computed against the exact `sha256` of the binary the arms used; then the **L2 gate
   partition (40 cases) `>= 124`**; the **20-case reserve stays closed** (separate authorization).
3. **INERT** if flag-on packs are byte-identical to flag-off (implementation defect, not a negative).
4. **ARM_INVALID (parameter failure, no verdict)** if the median final delivered bytes are `< 99 %` of the
   flag-off median, or the median under-fill exceeds 1 % of 24,576 B: the cap cost more evidence than
   refill could replace, so the arm did not test allocation.
5. **DOSE_NULL** if the cap binds in fewer than 25 % of cases (files with > N delivered windows).
6. Otherwise **NEGATIVE** if `net(19) <= 0` with the cap binding, **INCONCLUSIVE** for `+1..+4`.

## Limits

Exposed cohorts only; one run per arm; assertions proxy answerability, not answer quality; no default
change; nothing pushed; E11 is closed and must not be folded in to rescue this arm; E9b (eviction by
evidence density) is a separate prereg whose objective must be evidence-shaped per byte, not a reranker.
