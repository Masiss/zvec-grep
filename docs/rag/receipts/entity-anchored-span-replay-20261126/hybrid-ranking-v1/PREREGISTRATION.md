# Hybrid-ranking-v1 preregistration

Run ID: `entity-anchored-span-replay-20261126/hybrid-ranking-v1`.
Preregistered at: `2026-11-26T17:06:31+07:00`, before P0, replay, or scoring.
Repository/worktree: `/home/masis/src/zvec-grep-rust-rag-20261126`, branch
`work/recover-rag-evidence-20261126` @ `bb6821487cc07ee4375e6907d05b1eedc8acb8ee`.
This is one offline research configuration. No repository, production code,
index, model, corpus, gold, or held-out data is modified.

## Frozen inputs and reproducibility

- Frozen root: `/home/masis/.cache/zvec-grep/fragment-coordinate-repair-20261126/final`.
- Cases: Rust SHA-256 `c6e1a7e7441bb6ad235271bddfb5ed7ac6c6729d61c31e361d7dfd4f984885a1`;
  C# SHA-256 `27626109fe4d2bf02beec474809424bbd58dd5a2b709263c6dde0926a4a9c311`.
- Resolver SHA-256: `32665259f9b43447f9b024a0df918203a99a1ea17571c916f88a71e6ca706395`.
- C0 binary SHA-256: `48855c5ba673d0801331f3ec06f41d8079da3e0f906c4ca31d5ed70f7d4eab8f`.
- All frozen source files, traces, cases, index manifests, binaries, helper
  scripts, metadata export and policy script are hashed in `INPUTS.sha256`
  (manifest SHA-256 `8181929821c42c6612651d7ebbe1211f08743f437f27b85eedbaecd1e82fb840`).
- Policy script: `replay_hybrid.py`, SHA-256
  `2d80db9667899fde340dbeb743ff5ad15aa80ebcb2859940481b1a67a8bb1d39`.
- Synthetic policy tests: `test_policy.py`, SHA-256
  `3c15813c0812e6d615de217ca477739f0dc4fd43a44f5654adfbb63f4d04d479`.

## Metadata access choice (stored metadata; no source-outline fallback)

Use a small Rust read-only helper (`metadata_export.rs`, binary SHA-256
`306fd4d1e5ababe97f85ed4d3df13a24592ad4d681b3f21f49b40f66e71e44f5`) linked
against the already-built `zvec-rust 0.8.0` artifacts. It opens only the frozen
`entities` collections with `set_read_only(true)` and fetches projected
`entity_id` and `metadata` fields for the distinct entity IDs in the 24 frozen
`context_group_items` traces. It does not read source outlines, parse source,
reindex, or access gold/cases/expected answers.

Safety/access caps fixed before export: 512 entity IDs per fetch, 65,536 total
IDs, and 64 MiB serialized metadata. Export succeeded for all 3,492 distinct
pool entities (1,718 Rust, 1,774 C#); 3,440 have stored code metadata and 52 have
a stored null metadata field. Null/missing metadata receives zero metadata
bonus, with no substitution. Stored flattened and tagged code-metadata JSON
shapes are both accepted; only `symbol_name` and `signature` affect ranking.
The export is `stored-metadata.jsonl`, SHA-256
`6dca6bdd8c206386ee9cdd03158fb2451d4f43ac9bf130b3450fd598b2e7b2fd`.
Export latency was 629.045 ms (0.58 s user, 0.04 s system, peak RSS 59,012 KiB).
All index file content hashes and size/mtime snapshots matched before/after.
No cold/warm source parse metric applies because no source outline fallback was
used; resolver cold/warm source I/O remains measured separately.

## Exactly one policy configuration

Candidate pool: existing frozen G1K4 `context_group_items`, with the same
first-occurrence `fragment_id` dedupe as arm A. No candidate, score, rank, path,
source range, model output, or index field is changed.

1. **Base anchor**: maximum current fragment relevance
   `context_group_items.score` in each entity.
2. **Support**: `0.15 * second-highest fragment score + 0.05 * third-highest
   fragment score`; absent second/third scores are zero. Never sum all scores.
3. **Metadata bonus**, capped at 0.40 total:
   - +0.20 when `symbol_name` lowercased exactly equals a whole lexical
     identifier from the question, compared case-insensitively;
   - +0.10 times symbol-name token coverage;
   - +0.10 times signature token coverage.
4. **Static entity priority**: `anchor + support + metadata_bonus`.
5. **Dynamic scheduling**: before each candidate, choose the remaining entity
   maximizing `static_priority * saturation_factor`, then choose that entity's
   best remaining fragment by original rank (original pool order breaks ties).
   Saturation uses unique bytes already accepted from that entity, including
   original fallback and accepted resolver spans: `<4096 => 1.0`,
   `4096..8191 => 0.5`, `>=8192 => 0.25`. There is no hard entity-byte cap.
   Entity ties break by higher static priority, lower best original rank, then
   entity ID. Static priorities and every scheduling decision are exported.

Tokenizer, fixed exactly: raw identifiers match `[A-Za-z_][A-Za-z0-9_]*`.
Each raw identifier contributes its lowercase whole form when length >=3.
It is split at lower-case/digit-to-upper-case boundaries and on `_`/`-`; each
part contributes its lowercase form when length >=3. Token sets are deduplicated.
Question token coverage is `|metadata_tokens ∩ question_tokens| /
|metadata_tokens|`; empty metadata token sets score zero. Exact symbol matching
uses whole raw question identifiers, not camel/snake parts. No path, route,
RRF-sum, case ID, gold, expected-answer, or oracle-order feature is used.

## Locked arm A behavior

Keep arm A structural resolver selection, candidate clipping/dedupe, atomic
resolver proposal fallback, item accounting, 24,576-byte/64-item pack cap,
4-entity/4-file limits, one proposal per entity, 4,096-byte proposal cap, and
1 MiB cold source-I/O cap unchanged. The resolver receives no gold or metadata
reranking signal. This changes only candidate scheduling.

## P0, run, scoring, and gates

P0 first runs the unmodified arm A selector control against all 24 C0 packs and
must prove 24/24 ordered `(path, sha, start, end, content digest)` parity, zero
gaps/mismatches, and R10 3/3. Then run exactly one hybrid replay over all 24
cases and score separately with the frozen `score_arms.py` using union-byte
exact, legacy single-item exact, macro precision, full tokens, bytes/items.

Integrity must show 24/24 receipts, zero gaps, source hash/offset/UTF-8/content
integrity, proposal containment in its entity, pack/I/O quota compliance, and
R10 3/3. Paired C0/hybrid and oracle comparison will report gained/lost all-gold
cases and diagnose R10/D11/R11 target reach, used-before/remaining and prior
byte-consuming entities.

Decision gates, all required:

- no C0 all-gold case lost in either split;
- R10 remains 3/3;
- at least one newly all-gold case in at least one split;
- macro precision >= C0 separately per split;
- mean full tokens <= 1.25 * C0 separately per split;
- no integrity failure.

Any integrity or gate failure is **NO-GO**. Stop after this one configuration;
no weight tuning, variants, production/index/model changes, commit/push, or
binary p95 campaign.

## Exact commands

```bash
BASE=/home/masis/.cache/zvec-grep/entity-anchored-span-replay-20261126/hybrid-ranking-v1
FINAL=/home/masis/.cache/zvec-grep/fragment-coordinate-repair-20261126/final
OLD=/home/masis/.cache/zvec-grep/entity-anchored-span-replay-20261126
export PYTHONPATH="$OLD/tools:$FINAL/tools:$FINAL/ranking-decision/union-replay/tools"
export LD_LIBRARY_PATH=/home/masis/.local/lib

python3 "$OLD/tools/replay_control.py" --root "$FINAL" --out "$BASE/p0"
python3 "$BASE/replay_hybrid.py" --root "$FINAL" --out "$BASE/hybrid" \
  --arm A --metadata "$BASE/stored-metadata.jsonl"
python3 "$OLD/tools/score_arms.py" --root "$FINAL" --run "$BASE/hybrid" --arm A
# score_arms.py writes $BASE/hybrid/scores and uses its frozen hardcoded
# count_tokens_full and tokenizer paths.
python3 "$OLD/tools/diagnose.py" --root "$FINAL" --run "$BASE/hybrid" --arm A
```
