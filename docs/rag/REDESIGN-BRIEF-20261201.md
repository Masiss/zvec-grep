# Redesign the retrieval pipeline — you now have permission to change query *and* index

Owner has authorised a real redesign of the query pipeline **and** the index pipeline, with one
condition: the original zvec-grep idea must survive — local-first hybrid search (ripgrep + BM25 +
vector) that returns **sources**, so an agent searches less and reads less. Not a chat answerer, not a
reranker farm.

This is your fourth consultation today; the earlier ones are in
`docs/rag/receipts/declaration-unit-20261201/` and `docs/rag/pipeline/PIPELINE-LOSS-STATE.md` (§9 is the
correction that matters). Do not repeat their content.

## What is now measured (all 240 cases, unless noted)

| fact | value |
|---|---|
| gold bytes inside owners the shipped pipeline **already loaded** | **196 255 / 212 667 = 92,3 %**; 198/240 cases have every gold owner loaded |
| gold bytes **delivered** | 161 751 (76,1 %); 171/240 complete |
| oracle: perfect choice **among loaded owners**, whole owners, 24 KiB | 194 684 (91,5 %); **173** complete |
| oracle: perfect choice **among all owners in the index**, whole, 24 KiB | 210 866 (99,2 %); **203** complete; mean 3 778 B |
| same at 64 KiB | 211 051; 228 complete; mean 7 834 B |
| entities loaded per case | ~380 (92 200 across 240 cases) |
| packs | always full: median 3 B spare; 30–64 items of ~400 B |
| question↔gold token overlap | median 11 %; **0** of the 13 887 B recall-loss have a lexical handle |
| behaviour-query rewrite on the vector route (strip names, keep verbs) | **−738 B**, 198→186 owner-complete cases: rejected |

Reading: retrieval already finds the right owners. Delivery destroys it. 92,3 % in, 76,1 % out, and even
perfect choice among loaded owners yields only 91,5 % / **+2 complete answers** because the remaining
bytes are scattered across owners that are not selected — while perfect choice across the whole index
yields **+30 complete answers**. Delivery levers (window widening at 512/1 024/2 048 B, size gate,
cross-encoder, budget) are all measured and all worth ≤2 answers.

## Constraints

- Query path: CPU, ≤800 MB peak RSS. Current query peak 534 MiB, 0.87 s.
- Embedding model is a small local code model with **mean pooling** (word order is invisible to it —
  our "shuffled" placebo was byte-identical to the treatment).
- Default path must stay byte-identical unless flag-gated; every arm must be measurable on captured
  artifacts.
- Gold-blind at runtime. No oracle in production.
- Index changes are allowed now. Say explicitly which stages move to index time and what the build cost
  (current: 600 files → 11 614 entities, 9,9 s build).

## What I want

**A target architecture**, not a list of tweaks: for each stage (candidate generation → owner
resolution → selection → delivery), say what the **unit** is, what the **objective** is, what signal it
uses, and what the cost is. Then:

1. The **one stage** to change first, with the smallest experiment that falsifies it (one day, dev only),
   and the stop rule in *complete answers*, not bytes.
2. Where the current design should be **deleted rather than fixed** — name the stage and what replaces
   it, or say "keep".
3. Which of the 25 cases that are owner-complete but not pack-complete are structurally unfixable under
   24 KiB / 64 items, and what that implies for the cap.
4. The risk that this redesign breaks the default search path (upstream users), and the compatibility
   gate you would require.

Under 800 words, decision first. Read code as needed; read-only — no edits, no builds, no retrieval.
