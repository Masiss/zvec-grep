# Gold-blind entity-anchor scheduler — preregistration

Run ID: `entity-anchored-span-replay-20261126/entity-scheduler-v1`.
Status: one owner-authorized research scheduler; no production port.

## Frozen base
- Branch/HEAD: `work/recover-rag-evidence-20261126` @ `b4dcb16`.
- Same frozen pool, corpora, cases, model, tokenizer and resolver as the oracle
  probe; resolver SHA-256 `32665259…`.
- Locked arm A resolver, selector mechanics, source identity, clipping, dedupe,
  fallback, 24,576-byte / 64-item pack cap, 4-entity / 4-file / 1 MiB cold-I/O
  quotas and 4 KiB proposal cap remain unchanged.

## Exactly one scheduling policy
Group unique fragment candidates by `entity_id`. For each entity compute only
runtime-available features:

- `best_rank = min(fragment rank)`.
- `rrf = sum(1 / (60 + fragment rank))` over unique fragments.
- `route_count = number of distinct query_group ids` across those fragments.
- `path_matches = number of exact token intersections` between the question and
  source path, capped at two.

Tokenizer: extract `[A-Za-z_][A-Za-z0-9_]*`, lowercase, split camelCase and
snake_case, keep parts of length >=3. Apply identically to question and path.
No stemming, synonyms, case ID, gold path/span, expected answer or source-content
feature is used.

Locked priority:

`priority = rrf + 0.01 * min(route_count, 4) + 0.02 * min(path_matches, 2)`

Sort entities by descending priority, then ascending `best_rank`, then
`entity_id`. Within an entity preserve original fragment rank and pool order.
No other policy changes. The scheduler performs no extra source read/parse.

## Measurements and gates
Compare C0 and the gold-aware oracle upper bound using the same byte scorer:

- Newly all-gold cases and C0 all-gold losses, per split and per case.
- Union exact spans plus legacy single-item exact.
- Macro unique-byte precision, full tokens, bytes/items.
- Integrity, R10 3/3, pack/I/O quota compliance.
- Offline resolver/replay cost; no binary p95 unless a later port is authorized.

A replay candidate must add at least one all-gold question, lose no C0 all-gold
question, keep macro precision >= C0 and mean tokens <=1.25× C0 to merit a
separate opt-in-port discussion. Oracle ordering remains non-deployable and is
shown only as an upper bound.

No formula tuning, extra variant, reindex, production change or held-out
evaluation is authorized after scores are seen.
