# C# follow-up report — selection fixed offline; HC04 is query understanding

Verdict: **ARM-C1 KEEP offline. Held-out C# 5/8 -> 7/8. HC04 remains a recall/query-planning problem.**

## ARM-C1 result

Policy: strict normalized path-facet match (exact filename, >=3-token stem, or
specific >=2-token component), content-term coverage, one candidate <=2 KiB,
prepended as a real byte reserve before unchanged C0 fill.

| Dataset | All-gold C0 -> C1 | Exact C0 -> C1 | Macro precision C0 -> C1 | Mean tokens C0 -> C1 |
|---|---:|---:|---:|---:|
| Held-out C# | 5/8 -> **7/8** | 5/8 -> **7/8** | .030494 -> **.044102** | 6555.25 -> **6521.125** |
| Development C# | 2/12 -> 2/12 | 5/25 -> 5/25 | .015823 -> **.023989** | 6609.333 -> **6563.417** |

- HC03 and HC06 both become all-gold.
- No C0 all-gold loss; D09/D11 preserved.
- Only HC03/HC06 change in held-out; D07/D12 change in development.
- Six synthetic tests pass; 20/20 C0 controls reconstruct exactly.
- Independent 40-pack audit: zero integrity/control/score errors.
- 3,706 protected files / 221,626,823 bytes: zero payload or metadata mutations.
- One valid replay; no tuning or second C1 variant.
- Two pre-arm implementation failures are preserved; neither produced a pack.

## HC04 root cause

Gold is the whole SQL function `[0,4181)`. The index contains three entities:

- `[0,1882)` lines 1–77;
- `[1575,3455)` lines 71–113;
- `[3157,4182)` lines 108–130.

C0 raw recall returns only the first and third. The middle entity contains the
contract/leave/timekeeping `INSERT` blocks and is absent from every C0 candidate
stage. This is **not extraction/index loss**: exact FTS queries for `ContractLabors`,
`CbLeaveRequests`, `CbTimekeepingSummaryDistincts`, and `Holidays` recall it.

Further measurements:

- Identifier FTS decomposition recalls the middle entity and selects
  `[1575,4182)`.
- Semantic facet decomposition recalls all three entities into loaded/ranked,
  but rank-only global fill selects none of them because their fused ranks are
  late.
- Minimal decomposition using only `facet + records selected` does not preserve
  the middle entity through fusion.
- `preview=detail` can display the middle entity through structure expansion even
  when it is absent from raw evidence; it is not a valid recall receipt.

Therefore HC04 needs **query understanding/schema linking plus route-aware source
completion**, not reindexing and not another rank weight:

1. Turn the natural-language facet list into useful retrieval subqueries or link
   domain terms to SQL/table identifiers.
2. Preserve/union candidates across those routes.
3. Reserve/select the complementary fragments of a source that is supported by
   multiple facets instead of letting late global ranks starve them.

## Limitations

- Offline pack replay only; no engine port, runtime flag, p95 or deployment.
- ARM-C1 uses path/query text and candidate content, but no gold or case IDs.
- HC04 is diagnosed but not fixed in this follow-up.
- No repository, index, model, daemon or production change.

Artifacts: `PREREGISTRATION-ARM-C1.md`, `CORRECTION-C1-001.md`,
`ARM-C1.sha256`, `RUN-C1.json`, `GATES.json`, `audit/PARENT-AUDIT.json`,
`audit/mutation-c1.json`, `packs/C1/`, `ledgers/C1/`, `scores/`, and HC04 facet
traces under `traces/`.
