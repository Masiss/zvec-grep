# ARM-1 preregistration — rank-position absent-file coverage reserve v1

Frozen before any ARM-1 pack is generated or scored. Exactly one arm is
preregistered; no second variant, constant change, or post-result tuning is
authorized.

## Inputs and identity

- Protocol SHA-256:
  `dfee59d57f8b36e77e595dfa17b40e5b98906931c3202e6ec7d7f6d8fc32c560`.
- Held-out v1.3 `benchmark.json` SHA-256:
  `2ee2553c81258b2a1d16d392f111f4ff657c882152db2fe9aa1b6f35b7c3c87b`.
- Held-out v1.3 `MANIFEST.sha256` SHA-256:
  `3703298dc9d7d4892a584e79d9e9c957529c9a8579895196530ab068d25c0c38`.
- C# v3 development cases SHA-256:
  `8816d5ecfff2bd767d52f3fa62d985e9cedb80518bd9e0b9ff35bc308da4fe7b`.
- Development fixed C0 pools/packs:
  `rag-phase3-benchmark-v3-20261127/{traces,packs}/C0/`.
- Held-out fixed C0 pools/packs:
  `rag-phase5-heldout-eval-20261127/results/evidence/csharp/C0/`.
- Corpora are the existing private development and held-out C# corpora. No
  index, model, binary, daemon, source, default flag, or production state is
  used or changed. This is an offline pack replay only.
- `PREREGISTRATION-ARM-1.sha256` seals this document, all replay/scorer/test
  code, the root-cause ledger, and the independently scored C0 baselines before
  execution. The runner verifies that seal and refuses existing output.

## Evidenced target

`ROOT-CAUSE.md` proves that HC03 and HC06 have complete loaded/ranked/pool
evidence but no selected bytes because earlier C0 actions consume the 24 KiB
budget. HC03's complete candidate is pool rank 29 with 459 bytes remaining;
HC06's first complete pool candidate is rank 124 with 32 bytes remaining. HC04
is pool-partial and out of lane. This arm uses only file occupancy, rank, range,
and source identity; it does not use case IDs, gold spans, gold bytes, question
text, entity sums/caps, ranker weights, or query features.

## Exact policy

For each case, independently:

1. Read the frozen C0 trace and pack. Validate every pool candidate's complete
   source SHA-256, byte bounds, and UTF-8 range boundaries. Validate the C0 pack
   (status/gaps, hashes, content, coordinates, no overlap, 24,576-byte/64-item
   caps). Any integrity failure aborts the arm; there is no fallback.
2. Reconstruct the C0 control by replaying every `context_selected` event in
   trace order using its `content_range`. Clip against already accepted
   intervals on the same `(path, SHA256)`. Require the reconstructed pack to be
   exactly equal to the canonical C0 pack, including item order and content.
3. Let `present_files` be the set of `(relative_path, source_sha256)` keys in
   the canonical C0 pack. From `context_group_items`, consider only candidates
   whose key is not in `present_files`.
4. If none exist, return the canonical C0 pack byte-identically and record
   `no_eligible_absent_file_candidate`. Otherwise choose exactly one reserve
   candidate: lowest original pool `rank`; ties break by lexicographically
   smallest `fragment_id`. Frozen pools have unique ranks, but the tie-break is
   fixed. The reserve uses the candidate's `content_range`.
5. Form an action stream containing the one reserve action and all canonical
   C0 `context_selected` actions. Sort by `(rank, priority, fragment_id)`, where
   reserve priority is 0 and C0 priority is 1. Thus the reserve is inserted at
   its original rank position; no other pool candidate is promoted.
6. Walk the stream in that order. For each action, subtract accepted intervals
   on the same `(path, SHA256)` from its original range, producing ascending
   uncovered pieces. Accept a piece only if the whole piece fits both remaining
   byte and item budgets. Never clip a piece merely to consume leftover budget.
   If a piece does not fit, record `byte_cap` or `item_cap`, accept zero bytes
   for it, and continue to later actions/pieces. Caps remain exactly 24,576
   bytes and 64 items.
7. Emit accepted pieces in processing order with source-derived SHA-256,
   content, and line/byte-column coordinates. Pack metadata is
   `schema_version=1`, `status=ok`, `gaps=[]`, `deduplicated=0`.
8. Validate the output with the same independent integrity checks. Gold is not
   loaded by the replay code.

This policy is a single-file coverage reserve, not a broad scheduler-v1 entity
sum/hard cap, not a multi-route slate, and not a ranker change.

## Execution and scorer

- Run development D01–D12 once each, then held-out HC01–HC08 once each. No
  retries or second replay. Provider/model execution is not involved.
- Score only after all packs are fixed, in a separate gold-aware process.
- Exact containment is union-byte coverage on `(path, SHA256)`. Precision is
  union gold-hit bytes / union delivered bytes per case; macro precision is the
  unweighted case mean. Full tokens use the sealed `count_tokens_full` binary
  and tokenizer over concatenated path/range headers plus item content.
- Score all 12 development and all 8 held-out C# cases. Compare to independently
  rescored C0 under the same v1.3/development benchmarks.
- Snapshot all protected input payload hashes/metadata and repository state
  immediately before and after execution. Any payload or metadata mutation,
  repository change, or staged file fails the mutation gate.

## Frozen KEEP gates

All must pass:

1. At least one of HC03/HC06 changes from not-all-gold to all-gold, and held-out
   exact-span total strictly increases.
2. No development or held-out C0 all-gold case is lost.
3. Exact-span total and macro precision do not regress in either dataset.
4. Mean full tokens are <=1.10x C0 in each dataset.
5. Zero integrity errors and zero protected-input mutations.
6. D09 and D11 remain all-gold.

Any integrity or mutation failure is NO-GO. A completed valid arm that fails any
quality gate is REJECT. This preregistration executes one arm only; regardless
of KEEP/REJECT, stop with no second arm, no third variant, and no tuning after
results. HC04 requires a separately authorized representation/index proposal,
not a selection retry.
