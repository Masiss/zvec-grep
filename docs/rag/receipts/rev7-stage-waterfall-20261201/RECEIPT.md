# Gold-byte waterfall — one trace, one coordinate system

**2026-12-01 · offline accounting on the accepted Rev7 v3 trace** (`e0ad727c…`), gold table
`5506e5df…`, 240 cases / 301 spans / 212 667 gold B. No new retrieval, no engine change. Executable:
`~/.cache/zvec-grep/rev7-waterfall-20261201/waterfall.py`, output `waterfall.json`.

Every row is a **union of covered gold bytes** over the same on-disk coordinates as the gold spans
(verified per span against the frozen `cov_pack`). Because the passes are not independent filters,
the table is a waterfall, not an additive explanation.

| stage | gold B covered | vs previous | share |
|---|---:|---:|---:|
| candidate pool offered to the selector | 181 351 | — | 85,3 % |
| baseline pass kept | 127 489 | −53 862 | 60,0 % |
| A0 re-pack (TES + baseline actions) | 141 218 | +13 729 | 66,4 % |
| Final re-pack (reserves + A0 actions) | 159 010 | +17 792 | 74,8 % |
| written pack (overlay + writer) | 161 751 | +2 741 | 76,1 % |

**Exact closure:** written 161 751 + in-pool-not-written 22 582 + outside-pool-not-written 28 334 =
212 667. Pool miss 31 316 splits into 28 334 never delivered and 2 982 delivered by the direct-file
overlay outside the candidate windows.

**Cross-pass displacement.** The later passes recover **35 079 B** of the baseline pass's skips but
drop **3 558 B** that the baseline pass had kept. So "final" is a re-pack, not baseline plus
additions; a claim that a later pass only adds is wrong at this scale.

## Crosswalk with the earlier audits (no number is re-derived here)

| band | source | note |
|---|---|---|
| 22 582 in pool, not written | `stage-loss-20261130` | reproducible |
| of that: 22 019 absent before the overlay, 563 removed by the overlay byte cap | `rev7-selector-fate-20261201` | final-kept multisets matched the pre-overlay base in 240/240 |
| of the 22 019: 18 457 refused by the baseline byte cap, 3 167 by the final cap, 391 by the A0 cap, 4 without a logged admission visit | `rev7-selector-fate-20261201` | 28 affected cases |
| 31 316 outside the pool | `stage-loss-20261130` | 28 334 never delivered + 2 982 overlay-delivered |
| 21 215 of 27 637 newly reachable d200 B sit in files the d50 pool already had | `rev7-route-pressure-20261201` | right file, wrong fragment |

## What is measurable now, and what is not

Measurable on the existing trace: pool membership, per-pass kept bytes, written bytes, per-span
displacement between passes, and the overlay's own adds/drops.

Not measurable from these artifacts: whether the 28 334 outside-pool bytes have a covering fragment
**in the index** at all (a fragment-level index probe, not a query replay); the internal ordering
inside `select_with_companions` / reserve planning beyond the recorded pass events; assertion-level
loss attribution at intermediate stages (the frozen scorer only scores written packs).

## Addendum — loss attributed to the step that dropped it

Two offline passes on the same trace and gold table, no retrieval. Scripts
`~/.cache/zvec-grep/rev7-waterfall-20261201/outside_pool_split.py` and `loss_attribution.py`.

Coordinate identity first, because it decides whether the question is answerable: the trace's
`loaded.entity_range` and `context_group_items.range` pair by `fragment_id` with delta `(0, 0)` over
**92 200** pairs, 0 unmatched. `fragment_id` → path is also total: 92 200 raw fragment ids, 0 unmapped.

| bucket | gold B | share | cases | paths | what dropped it |
|---|---:|---:|---:|---:|---|
| delivered in the pack | 161 751 | 76,1 % | 211 | 168 | — |
| offered, selector did not deliver | 22 582 | 10,6 % | 30 | 28 | step 4: 24 KiB / 64 item caps |
| entity loaded, **its slice not retrieved** | 14 447 | 6,8 % | 10 | 9 | step 1: fragment-level recall |
| a fragment of the file was hit, no retrieved entity covers the bytes | 8 098 | 3,8 % | 25 | 20 | step 1 + index segmentation |
| no fragment of the file was hit at all | 5 789 | 2,7 % | 12 | 10 | step 1: file-level recall |

The three recall buckets sum to 28 334, exactly the `neither` band of the waterfall. The five buckets
sum to 212 667.

**No bucket is an index gap.** Every path in the last bucket is loaded in other cases of the same
corpus (2 to 58 cases each), so those files are indexed and searchable; this query's two routes simply
returned nothing from them. The largest files in that bucket: `clap_derive/src/dummies.rs` 1 669 B
(loaded in 38 cases), `examples/escaped-positional.rs` 1 006 B (7), `OrganizationManyTree.cs` 712 B (58).

**The fragment-level bucket is concentrated:** `ApproveCommand.cs` 5 208 B and `SettingController.cs`
4 921 B carry 10 129 of its 14 447 B. The entity was in hand; the slice that holds the gold was not the
fragment retrieval returned.

## Addendum 2 — the funnel, stage by stage

Exact cross-tab of every gold byte over three predicates (inside a loaded entity range, inside a
delivered candidate slice, inside the written pack). Sum 212 667 in all seven populated cells.

| in entity | in pool slice | in pack | gold B | share |
|---|---|---|---|---:|
| yes | yes | yes | 158 756 | 74,7 % |
| yes | yes | no | **22 582** | 10,6 % |
| yes | no | no | **14 447** | 6,8 % |
| no | no | no | **13 887** | 6,5 % |
| no | no | yes | 2 512 | 1,2 % (overlay) |
| yes | no | yes | 470 | 0,2 % (overlay) |
| no | yes | yes | 13 | 0,0 % |

Funnel: gold **212 667** → inside a loaded entity **196 255** (92,3 %) → inside a pool slice
**181 351** (85,3 %) → delivered from the pool **158 756** (74,7 %); the direct-file overlay adds
**2 982** B from outside the pool, so the pack carries **161 751** (76,1 %).

Loss by stage, which is what "where is it lost" means:

| stage that dropped the byte | gold B | % of gold | % of all loss |
|---|---:|---:|---:|
| 1 — recall: no loaded entity covers the bytes | 13 887 | 6,5 % | 27,3 % |
| 3→4 — entity loaded, its slice never entered the pool | 14 447 | 6,8 % | 28,4 % |
| 5 — in the pool, the selector caps cut it | 22 582 | 10,6 % | 44,3 % |
| **total lost** | **50 916** | **23,9 %** | 100 % |

Concentration, because the stage mix is not uniform across cases:

| case | lost B | slice never pooled | selector cut | delivered |
|---|---:|---:|---:|---:|
| `B64-csharp15` | 7 531 | 5 205 | 2 326 | 2 800 |
| `B64-csharp10` | 6 809 | 4 921 | 1 888 | 1 890 |
| `B64-rust2` | 3 469 | 0 | 3 469 | 815 |
| `v31-H3C11` | 2 196 | 0 | 2 196 | 1 699 |
| `B64-rust10` | 1 744 | 1 314 | 430 | 5 851 |

Two cases carry 14 340 B (28,2 % of all loss) and 10 126 B of the slice bucket (70 % of it). Two other
cases lose everything they lose to the selector cap. Any single lever therefore cannot be evaluated on
the aggregate alone.

**Correction.** An earlier version of this addendum reported `14 917 / 8 204 / 8 195` for the same
band. That pass tested entity coverage before the raw-hit test and merged two different recall
failures into one bucket. The totals were right (31 316 outside the pool) but the attribution was not;
the table above supersedes it.
