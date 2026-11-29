# Bottleneck investigation final report

## Verdict

**DONE for the bounded investigation and C# follow-up. Rust A1 and C# ARM-C1
KEEP offline; HC04 remains a query-planning/recall problem.**
No production, repository, index, model, daemon or default-flag change.

## Key finding: benchmark gold defects explained most apparent loss

Before any arm, source review found and versioned three held-out errata:

- v1.1 semantic HC02 correction (preserved from the prior Phase 5 review).
- v1.2: trim leading indentation and trailing whitespace/newline from gold content
  coordinates to match fragment content semantics.
- v1.3: narrow HR01 to three code-evidence spans and HR05 to function code,
  excluding doc comments. One excluded HR01 comment contradicted the code.

On unchanged C0 packs:

| Split | v1.1 all-gold | v1.3 all-gold | Change caused by benchmark validity |
|---|---:|---:|---:|
| C# | 4/8 | 5/8 | HC07 boundary/indentation correction |
| Rust | 2/8 | 7/8 | HR03/HR07/HR08 boundary + HR01/HR05 code-evidence corrections |

Frozen v1.3 identity:

- benchmark SHA-256:
  `2ee2553c81258b2a1d16d392f111f4ff657c882152db2fe9aa1b6f35b7c3c87b`
- manifest SHA-256:
  `3703298dc9d7d4892a584e79d9e9c957529c9a8579895196530ab068d25c0c38`

## Real remaining losses after v1.3

- Rust HR04: full evidence in pool, but a same-entity continuation fragment at
  rank 261 adds 598 bytes after 24,571/24,576 bytes are already used.
- C# HC03: full rank-29 candidate costs 1,034 bytes with only 459 remaining.
- C# HC06: full rank-124/147 candidates with only 32 bytes remaining.
- C# HC04: 1,275 bytes `[1882,3157)` are absent from the pool; representation
  loss, not selection.

## Rust lane — KEEP offline

Preregistered A1 attaches at most one same-entity/path/SHA overlapping or adjacent
companion to a selected parent, with 1..1024 incremental bytes and no recursive
companion. It uses no query/gold feature and leaves caps unchanged.

| Dataset | All-gold C0 → A1 | Exact C0 → A1 | Precision C0 → A1 | Tokens C0 → A1 |
|---|---:|---:|---:|---:|
| Held-out Rust | 7/8 → **8/8** | 9/10 → **10/10** | .088458 → .091497 | 7872.125 → 7872.125 |
| Development Rust | 2/12 → 2/12 | 7/30 → 7/30 | .035356 → .035358 | 7873.167 → 7852.917 |

- HR04 recovered; no C0 all-gold loss.
- R10 3/3 and R09 preserved.
- Control parity 20/20; independent 40-pack audit zero errors.
- Zero protected-input mutations.
- Artifacts: `rag-bottleneck-rust-20261127/`.

## C# lane — REJECT

The child preregistered one rank-position absent-file reserve arm. The invalid
first implementation was preserved and corrected before the only valid replay.
The valid arm inserted no actual byte reservation and was a semantic no-op:

- 20/20 ARM-1 packs equal C0 semantically.
- Held-out remains 5/8 all-gold and 5/8 exact.
- Development remains 2/12 all-gold and 5/25 exact.
- Only recovery and exact-increase gates fail; integrity, mutation,
  non-regression, tokens and D09/D11 pass.
- 9/9 synthetic tests, 20/20 controls, 221-file artifact manifest verified.
- Independent parent review agrees with REJECT.
- Artifacts: `rag-bottleneck-csharp-20261127/`.

No second arm was run because the lane preregistration fixed a one-arm stop rule.

## C# follow-up ARM-C1 — KEEP offline

A separately preregistered path-facet byte reserve fixes the actual starvation
mechanism. It matches exact filenames, >=3-token stems, or specific >=2-token path
components, chooses one <=2 KiB candidate by content-term coverage, and prepends
it as a real byte reserve before unchanged C0 fill.

| Dataset | All-gold C0 -> C1 | Exact C0 -> C1 | Precision C0 -> C1 | Tokens C0 -> C1 |
|---|---:|---:|---:|---:|
| Held-out C# | 5/8 -> **7/8** | 5/8 -> **7/8** | .030494 -> .044102 | 6555.25 -> 6521.125 |
| Development C# | 2/12 -> 2/12 | 5/25 -> 5/25 | .015823 -> .023989 | 6609.333 -> 6563.417 |

- HC03 and HC06 both become all-gold; no C0 all-gold loss; D09/D11 preserved.
- Only HC03/HC06 change in held-out; D07/D12 change in development.
- 6/6 tests, 20/20 controls, independent 40-pack audit, 3,706 protected files
  with zero mutations.
- Artifacts: `rag-csharp-followup-20261127/`.

### HC04 final diagnosis

The index contains three entities covering the function, but C0 raw recall returns
only the first and third. The missing middle entity `[1575,3455)` contains the
contract/leave/timekeeping blocks. Identifier FTS or semantic facet decomposition
can recall it; rank-only selection then drops late candidates. Therefore HC04 is
query understanding/schema linking plus route-aware source completion, not an
extraction or reindex defect.

## Current bottleneck after the investigation

1. **HC04 query planning/recall:** the natural-language facet list does not retrieve
   the middle SQL entity. Useful subqueries or schema/entity linking are required;
   route-aware source completion is then needed to keep the complementary
   fragments within budget.
2. **Integration:** Rust A1 and C# ARM-C1 close their held-out splits offline
   (Rust 8/8, C# 7/8), but neither is ported into the engine and neither has
   runtime/p95 qualification.

## Next authorized decisions

- A separate HC04 query-planning/schema-linking and multi-route source-completion
  preregistration; no reindex is currently justified.
- Optional opt-in engine port of Rust A1 and C# ARM-C1 with default-off parity,
  unit tests and held-out/runtime validation.

No commit, push or deployment was made. Both worktrees remain clean.
