# Oracle entity-anchor scheduling probe — preregistration

Run ID: `entity-anchored-span-replay-20261126/oracle-anchor-A`.
Status: research-only upper-bound probe; the gold-aware ordering is not a
runtime feature and is not deployable.

## Frozen base
- Branch/HEAD: `work/recover-rag-evidence-20261126` @ `5760bdf`.
- Cases/model/tokenizer/C0/resolver hashes unchanged from `MANIFEST.sha256`.
- Resolver SHA-256: `32665259f9b43447f9b024a0df918203a99a1ea17571c916f88a71e6ca706395`.

## Exactly one change from arm A
Use the locked **arm A** resolver, chosen to isolate scheduling from arm B's
query/declaration-selection confound. Keep the same fragment pool, source
identity, clipping, dedupe, item accounting, 24,576-byte / 64-item pack cap,
4-entity / 4-file / 1 MiB cold-I/O quotas and 4 KiB proposal cap.

Before selection, mark an entity as gold-bearing when its frozen
`context_group_items.range` contains at least one content-trimmed gold byte
span on the same path/hash. Process all candidates of gold-bearing entities
before all other candidates. Within each priority class preserve the original
fragment rank, then original pool order. No other ordering, quota, fallback or
resolver rule changes.

Gold is used only by this offline scheduler and the separate scorer. The
resolver still receives no case ID, gold path/span or expected answer.

## Measurements and decision
- Integrity: 24/24 receipts, 0 gaps/errors, cap/quota compliance, R10 3/3.
- Paired against C0: newly all-gold cases, all-gold losses, union exact spans,
  legacy single-item exact, macro unique-byte precision, full tokens, bytes.
- Report resolver cold/warm I/O, parse/replay latency and first blocking stage.
- If the oracle adds **zero** newly all-gold questions, close the anchor-order
  line: do not build a ranker or another resolver variant from this evidence.
- If it adds a case, report only the upper bound and paired losses; any
  gold-blind scheduler requires a separate owner-authorized task.

No cap tuning, extra variant, production change, reindex, model change or
held-out evaluation is authorized.
