# Second opinion wanted — which evidence-pipeline direction to implement now

You reviewed this pipeline earlier today (file `REVIEW-GPT62SOL-20261201.md` in this repo's
`docs/rag/receipts/declaration-unit-20261201/`). Since then we measured the **oracle headroom** of the
five directions you ranked, on 93 frozen pilot cases over two new corpora (private C# product sample,
600 files; `zed` Rust, 316 files). This note gives you the numbers and asks for one decision.

## What was measured (offline, conservation-checked 93/93)

Gold = union of the case's own annotated spans. `delivered + a + b + c = gold` exactly.

| stratum | bytes | meaning |
|---|---:|---|
| delivered | 456 243 | **76 of 93 cases are already 100 % complete** |
| a | 18 828 | inside an offered candidate window, not in the pack |
| b | 4 045 | inside a loaded entity, outside every offered window |
| c | **0** | no loaded entity from that path — **never occurs in this pilot** |

Packs are effectively full: median free bytes **3 B** (max 6 100). Item headroom median 16.

Direction headroom as upper bounds (oracle knows the labels):

| direction | headroom | incomplete cases reaching 100 % | binding constraint |
|---|---:|---:|---|
| D1 complementary selection | 18 828 B | **0** with the pack as-is; **8** if allowed to evict | evicting 1,6–4,4 KB/case of non-gold supporting context |
| D2 evidence envelope (2 anchors × 2 048 B) | 4 045 B | 4 with eviction, 2 with current room | every b case has b ≤ 4 096, so anchors suffice |
| D3/D4 acquisition | **0** | 0 | stratum c is empty; the pilot cannot test recall work at all |
| D5 manifest + one bounded follow-up read | 15 551 B (a+b) | **13 of 17** | only 3 cases have room inside 24 KiB; the other 10 need eviction or an out-of-budget read |

Extra facts that bear on the decision:
- **9 of 9** stratum-b cases have an identifier from the question present inside the missing span, so a
  gold-blind rule ("the loaded entity does not contain the named symbol's declaration → extend to it")
  is implementable without the answer key.
- Recall band on the *exposed* 240-case set decomposes as: **4 828 B** appear at `--limit 200`
  (depth cut), **8 546 B** are present in the index but never retrieved even at that depth, **513 B**
  unknown index coverage. Median overlap between a question's tokens and its gold span is **11 %**
  (31 % of spans share under 10 %), so FTS is nearly blind on these questions by construction.
- A cross-encoder test is running now: (i) rerank the existing 50-candidate pool, (ii) two-stage —
  200 candidates, cross-encoder, then select under the same 24 KiB. Placebo = shuffled scores.
- Ship constraint: query path ≤ **800 MB** peak RSS, CPU only; the engine's own query peak is 534 MiB.
- One engineer, a few hours of today left.

## What I need from you

1. **One direction to implement now**, or an explicit "stop, ship nothing today" — with the reasoning
   that separates "big byte band" from "actually completes an answer". Note that D1's literal reading
   reaches zero cases because the pack is full, while D5's number rests on an oracle choosing which
   region to read.
2. **Falsifier and stop rule** for that choice, sized to the hours available, and which split it may
   touch (dev only; test stays sealed).
3. A blunt call on whether **76/93 already complete** means the pilot lacks the kind of cases this
   pipeline needs, and if so what the minimal fix to the case design is (not a new corpus).
4. How to weigh the cross-encoder result, if it arrives, against D2/D5 — including the memory cost.
5. Anything in these numbers you think invalidates a claim in the earlier review.

Keep it under 600 words, decision first, numbers only where they change a decision.
