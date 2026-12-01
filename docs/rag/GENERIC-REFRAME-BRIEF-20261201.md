# Stop fitting the dataset: what would a *generic* pipeline look like, and what do we delete?

The owner's diagnosis, which I think is correct: this pipeline became complex because each stage was added
to recover bytes on one 240-case benchmark, and the complexity did not buy quality. Today's measurements,
all on the same frozen artifacts:

| mechanism added | what it was for | measured result |
|---|---|---|
| declaration gate (≤8 KiB entity) | slice band | +2 665 B, **171 → 170** complete on 240; on a fresh pilot +6 349 B |
| member completion 512 B / 1 024 / 2 048 | slice band | 173 / 169 / 169 complete (baseline 171) |
| owner nomination (best hit per owner) | recall band | owner coverage **identical**, 171 → 164 |
| behaviour-query rewrite | recall band | 198 → 186 owner-complete cases |
| behaviour cards (index-side) | owner reach | **bag-of-tokens null ties it exactly** — no semantic signal |
| cross-encoder rerank | selector band | = RRF on complete cases, −2 KB |
| budget 32 / 48 KiB | selector band | 768 / 779 assertions vs 770, 67,6 assertions/MiB |
| member-level index units | slice band | r@20 35 vs 34 (Rust), 92 vs 91 (C#) — noise |

Structural facts from the same artifacts: retrieval already loads **92,3 %** of gold bytes inside owners
(198/240 owner-complete); delivery yields **76,1 %** (171 complete); perfect selection *among loaded owners*
gives only 91,5 % / **+2 cases**; **0 of 50 916** missing bytes carry a query identifier; the embedding is a
mean-pooled 256-d bag, so word order and "behaviour" carry no signal.

There are ~14 `ZVEC_RAG_*` flags and six query-path passes. The fork is 45 k lines ahead of upstream in
`rust/`. The owner does **not** want a rewrite from scratch, and does not want to lose the upstream idea:
local-first hybrid search (ripgrep + BM25 + vector) returning **sources**, less searching and less context.

## What I need

1. **Sort the existing stages into three buckets**: genuinely generic / dataset-fitted (delete) / keep but
   simplify. Name them by the file and function they live in, and say what evidence decides each.
2. **A minimal generic pipeline spec**: stages, units, objectives, signals — small enough that a new engineer
   can hold it in their head, and still recognisably the upstream product.
3. **The metric that replaces gold-byte coverage**, since that metric produced the overfitting. Candidates:
   escape rate in dogfood (does the agent read outside the pack), second-lookup rate, self-containedness of
   each delivered range, task completion with citations. Recommend one primary and one guard, and say how to
   get a signal without hand-labelled gold.
4. **Migration order that reduces risk**: which deletions can be made today behind existing flags (no rewrite),
   what must be re-measured after each, and the stop rule for each step.
5. **What would falsify "generic beats fitted"** — i.e. the experiment that would make you keep a
   dataset-specific mechanism.

Constraints: query path ≤800 MB RSS CPU (current 534 MiB, 0.87 s); default path byte-identical unless
flag-gated; the frozen baselines may be re-versioned, not silently changed; index work is allowed but must be
labelled. Answer decision-first, under 900 words, and name the one thing to do first.
