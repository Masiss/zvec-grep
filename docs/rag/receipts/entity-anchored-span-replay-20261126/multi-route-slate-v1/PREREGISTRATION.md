# Multi-route entity-slate v1 preregistration

Run ID: `entity-anchored-span-replay-20261126/multi-route-slate-v1`.
Preregistered before P0, the multi-route replay, or scoring. The authoritative
specification is `docs/rag/ranking-fix-proposal-20261126.md` at repository commit
`0ef8ad3ec22c450e6a9e224f528b48e90a4666b1` (SHA-256
`087f0a074da354852c6044fd67d8615457e7a62b5ea7ef1a26cb8837a720ec5c`).

This is exactly one offline, gold-blind configuration on the frozen 24 cases.
No repository, production code, index, model, corpus, gold, held-out data, or
prior receipt is modified. No commit/push, tuning, second variant, or binary
p95 campaign is authorized.

## Frozen inputs

- Frozen root: `/home/masis/.cache/zvec-grep/fragment-coordinate-repair-20261126/final`.
- Prior run/tools: `/home/masis/.cache/zvec-grep/entity-anchored-span-replay-20261126/`.
- Stored metadata: `hybrid-ranking-v1/stored-metadata.jsonl`, required SHA-256
  `6dca6bdd8c206386ee9cdd03158fb2451d4f43ac9bf130b3450fd598b2e7b2fd`.
  It is reused read-only; no metadata re-export or reindex.
- Resolver: `resolver-target/release/span-resolver`, required SHA-256
  `32665259f9b43447f9b024a0df918203a99a1ea17571c916f88a71e6ca706395`.
- Feature reference: `ranking-fix-research-20261126/ranking_feature_study.py`
  and `feature-study.json`.
- `INPUTS.sha256` hashes the complete frozen root (following its frozen corpus
  symlinks), required prior tools/artifacts, resolver, tokenizer, token counter,
  stored metadata, and hybrid-v1 rankings before P0. It is checked again after
  the run. `POLICY.sha256` hashes every replay/audit/test script before P0.

## Locked policy

1. Use the unchanged G1K4 `context_group_items` pool and first-occurrence
   `fragment_id` dedupe. Group candidates by entity; fragments inside an entity
   retain original rank and pool order.
2. Base score is `max + 0.15*second + 0.05*third`; absent scores are zero.
   Reserve top 3, wallet 8,192 bytes, two resolver entity slots.
3. Reconstruct full entity content by byte-slicing the frozen entity range.
   Tokenizer, stopwords, per-case document frequency, IDF
   `ln((N+1)/(df+1))+1`, and normalized present-query-IDF score exactly follow
   `ranking_feature_study.py` (no additional query truncation). Reserve top 4,
   wallet 8,192 bytes, one resolver entity slot.
4. Use only stored `symbol_name`/`signature`. Exact match requires a whole
   explicit identifier: CamelCase, snake_case, or backticked/name-like;
   generic unbackticked lowercase words do not receive the exact bonus.
   Score is `3*explicit_exact + name_coverage + signature_coverage`, with the
   feature-study tokenizer/stopwords and zero coverage for empty token sets.
   Reserve top 2, wallet 4,096 bytes, one resolver entity slot.
5. Facet route greedily maximizes uncovered query IDF using entity content plus
   stored metadata terms, base-score tie-break, exactly as the feature study.
   Its dynamic route score is selected gain divided by total query IDF.
   Reserve top 2, wallet 4,096 bytes, zero resolver slots.
6. Build the deduplicated slate in route order. The first route adding an entity
   fixes its primary route, route rank, wallet label, and slot eligibility.
   Later route duplicates retain that owner and are not reprocessed as new
   reserved entities. Record a fill order for unreserved entities by hybrid-v1
   static priority, then three-route RRF (base/content/metadata, constant 60).
7. Reserved passes use independent wallets summing to 24,576. In each route,
   fair rounds offer every remaining primary entity its best remaining fragment
   before any entity gets another. Inside a round order by
   `route_score * saturation_factor(accepted_entity_bytes)`, then route rank and
   entity ID. Saturation is `<4096=1.0`, `4096..8191=0.5`, `>=8192=0.25`.
   There is no hard entity-byte cap.
8. Original or resolver proposal is accepted atomically only if all clipped
   pieces fit global bytes, item cap, and (during a reserved pass) the primary
   route wallet. An invalid/over-budget proposal falls back to the original only
   if it fits; otherwise the candidate/entity is deferred to spillover.
9. Spillover uses remaining global bytes and dynamically chooses entities by
   `hybrid_v1_static_priority * saturation`, then best remaining fragment rank
   and entity ID. Reserved wallets no longer constrain spillover. Unused wallet
   bytes are not mandatory spend.
10. Resolver slots are base 2/content 1/metadata 1/facet 0, with no reassignment.
    A slot is consumed when selected for attempt even on fallback or I/O block;
    one attempt per entity. Unreserved/fill entities have no slot and receive
    originals only (`resolver_slot_unavailable`). Resolver is considered only
    after the original fits global bytes and any active wallet. Keep four
    distinct resolver files, one MiB cold resolver-source bytes, and arm A's
    smallest-containing-declaration selection, 4,096-byte proposal cap,
    clipping, dedupe, and atomic fallback. Pack cap remains 24,576 bytes/64 items.
11. Gold, expected answers, case IDs, and oracle ordering are absent from all
    policy features and decisions. They are read only by the separate scorer,
    gate evaluator, and target diagnosis after the replay.

## Offline content I/O cap

Reading frozen source only to reconstruct already-loaded entity content is
allowed. A replay-only per-file byte cache is shared across cases; source is
sliced and decoded but never parsed. Preregistered abort caps are 128 MiB of
unique frozen-source bytes read per case and 256 MiB over the whole replay.
Cache hits are reported separately. Content-route and pack-serialization source
I/O are reported separately from each other and from resolver cold/warm I/O.
Exceeding a cap blocks the run; it is not bypassed or retried with a larger cap.

## P0, scoring, audit, and decision gates

P0 runs the unmodified frozen C0 selector control and requires 24/24 ordered
`(path, sha, start, end, content digest, bytes)` parity, zero gaps/status failures,
and R10 3/3. Then run the one multi-route replay on all 24 cases and score it
separately with the frozen `score_arms.py`. Compare per-case and aggregate
results with C0, hybrid-ranking-v1, and the gold-aware oracle upper bound.

The independent audit recomputes every static route score/rank, slate owner,
fair-round choice, saturation factor, wallet debit, resolver-slot consumption,
arm A resolver choice, pack hash/offset/line-column/UTF-8/content/order,
proposal containment, terminal candidate accounting, and item/byte/file/cold-I/O
quotas. Strong gates, all required:

- P0 pass and 24/24 integrity with zero gaps/errors;
- R10 remains 3/3 and no C0 all-gold case is lost;
- Rust all-gold >=4/12 including R11;
- C# all-gold >=3/12 including D04 and D11;
- union exact Rust >=11/30 and C# >=4/25;
- macro precision >= C0 per split;
- mean full tokens <=1.10x C0 per split.

Any failure is **NO-GO**. Diagnose R03/R07/R08/R10/R11/R12/D03/D04/D11 for
target reach, route wallet before/after, resolver slots, saturation, and prior
consuming entities. Stop after this one configuration regardless of outcome.

## Exact reproduction commands

```bash
BASE=/home/masis/.cache/zvec-grep/entity-anchored-span-replay-20261126/multi-route-slate-v1
OLD=/home/masis/.cache/zvec-grep/entity-anchored-span-replay-20261126
ROOT=/home/masis/.cache/zvec-grep/fragment-coordinate-repair-20261126/final
export PYTHONDONTWRITEBYTECODE=1
export PYTHONPATH="$BASE/scripts:$OLD/tools:$ROOT/tools:$ROOT/ranking-decision/union-replay/tools"
export LD_LIBRARY_PATH=/home/masis/.local/lib

python3 "$BASE/scripts/capture_resources.py" --label before > "$BASE/logs/resources-before.json"
python3 "$BASE/scripts/test_policy.py" -v > "$BASE/logs/tests.txt" 2>&1
python3 "$OLD/tools/replay_control.py" --root "$ROOT" --out "$BASE/p0" \
  > "$BASE/logs/p0-parity.txt" 2> "$BASE/logs/p0-parity-stderr.txt"
python3 "$BASE/scripts/p0_gate.py" --root "$ROOT" --out "$BASE/p0" \
  > "$BASE/logs/p0-gate.txt" 2> "$BASE/logs/p0-gate-stderr.txt"
python3 "$BASE/scripts/replay_multi_route.py" --root "$ROOT" --out "$BASE/replay" \
  --metadata "$OLD/hybrid-ranking-v1/stored-metadata.jsonl" \
  --hybrid-rankings "$OLD/hybrid-ranking-v1/hybrid/rankings" \
  > "$BASE/logs/replay.txt" 2> "$BASE/logs/replay-stderr.txt"
python3 "$OLD/tools/score_arms.py" --root "$ROOT" --run "$BASE/replay" --arm A \
  > "$BASE/logs/score.txt" 2> "$BASE/logs/score-stderr.txt"
python3 "$BASE/scripts/audit_multi_route.py" --root "$ROOT" --run "$BASE/replay" \
  --metadata "$OLD/hybrid-ranking-v1/stored-metadata.jsonl" \
  > "$BASE/logs/audit.txt" 2> "$BASE/logs/audit-stderr.txt"
python3 "$OLD/tools/diagnose.py" --root "$ROOT" --run "$BASE/replay" --arm A \
  > "$BASE/logs/span-diagnosis.txt" 2> "$BASE/logs/span-diagnosis-stderr.txt"
python3 "$BASE/scripts/diagnose_targets.py" --root "$ROOT" --run "$BASE/replay" \
  > "$BASE/logs/target-diagnosis.txt" 2> "$BASE/logs/target-diagnosis-stderr.txt"
python3 "$BASE/scripts/evaluate_gates.py" --run "$BASE" \
  > "$BASE/logs/gates.txt" 2> "$BASE/logs/gates-stderr.txt"
python3 "$BASE/scripts/capture_resources.py" --label after > "$BASE/logs/resources-after.json"
sha256sum -c "$BASE/INPUTS.sha256" > "$BASE/logs/inputs-after.txt" 2>&1
```

The gate evaluator exits nonzero on NO-GO by design; preserve that receipt and
stop rather than tune.
