# C# follow-up ARM-C1 preregistration — path-facet byte reserve

Frozen before any ARM-C1 pack is generated or scored. This is a new authorization
after the rejected rank-position arm; that arm and its receipt remain unchanged.

## Inputs

- Held-out v1.3 benchmark SHA-256:
  `2ee2553c81258b2a1d16d392f111f4ff657c882152db2fe9aa1b6f35b7c3c87b`
- Held-out v1.3 manifest SHA-256:
  `3703298dc9d7d4892a584e79d9e9c957529c9a8579895196530ab068d25c0c38`
- C# v3 development cases SHA-256:
  `8816d5ecfff2bd767d52f3fa62d985e9cedb80518bd9e0b9ff35bc308da4fe7b`
- Fixed development C0 pools/packs:
  `rag-phase3-benchmark-v3-20261127/{traces,packs}/C0/`
- Fixed held-out C0 pools/packs:
  `rag-phase5-heldout-eval-20261127/results/evidence/csharp/C0/`

## Root cause

HC03 and HC06 have complete evidence in the pool but arrive after the 24 KiB cap
is effectively consumed. The prior rank-position arm did not reserve bytes and
was a semantic no-op. ARM-C1 tests actual byte reservation.

HC04 is not targeted: its missing middle entity exists in the index but is not
recalled by the broad C0 query. It requires separate facet-recall work.

## Exact gold-blind policy

For each case independently:

1. Validate the frozen pool, canonical C0 pack and source ranges. Reconstruct C0
   from canonical selected actions and require exact object equality.
2. Consider only `context_group_items` candidates whose `(path, SHA256)` is absent
   from the canonical C0 pack.
3. Normalize question/path text:
   - remove `&` between word characters (`C&B` -> `cb`);
   - split camelCase, lowercase, keep alphanumeric tokens;
   - singularize `ies` -> `y` and trailing `s` except `ss`;
   - collapse whitespace.
4. Assign the highest available path-facet tier:
   - **Tier 3 filename:** if the question contains a `.cs` or `.sql` filename,
     consider only candidates whose basename exactly equals a mentioned filename.
     If no absent-file candidate matches, return no reserve; do not fall back.
   - **Tier 2 stem:** otherwise, normalized file stem has at least three tokens
     and its full phrase occurs in the normalized question.
   - **Tier 1 component:** otherwise, a directory component has at least two
     tokens, is not composed only of ignored path words, is not composed only of
     generic entity words, and its full phrase occurs in the question.
   - Highest tier present wins; no tier means no reserve.
5. Tokenize candidate content and question with the same normalization. Remove
   the frozen stopword set. Require at least one shared term and candidate cost
   `end-start <= 2048` bytes.
6. Choose one candidate by: maximum distinct shared-term count, then lowest
   original pool rank, then lexicographically smallest fragment ID.
7. Prepend the reserve action to the canonical C0 action stream. Accept whole
   uncovered pieces only, with the existing same-source overlap subtraction and
   unchanged 24,576-byte/64-item caps. Never partially clip a piece to fit.
8. No gold, case ID, entity sum/hard cap, ranker weight, model, index or query
   expansion is used.

Frozen stopwords:
`a an and are as at be by do does for from how in is it of on or the their to
which when what with row records selected build synchronized history requested
employee date fields form happens initialized its`.

Ignored path words:
`services hris service core executes general db migrations webs hrm controllers
src steps administration views models repositories entities context contexts`.

Generic component words:
`employee organization holiday company setting view token user app dashboard
warehouse`.

## Execution and gates

- Run development D01–D12 and held-out HC01–HC08 exactly once after sealing code.
- Score separately with union-byte exact containment, union gold-hit/delivered
  precision, full tokenizer counts, integrity and protected-input hashes.
- KEEP only if all are true:
  1. **Both HC03 and HC06 become all-gold**;
  2. held-out C# all-gold rises 5/8 -> 7/8 and exact spans rise 5/8 -> 7/8;
  3. no development or held-out C0 all-gold case is lost;
  4. exact totals and macro precision do not regress in either dataset;
  5. mean tokens <=1.10x C0 in each dataset;
  6. D09 and D11 remain all-gold;
  7. zero integrity errors and zero protected-input mutations.
- One valid arm only. No constant/token/tie-break tuning or second variant.
