# Five more mechanisms — can the 90 % ceiling be reached at all?

We are stuck and want five *new* mechanisms, not variations of the ones below. This is the third
consultation today; the first two are `docs/rag/receipts/declaration-unit-20261201/REVIEW-GPT62SOL-20261201.md`
and `SECOND-OPINION-GPT62SOL-20261201.md`. Answer only the question asked here.

## The arithmetic that must be beaten

240-case set, gold 212 667 B, delivered **161 751 B (76,1 %)**, packs full (median 3 B spare).

| band | bytes | what it is |
|---|---:|---|
| selector | 22 582 | in the pool, cut by the 24 KiB / 64 item cap |
| slice | 14 447 | inside a *loaded* entity, outside every window; 99,96 % of it, 70 % in two 34–41 KB C# classes; 63 % within 2 KB of a window |
| recall | 13 887 | never loaded: 8 098 file already retrieved, 5 789 file never retrieved, 513 index gaps |

Ceilings already computed: perfect ordering under 24 KiB = **184 333 B (86,7 %)**. 90 % = 191 400 B,
i.e. **7 067 B beyond the current ceiling**, all of it inside the 28 334 B that never enters the pool.
Pilot on two fresh corpora shows only **4,8 %** loss, so this 24 % may be specific to this case set.

## Closed — do not propose these again

| lever | measured |
|---|---|
| cross-encoder rerank (60 cands) | = RRF on complete cases, −2 KB, 13,5 ms/pair, 116 MiB |
| budget 32 KiB / 48 KiB | 768 hits (−2) / 779 (+9) but 67,6 assertions per MiB |
| BM25 + symbol bonus | 763 vs 770, below MDE |
| declared windows | ceiling 6 spans (needed ≥8) |
| enclosing symbol | 0–1 usable |
| depth 200 as default | no L2 transfer; misses the loss gate by one case |
| name/symbol lookup (D4) | **0 of 13 887 B** have a lexical handle in the question; median question↔span token overlap 11 % |
| blind widening of every window (512 B) | +2 190 B but only 171→173 complete cases; 1 024/2 048 → 169; size gate ≥8 KiB → 170 |
| acquisition (extra lookup) on pilots | stratum "c" empty in all 93 pilot cases |

## Constraints for any proposal

- Query path only: ≤ **800 MB** peak RSS, CPU, 24 KiB / 64 items, no second budget, no model that
  needs GPU. Index-side changes are allowed **only** if labelled as such (they are a separate owner's
  open work, and they invalidate frozen baselines).
- Must be **gold-blind** at runtime: no oracle selection, no per-case tuning.
- Default path must stay byte-identical unless the mechanism is behind a flag.
- A proposal that only helps this case set and not normal work must say so.

## Deliverable

Exactly five mechanisms. For each, in ≤90 words: **what it does**, **which band and how many bytes it
can plausibly move**, **the ceiling delta it implies**, **the falsifier that kills it within one day**,
and **cost** (code touched, RSS, latency). Then one line saying which of the five you would do first and
why. If you believe 90 % is unreachable and the honest move is to stop optimising this case set, say
that instead of inventing five ideas — that is an acceptable answer and we will take it.
