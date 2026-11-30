# Errata — initial L3/h1 attribution was invalid (2026-11-30)

The initial `clip4.py` result and the accompanying claim "20 545 B budget-driven narrowing" are **withdrawn**.

Root cause: the compact `sel` rows were parsed from the `range` field, which is the entity range, not `content_range`.
The script compared those entity ranges against pack item ranges. The reported 3,708 narrower items were therefore mostly
fragment windows inside larger entities; this does not establish budget truncation. Likewise `lost_to_budget` was a
tautological classification (bytes absent from the pack are by definition uncovered by delivered items), not an
attribution of which selector/writer stage removed them. **No causal claim follows from the 20 545 B number.**

`context.rs` shows the actual contract: `clip_fragment_overlap` runs during selection, and `write_verified_pack` writes
the selected items. The `context_selected` trace emits both `range` and `content_range`; the old compactor retained only
`range`. The correct check must compare candidate `content_range`, final selected `content_range`, and packed ranges, on
the same source coordinate system, to attribute each missing byte to (a) overlap clip, (b) budget skip, or (c) absent
candidate. A new depth-50 dump retaining both ranges has been launched; until that finishes, L3/h1 is **UNRESOLVED**.

`l3h1.json` is retained only as a record of the invalid attempt; its verdict is `INVALID_MEASUREMENT`, not POSITIVE.
