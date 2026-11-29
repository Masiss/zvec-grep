# Evidence-pack sufficiency verification

Date: 2026-11-27  
Data: frozen held-out-v3, 64 packs (32 C0 + 32 TES).

## Method

Four signals were computed for every pack:

1. `question_term_coverage`: share of normalized question terms present in pack
   text; deployable, gold-blind.
2. `question_anchor_coverage`: share of identifier/filename anchors present in
   pack text; deployable, gold-blind.
3. `assertion_literal_coverage`: share of semantic assertion literals present in
   pack text; diagnostic oracle because it uses benchmark assertions.
4. `gold_span_byte_coverage`: source-byte coverage of structured gold spans;
   diagnostic oracle because it uses benchmark source_refs.

`semantic_all_gold` was used only as the evaluation label.

## Result

| Signal | AUC | Best accuracy | TP/FP/TN/FN |
|---|---:|---:|---|
| question terms | .623 | .688 | 44/20/0/0 at threshold .2 |
| question anchors | .669 | .734 | 36/9/11/8 at threshold .6 |
| assertion literals | 1.000 | 1.000 | 44/0/20/0 at threshold .9 |
| gold span bytes | 1.000 | 1.000 | 44/0/20/0 at threshold .8 |

The two oracle signals perfectly separate sufficient from insufficient packs,
but that result is largely definitional: the sufficiency label is derived from
the same assertion literals/spans. They prove the structured data can validate
a pack after the fact, not that a runtime verifier can infer sufficiency from a
question.

The deployable signals are inadequate:

- `question_anchor_coverage` at .6 falsely marks nine incomplete packs
  sufficient, including both arms of `H3R03`, `H3R09`, `H3R10`, `H3R16`.
- It falsely marks eight complete packs insufficient, including both arms of
  `H3R07` and `H3C02`.
- `question_term_coverage` is worse: sixteen false-sufficient packs.

## Failure explanation

Lexical presence does not imply that the pack contains the answer-bearing
branch/action. For example `H3R03` has all question anchors present in evidence
while still missing `bn.contains(' ')` and `bn.replace(' ', "-")`.

Conversely, a pack can satisfy an assertion without repeating a question anchor
verbatim, e.g. `H3R12`, `H3C02`, `H3C13`, `H3C15`.

## Conclusion

Existing structured data is sufficient for a **post-hoc oracle audit**: gold
assertion literals and source spans classify sufficiency perfectly. It is not
sufficient for a deployable gold-blind verifier: question-term/anchor coverage
has AUC only .62/.67 and confuses both directions.

A usable runtime verifier needs structured semantic facets derived from the
question and verified against code relations (branch, call, assignment, return,
SQL operation), not string presence. Benchmark assertions may remain evaluation
labels only.

## Artifacts

- `SUFFICIENCY-RESULTS.json`: per-pack features, AUC and confusion matrices.
- `verify_sufficiency.py`: deterministic computation.
- `VALIDATION.json`: independent validation of counts/hashes.
