# Behaviour cards for owner retrieval — measured, then falsified (2026-12-01)

Offline test of the last remaining idea: index a compact "behaviour card" per owner (head line +
identifier digest + control keywords) instead of raw source, and see whether it finds owners that raw
text misses. Same corpus, same questions, same embedding model (`potion-code-16M-v2`, model2vec), only
the indexed text changes. Universe: every entity range the index exposed across the 240 cases
(3 526 Rust owners / 4 009 C# owners), text read from the corpora by range.

## Controls

| arm | what it is |
|---|---|
| `raw1500` | first 1 500 chars of the owner (the first, wrong baseline) |
| `raw_len` | raw text truncated to **the same token count as the card** |
| `card` | head + `uses:` identifier digest + `control:` keywords |
| `card_noid` | head + control keywords only |
| `card_nokw` | head + identifier digest only |
| `bag_null` | **the same tokens as `card`, shuffled** — the exact null for a mean-pooled model |
| `card_wrong` | the card of a different owner in the same file |

## Result

| arm | Rust r@5/10/20 | C# r@5/10/20 |
|---|---|---|
| `raw1500` | 15 / 26 / 34 | 46 / 58 / 69 |
| `raw_len` | 21 / 29 / 46 | 45 / 65 / 77 |
| `card` | 31 / 40 / 49 | 42 / 61 / 83 |
| `card_noid` | 15 / 16 / 28 | 5 / 10 / 12 |
| `card_nokw` | 30 / 40 / 48 | 41 / 60 / 81 |
| **`bag_null`** | **31 / 40 / 49** | **42 / 61 / 83** |
| `card_wrong` | 9 / 14 / 16 | 25 / 36 / 50 |

## Reading

1. **`bag_null` equals `card` exactly, at every k, in both corpora.** With a mean-pooled embedding the
   order of tokens cannot matter, so the card carries **no semantic structure** — it is a bag. Any claim
   that a card "describes behaviour" is unsupported by this model.
2. The earlier +16 / +17 case gain came from **token mixture and length**, not from behaviour: against a
   length-matched raw baseline the advantage shrinks to +10/+11/+3 (Rust) and turns **negative** at r@5
   and r@10 on C# (+6 only at r@20).
3. **Identifiers are the whole signal**: `card_noid` collapses (31→15 Rust, 42→5 C#). Control keywords
   contribute ~nothing (`card_nokw` ≈ `card`). An identifier digest is essentially what FTS already
   indexes, so the marginal value over the existing lexical route is doubtful.
4. Specificity is real: `card_wrong` falls well below the card, so the gain is not "any card helps".

## Verdict

**Drop the behaviour-card idea.** It is a bag-of-tokens prior that duplicates the lexical route, and the
0 of 50 916 missing bytes that carry a query identifier (see `PIPELINE-LOSS-STATE.md` §9) means the
cases this was meant to rescue have no lexical handle at all for the card to exploit.

What this also establishes, positively: the placebo design works — a shuffled bag was predicted to tie
the treatment and it did, which is why we can trust the rest of today's negative results rather than
treating them as measurement noise.
