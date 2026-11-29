# Entity-anchored span replay preregistration

Run ID: `entity-anchored-span-replay-20261126`.
Branch/worktree: `work/recover-rag-evidence-20261126` @ `e0193d0`; code tip
`b336cbb`; main `51c9eba`. Research-only, no promotion.

## Frozen inputs
- Cases: Rust `c6e1a7e7…`, C# `27626109…`; corpora/indexes unchanged.
- Model: Potion `minishlab--potion-code-16M-v2`, SHA-256 `75cf7a6c…`.
- Tokenizer: `107bbdcb…`; tokens use `count_tokens_full`.
- C0 binary: `48855c5b…`; C0 packs have 0 gaps and R10 3/3.
- Resolver binary: `32665259…`; tree-sitter `0.27.0`, Rust grammar `0.24.2`,
  C# grammar `0.23.5`. Full hashes in `MANIFEST.sha256`.

## P0
Control replay must match ordered `(path, sha, start, end, content digest)` for
all 24 C0 packs. Status: PASS, 12/12 Rust + 12/12 C#, 400/305 items and
294,834/294,768 bytes.

## Common policy
- Pool, ranker, model, index and 24,576-byte / 64-item pack cap unchanged.
- Candidate order/dedupe/clipping/item accounting exactly match C0.
- Resolver attempt only when every original clipped piece fits remaining byte
  and item budget. Replacement is atomic at that candidate; invalid/over-quota
  proposals fall back to original.
- Max 4 distinct entities and 4 distinct files per case; max 1 proposal per
  entity; max 4,096 bytes per proposed span before clipping.
- Resolver I/O cap: max 1 MiB cold bytes read/parsed per case. Whole-file reads
  and parses are charged; per-case file cache reuse is reported separately.
- Source identity `(path, sha256)`; proposals must stay inside `entity_range`.
- Declaration types: Rust `function_item`; C# method/constructor/operator/
  conversion/destructor/local-function declarations with a body.
- No case ID, gold path/span or expected answer is passed to the resolver.

## Arm A
Choose the smallest body-bearing declaration containing the whole fragment;
tie-break by source start, kind, name. No containing declaration, parse error,
hash mismatch, oversize or budget failure => original fallback.

## Arm B (only if A fails the port gate)
Within the anchored entity, consider body-bearing declarations <=4 KiB.
Tokenizer: question/name/signature identifiers, lowercase, plus camelCase and
snake_case parts of length >=3. Score = 3 * question-name term matches +
question-signature term matches. Require score >0. Tie-break: declaration
containing the fragment first, then source start, kind, name. One proposal per
entity; same fallback and quotas as A.

## Scoring and gates
Gold bytes use the frozen union-replay convention: content-trimmed line spans,
same source hash. Exact requires union coverage of the whole gold byte span.
Precision uses unique delivered source bytes and unique gold bytes.
- Integrity: 24/24 receipts, 0 gaps, valid hash/offset/UTF-8, no proposal byte
  outside its entity, pack cap/quota obeyed, R10 3/3.
- Port signal: at least one newly all-gold case in at least one split; no C0
  all-gold case lost in either split; macro precision >= C0 per split; mean
  full tokens <=1.25 * C0 per split. Span-only gains are NO-GO.
