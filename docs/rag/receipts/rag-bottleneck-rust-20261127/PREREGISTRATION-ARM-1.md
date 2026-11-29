# Rust lane arm 1 preregistration — same-entity source continuation

Frozen before replay. Policy uses no gold, case ID, query text or score constant.

## Inputs

- Investigation protocol SHA-256:
  `dfee59d57f8b36e77e595dfa17b40e5b98906931c3202e6ec7d7f6d8fc32c560`
- Held-out v1.3 benchmark SHA-256:
  `2ee2553c81258b2a1d16d392f111f4ff657c882152db2fe9aa1b6f35b7c3c87b`
- Held-out v1.3 manifest SHA-256:
  `3703298dc9d7d4892a584e79d9e9c957529c9a8579895196530ab068d25c0c38`
- Rust development cases SHA-256:
  `c6e1a7e7441bb6ad235271bddfb5ed7ac6c6729d61c31e361d7dfd4f984885a1`

## Root cause

Held-out HR04 gold is fully covered by two pool fragments from the same entity:

- rank 7: bytes [946, 2711), selected;
- rank 261: bytes [2427, 3309), same entity/path/SHA;
- after overlap clipping the second fragment adds 598 bytes;
- it is considered after 24,571 of 24,576 bytes have been used and is dropped.

All 10 v1.3 Rust gold spans are full by pool. No representation arm is justified.

## Policy A1

1. Deduplicate `context_group_items` by fragment ID, preserving trace order.
2. Baseline candidate priority is `(rank, original_order)`.
3. Keep the existing same-source overlap subtraction, 24 KiB byte cap and
   64-piece cap.
4. Whenever a baseline candidate contributes at least one accepted piece, inspect
   remaining candidates for **one** companion satisfying all of:
   - identical `entity_id`, path and source SHA256;
   - source interval overlaps or is adjacent to the parent interval
     (`companion.start <= parent.end` and `companion.end >= parent.start`);
   - 1..1024 incremental uncovered bytes after clipping against all selected
     pieces;
   - not already consumed as a companion.
5. Choose the companion with lowest `(rank, original_order)` and process it
   immediately after the parent. Do not recursively attach another companion.
6. If the companion does not fit, log the skip and continue baseline selection.
7. No rank score, query token, gold span, case ID or budget weight is changed.

This differs from the earlier R11 development arm: A1 is query-blind, applies to
every parent, requires source adjacency/overlap, and permits one companion of at
most 1 KiB rather than a case-specific pair.

## Evaluation

- Control must first reproduce ordered selected intervals for all 20 frozen Rust
  cases (12 development + 8 held-out).
- Score A1 on both sets with union-byte exact containment, macro precision, full
  tokenizer counts, pack integrity and protected-input hashes.
- KEEP only if:
  - HR04 becomes all-gold and held-out Rust exact spans rise from 9/10 to 10/10;
  - no C0 all-gold case is lost in development or held-out;
  - R10 remains 3/3 and R09 is preserved;
  - exact and macro precision do not regress in either set;
  - mean tokens <=1.10x C0 in each set;
  - zero integrity errors and zero protected-input mutations.
- This is the only valid arm in this lane. If it fails, report NO-GO; do not tune
  constants or add a companion variant.
