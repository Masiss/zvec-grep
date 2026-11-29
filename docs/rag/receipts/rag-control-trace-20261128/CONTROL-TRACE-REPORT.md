# Control trace audit — H3R03 / H3C11 on saved v3.1 traces

Scope: read-only on saved `~/.cache/zvec-grep/h3r10-index-fix-20261127/v31-quality/{H3R03,H3C11}/TES.trace.jsonl` and `TES.json`. No query, no build, no index read, no engine/source/policy/cap/rank change. Diagnostic added is test-only: `audit_controls_v2.py` with `self_test`.

## Sufficiency note

The saved v3.1 `RESULTS.json` records **H3R03 3/5** and **H3C11 3/9**, both `semantic_all_gold=false` for TES. I still used the two requested cases as controls, but I do not label them TES-sufficient under the v3.1 receipt.

## Trace fields and missing information

Trace has ranks, `content_range`, `context_group_items`, and `context_selected`; it does **not** record a rejection reason for items not selected. I therefore added a test-only diagnostic that replays the saved policy from trace/source bytes:

- `loaded → context_group_items` absence ⇒ `before_selection`;
- zero clipped remainder against earlier selected ranges ⇒ `duplicate_overlap`;
- otherwise, `used + clipped_cost > 24576` ⇒ `byte_cap`;
- item cap at 64 and unexplained are also emitted but did not occur.

Diagnostic self-test PASS. It does not alter rank, cap, or selection policy.

## Useful dropped fragments — first decision

“Useful” = candidate range contains a literal assertion occurrence from the frozen benchmark case. Only candidates present in the pool and absent from the final pack are listed.

### H3R03 (2 fragments)

| rank | assertions covered | first decision | selector used | clipped cost | over budget by |
|---:|---|---|---:|---:|---:|
| 81 | 3, 4 | `byte_cap` | 24,555 | 1,770 | 1,749 |
| 207 | 3, 4 | `byte_cap` | 24,555 | 573 | 552 |

### H3C11 (5 fragments)

| rank | assertions covered | first decision | selector used | clipped cost | over budget by |
|---:|---|---|---:|---:|---:|
| 55 | 5, 6, 7, 8 | `byte_cap` | 23,682 | 1,167 | 273 |
| 80 | 0, 1, 2, 3 | `byte_cap` | 23,682 | 1,742 | 848 |
| 82 | 0, 1, 2 | `byte_cap` | 23,682 | 1,800 | 906 |
| 139 | 2, 3, 4, 5 | `byte_cap` | 23,682 | 1,746 | 852 |
| 152 | 3, 4, 5 | `byte_cap` | 23,682 | 1,783 | 889 |

No useful dropped fragment was eliminated before selection, and none was treated as duplicate/overlap. All seven were still in the ranked pool and were rejected only when the byte budget had been reached by earlier selections.

## Byte accounting check

| Case | Selector used at end | Actual byte union of selected clipped ranges | Scorer `delivered_union_bytes` | Raw − union |
|---|---:|---:|---:|---:|
| H3R03 | 24,555 | 24,555 | 24,555 | 0 |
| H3C11 | 23,682 | 23,682 | 23,682 | 0 |

Because the recovery selector clips overlapping pieces before accepting them, the selected `content_range`s are disjoint. The raw sum of the clipped costs therefore equals the true byte union; no overcount was found in these controls. The dropped fragments were rejected against the selector’s own running cost, which matches the final union here.

## Artifacts

- `audit_controls_v2.py` (test-only diagnostic, self-test PASS)
- `CONTROL-TRACE-AUDIT-V2.json` (per-fragment reasons and byte numbers)
- Prior exploratory replay `audit_controls.py` / `CONTROL-TRACE-AUDIT.json` is superseded; it assumed the wrong selector path and is not used for conclusions.

No source tree change, no commit, no build/query/index/metadata/default change.
