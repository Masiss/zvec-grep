# Phase 4 D04 — exact-symbol fragment prefix v1 preregistration

Frozen before the D04 candidate replay or scoring.

## Scope and inputs

- Benchmark: C# v3, frozen SHA-256
  `8816d5ecfff2bd767d52f3fa62d985e9cedb80518bd9e0b9ff35bc308da4fe7b`.
- Baseline: Phase 3 C0 packs/traces from the same frozen v3 run.
- Index/model/corpus: Phase 3 private C# v2 corpus/index/model; no reindex.
- Binary identity for provenance:
  `755123055fa50e6a171df9edc8dea1b80238fe69f141410e860fdfb00977c7cd`.
- Stored metadata only: read `CodeMetadata.symbol_name` from the existing index
  for entities present in the C0 pool. No source-outline fallback, source parse,
  signature match, token coverage, path feature, or gold feature.
- The exact C0 trace/pack/index/metadata hashes will be sealed in `INPUTS.sha256`
  before replay; this preregistration's algorithm and gates will not change.

## Exactly one policy configuration

1. Start from the frozen v3 C0 selected pack for each case.
2. Extract raw question identifiers with `[A-Za-z_][A-Za-z0-9_]*` and lowercase
   them. No camel/snake splitting.
3. Among entities in the C0 candidate pool, find stored `symbol_name` values
   that exactly equal a question identifier, case-insensitively.
4. If matches exist, choose at most one entity: lowest best original fragment
   rank wins; ties break by lexicographically smallest `entity_id`.
5. From that entity, choose its single best original fragment by original rank;
   ties break by `fragment_id`. No second fragment, entity support, signature,
   saturation, resolver expansion, or score bonus is used.
6. If the chosen fragment is already fully covered by C0 on the same
   `(path, SHA256)`, return C0 byte-identically.
7. Otherwise reserve the chosen fragment's original byte range as a prefix.
   Clip it against existing C0 intervals on the same `(path, SHA256)` and append
   only uncovered remainder pieces.
8. Append C0 items in their original order, clipping each against all accepted
   intervals on the same `(path, SHA256)`. Enforce the unchanged 24,576-byte and
   64-item caps. Do not reorder the remaining C0 items.
9. If there is no exact stored-symbol match, missing/null metadata, no pool
   fragment, or any integrity failure, return C0 unchanged and record why.

This is an offline pack replay only. It does not change the engine, ranker,
selector, model, index, corpus, gold, or default flag.

## Scoring and gates

Score all 12 C# v3 cases with byte-union exact coverage on `(path, SHA256)`,
macro precision, full tokens, bytes/items and integrity checks.

All gates required:

- D04 becomes all-gold (its single gold span exact).
- D11 remains all-gold.
- No C0 all-gold case is lost.
- Total exact spans do not regress.
- Macro precision does not regress.
- Mean tokens <= 1.10 * C0.
- Zero hash/range/UTF-8/content/cap/gap errors.
- No source/index/model mutation outside documented private read caches.

Report every changed pack and the exact metadata/fragment that caused it.
Gold is used only by the scorer after the policy output is fixed.

## Stop rule

Any integrity or gate failure is **NO-GO**. Correct only operational scorer path
errors on existing outputs with preserved failure receipts. Do not run a second
arm, tune constants, add signature/support/saturation, change benchmark/gold, or
port to production after viewing results.
