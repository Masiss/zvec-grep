# Phase 4 R11 — frozen preregistration

Run ID: `rag-phase4-r11-20261127`
Arm: `late-pair` (`rust_late_overlap_nonexpanding_pair_v1`)
Status at freeze: code and synthetic tests complete; **no candidate pack, ledger, score, or replay result exists**.
Authorization: exactly one Phase 4 R11 arm from `docs/rag/rag-implementation-plan-20261126.md`. No Phase 3/5/6, second arm, production action, or tuning.

## Frozen identity

- Fixed pool root: `/home/masis/.cache/zvec-grep/fragment-coordinate-repair-20261126/final`.
- Fixed Rust cases SHA-256: `c6e1a7e7441bb6ad235271bddfb5ed7ac6c6729d61c31e361d7dfd4f984885a1`.
- Fixed C# cases SHA-256: `27626109fe4d2bf02beec474809424bbd58dd5a2b709263c6dde0926a4a9c311`.
- Pool: `traces2/{rust,csharp}/G1K4/*.jsonl`, stage `context_group_items`, first occurrence per `fragment_id`.
- C0: `packs/{rust,csharp}/G1K4/*.json`; these are the only baseline packs.
- Source corpora, all fixed traces/packs/cases, resolver, tokenizer, model, and token counter: 3,041 files / 273,798,915 bytes hashed before replay in `inputs/input-manifest-before.json`; source frozen `SHA256SUMS` verified 8/8 OK.
- Resolver SHA-256: `32665259f9b43447f9b024a0df918203a99a1ea17571c916f88a71e6ca706395` (existing locked arm-A resolver).
- Tokenizer SHA-256: `107bbdcbad4bff1d299b7a4c3a2fb17c52890688b7dd0e4c9deab79d3c4f3d45`.
- Model SHA-256: `75cf7a6c2171b230ad19b1e7d8e0b1aee86da5a02af8e7cacedd9921d227623c`.
- Full-token counter SHA-256: `0e1f190ac741bd683867a903f9312f9d5c07b05aa6fb039bc4fe48bb04276372`.
- Main worktree `main` @ `7a2d1ba`; research worktree @ `6b6f294`; both clean, no staged files. Work remains read-only with respect to Git.
- Code/support/test/input-manifest hashes: `CODE-INPUT-SHA256SUMS`.

## Motivation and prohibited mechanism

R11 forensics show a late same-entity prefix (`validator.rs` rank 66) was needed with rank 10, while scheduler-v1 rescued R11 by broad entity priority but starved R10 and D11. This arm therefore does **not** use entity RRF sums, route counts, path/query match bonuses, broad entity priority, global entity quotas beyond the existing resolver quota, or a new declaration cap. It makes one local, budget-paying pair exchange only.

## Exact algorithm

The policy is **Rust-only**. C# is not scheduled by this rule.

1. Deduplicate the fixed Rust pool by first `fragment_id`; scan by the pool's unchanged integer `rank`, then original pool index. Do not alter scores or retrieve new candidates.
2. Use the existing arm-A selector/resolver mechanics: source-identity clipping and interval dedupe; at most four attempted entities, four cold files, 1 MiB cold bytes per case; at most one resolver attempt per entity; smallest containing declaration <=4096 bytes, ties by start/kind/name; original fallback. The 24,576-byte and 64-item pack limits are unchanged.
3. Before processing an anchor, consider a pair only when all are true:
   - `split == rust`;
   - anchor rank is 1..16 (`ITEM_BUDGET // 4`);
   - anchor entity was already attempted by an earlier processed fragment, and has not already been paired;
   - anchor original remainder is nonempty and fits both caps.
4. A companion must have rank >=65 (`ITEM_BUDGET + 1`), the same `entity_id`, `path`, and `file_sha256`, and **strictly overlap** the anchor's original `content_range` (`min(end) > max(start)`). Merely touching is insufficient. Its current unblocked original cost must be positive, and anchor plus companion must fit both caps.
5. Examine eligible companions in ascending `(rank, fragment_id)`. Use the first companion for which a victim exists and both caps fit; otherwise continue to the next companion.
6. A victim must be an unprocessed candidate with rank strictly between anchor and companion, a different `entity_id`, and a different `path` from the anchor. Compute its current unblocked original pieces/cost against intervals before the anchor. It must have positive cost, cost **>= companion cost**, and fit both caps by itself in the current state.
7. Choose the victim by `(victim_cost - companion_cost, victim_rank, victim_fragment_id)`, all ascending. Skip exactly that victim. Process the anchor, then the chosen companion, through the same locked selector. Both use original fallback because their entity is already attempted. Resume ordinary rank scanning. At most one pair is allowed per entity per case.
8. No gold span, source_ref, expected answer, case ID, or per-case score is read by the policy. Case ID is used only to locate the fixed trace and name output. There are no query-language heuristics or hard-coded paths/entity IDs.

### Budget accounting and why this avoids scheduler-v1

Let `A` be anchor accepted original bytes, `C_before` companion unblocked original bytes before the anchor, `C_after` companion bytes accepted after anchor clipping, and `V` victim original bytes. Eligibility guarantees `V >= C_before >= C_after`. Relative to processing only the anchor and later reaching the victim, the pair's byte delta is therefore `C_after - V <= 0`; it cannot increase source-byte occupancy. Every accepted piece still passes the fixed caps. The ledger records `A`, `C_before`, `C_after`, `V`, projected delta, actual delta, used-before/after, and item counts. Different-file victims avoid the documented R10 intra-file crowding mechanism; one pair per already-attempted entity avoids broad entity monopolies and new resolver expansion.

## C# mandatory regression

The policy has no C# execution path. Copy all 12 fixed C# C0 packs byte-for-byte to the candidate location, hash-compare each, and independently score D11 with the same gold-aware scorer and full-token counter. D11 must remain 1/1 all-gold and byte-identical. This is explicit regression evidence, not a skipped case.

## Metrics and acceptance gates

Gold is read only by `tools/score_gate.py`, separately from replay.

- Exact: a gold byte span is exact when the union of delivered intervals for its `(path, sha)` wholly contains it.
- Precision: per-case unique delivered gold bytes / unique delivered source bytes; macro precision is the unweighted mean across cases. Micro precision is also reported as a secondary check.
- Tokens: existing `count_tokens_full` over serialized `[path:start_line-end_line]\ncontent\n` chunks, exactly as prior receipts; compare split mean candidate tokens to C0 mean.
- Integrity: status/gaps, source hashes, bounds, UTF-8, exact content and line/column coordinates, no overlapping/duplicate delivered bytes, <=24,576 unique bytes, <=64 items, resolver proposals within entity and <=4096 bytes, all pair invariants, zero input mutations, all C# packs byte-identical.
- Per-case wins/losses, byte/token changes, pair ledgers, and C0/candidate scores are retained.

All gates must pass for `KEEP`:

1. R11 exact/all-gold 3/3.
2. R10 exact/all-gold 3/3.
3. R09 remains all-gold with no exact-span or gold-byte-coverage loss.
4. No Rust C0 all-gold case is lost.
5. Rust total exact spans do not regress.
6. Rust macro precision does not regress (micro non-regression is an additional check).
7. Rust mean full tokens <=1.10x C0 mean.
8. C# D11 remains exact/all-gold 1/1 and all 12 C# packs are byte-untouched.
9. Zero integrity gaps and zero frozen-input mutations.

A quality-gate failure yields `REJECT`. An operational/input failure preventing a valid single replay or score yields `INCONCLUSIVE`; it is not relabeled as a quality rejection.

## Stop rule

After synthetic tests and hash freeze, run the 12-case Rust replay exactly once, then score once. Do not inspect intermediate case results to alter behavior. Do not run another arm, retry a quality-failing replay, tune constants/features/tie-breaks, broaden scope, or compare alternate rules. An operational failure stops with `INCONCLUSIVE` unless the owner authorizes recovery. Finish with a report and `KEEP`, `REJECT`, or `INCONCLUSIVE` verdict. No repository edits, commits, deployment, reindex, model/ranker/index change, or Phase 3/5/6 work.
