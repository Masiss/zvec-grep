# Engine port Phase 1 preregistration — A1 + C1 opt-in selection recovery

## Scope

Implement two previously PASS offline policies in the RAG worktree without
changing default behavior:

1. `ZVEC_RAG_ENTITY_CONTINUATION=1` — Rust A1 same-entity source continuation.
2. `ZVEC_RAG_PATH_FACET_RESERVE=1` — C# ARM-C1 path-facet byte reserve.

No commit, push, deploy, index/model/corpus/gold change, ranker-weight change,
scheduler-v1 revival or combined-policy tuning.

## Frozen policy references

- Rust A1:
  `~/.cache/zvec-grep/rag-bottleneck-rust-20261127/PREREGISTRATION-ARM-1.md`
- C# ARM-C1:
  `~/.cache/zvec-grep/rag-csharp-followup-20261127/PREREGISTRATION-ARM-C1.md`
- Held-out v1.3 benchmark SHA-256:
  `2ee2553c81258b2a1d16d392f111f4ff657c882152db2fe9aa1b6f35b7c3c87b`

## A1 exact behavior

In fragment budget selection, after a parent candidate contributes at least one
accepted piece:

- inspect remaining candidates for one companion with identical entity ID, path
  and source SHA256;
- companion source interval overlaps or is adjacent to the parent;
- incremental uncovered cost after clipping is 1..1024 bytes;
- choose lowest `(rank, original order)`;
- process immediately after parent, no recursive companion;
- if it does not fit, log/skip and continue baseline;
- unchanged 24 KiB/64-item caps and flag-off selector.

## C1 exact behavior

Before baseline fill, choose at most one reserve candidate from files absent in
the would-be C0 selection:

- normalize question/path: remove `&` between word chars, split camelCase,
  lowercase alphanumeric tokens, singularize `ies -> y` and trailing `s` except
  `ss`;
- tier 3: if question mentions a `.cs`/`.sql` filename, only exact basename
  matches; no fallback if none;
- tier 2: otherwise normalized full stem >=3 tokens and full phrase in question;
- tier 1: otherwise specific directory component >=2 tokens, not all ignored,
  not all generic, full phrase in question;
- highest tier wins;
- candidate must share >=1 normalized content term with question and cost <=2048;
- choose max shared-term count, then lowest original rank, then fragment ID;
- prepend reserve as a real accepted action before C0 selected actions;
- whole-piece accounting, same-source overlap subtraction, unchanged caps;
- no gold/case ID/entity sum/ranker weight/query expansion.

Frozen stop/ignore/generic sets are in the C1 preregistration and offline code.

## Implementation constraints

- Keep each flag default-off and independent.
- If both flags are enabled, C1 reserve is selected first; A1 may attach a
  companion to baseline parents but must not recursively attach to the reserve.
  This combined behavior must be qualified separately; do not tune it to force a
  result.
- Preserve traceability: selection reason/coverage metadata should identify
  reserve vs companion without changing public schemas unnecessarily.
- Add focused unit/synthetic tests for normalization, tiers, no-fallback,
  adjacency, incremental cap, budget, dedupe/clipping, UTF-8 and default-off
  parity.
- Do not weaken existing tests.

## Phase 1 gates

- `cargo fmt --check`, focused engine tests and release build PASS.
- New tests cover both flags and default-off behavior.
- No repository changes outside the RAG worktree; leave all implementation
  uncommitted for parent review.
- Parent will independently run 20-case Rust A1 and 20-case C# C1 engine replays,
  compare to frozen offline packs, rescore held-out v1.3, and require:
  - Rust A1: HR04 recovered, held-out Rust 8/8 and 10/10 exact, no C0 loss,
    R10 3/3, R09 preserved;
  - C# C1: HC03/HC06 recovered, held-out C# 7/8 and 7/8 exact, no C0 loss,
    D09/D11 preserved;
  - exact/precision non-regression, tokens <=1.10x, zero integrity/mutation;
  - both flags off: 24/24 existing release parity.
- No Phase 2 HC04 query-planner work in this child task.
