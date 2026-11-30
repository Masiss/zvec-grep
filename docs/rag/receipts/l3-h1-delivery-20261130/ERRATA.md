# Errata — L3/h1 attribution and provenance (2026-11-30)

## Initial analysis withdrawn

The initial `clip4.py` result and the claim “20 545 B budget-driven narrowing” are withdrawn. The compact `sel.range` is an entity/decoded-coordinate range, not the source-absolute `content_range`; comparing it with packed source ranges does not establish writer truncation. The `lost_to_budget` label was not stage attribution.

## Corrected run and findings

Use `l3h1.json`, `analysis.json`, `analysis.json`'s per-case rows, and `run-manifest.json` as the current machine-readable result. The 240-case depth-50 run passed all commands; packs were byte-identical to the frozen arm in 240/240 cases, and selected `content_range` matched pack ranges in 240/240.

Gold fates over 301 spans / 212,667 bytes:

- candidate windows: 181,351 B; final selected/packed: 161,751 B;
- candidate-but-not-finally-selected: 22,582 B (cause not attributable from this post-overlay trace);
- neither in candidate windows nor delivered: 28,334 B;
- selected outside candidate union: 2,982 B from 229 direct-file items;
- full spans: 253 candidate → 229 packed.

The accounting is 158,769 B candidate-and-selected + 22,582 B candidate-not-selected + 2,982 B selected-outside-candidate + 28,334 B neither = 212,667 B. Therefore undelivered gold is 50,916 B = 22,582 + 28,334; the 2,982 B supplements delivery and is not loss.

The 84,199 figure is a count of candidate-fragment gold-byte instances outside the corresponding identity's final range, not unique source bytes. All 84,199 are covered by earlier final selected gold-bearing items, so this measured subset is not net lost evidence. The reproducible *descriptive* first-prior-covering-item split is 27,423 B direct-file / 56,776 B fragment / 0 B both. It does not identify which internal selection/overlay operation caused the range difference. Do not label this a causal `clip_fragment_overlap` loss result.

## Coordinate and source checks

`ranked.fragment_range` is entity-relative and `context_group_items.content_range` is source-absolute. Of 92,200 identities, 59,682 have `Full` and no byte range; of 32,518 parseable ranges, 32,453 differ by same-length translation across 869 entity origins, and 65 match. The earlier 35,406 figure and “3-byte shift” attribution to this pair are wrong.

The actual +3 shift is between decoded/entity `context_group_items.range` and source-absolute `content_range` on BOM files: 17,719/92,200 rows. All coverage uses `content_range`, never `range`.

Source validation: all 243 referenced source-file SHA-256 values matched; all 205 gold spans that contain a text payload matched those exact bytes at the stated offsets. Another 96 spans have no text payload and were not independently byte-verified.

## Overlay and causal limits

`ZVEC_RAG_DIRECT_FILE_HEADERS=1` was enabled. The pack's `deduplicated` field is overwritten by the direct-file overlay's 400 skip-count increments across 118 packs. It combines missing source ranges, fully covered base items, and byte/item-cap skips; some increments are per segment, not per distinct item. Independent pack audit found zero exact `(relative_path, source_sha256, range)` duplicate items and zero gaps in all 240 packs, so the 400 count is not 400 duplicate requests. The 22,582 B candidate-not-final channel cannot be split into base-selector rejection versus overlay behavior from the post-overlay trace. The remaining 28,334 B was already absent from candidate content windows; it is an acquisition/content-window gap, distinct from overlay displacement. No pipeline-level “zero dedup loss” conclusion is made.

The final selected list also follows `ZVEC_RAG_TARGETED_EVIDENCE=1` and `ZVEC_RAG_ANSWERABILITY_RESERVE=1`; `ZVEC_RAG_BUDGET_SELECT=1` is set but Fragment mode takes precedence. Do not infer “selector ran to exhaustion” from final item count <64.

## Provenance and next step

The exact executed runner is `run-l3-d50-rerun.py` (SHA in `run-manifest.json`); raw dumps/packs are preserved under `/home/masis/.cache/zvec-grep/l3-h1-delivery-20261130/raw` with `raw-artifact-manifest.json`. The binary SHA is recorded. High-reasoning review narrowed the likely build-time HEAD to `00ee48cd` from binary/rlib mtimes and verified an empty `rust/` diff to reviewed commit `c5051e38`; exact build commit/compiler remain unattested. The old runner inherited `os.environ`, and as-executed benchmark/environment hashes were not captured. Current reconstructed hashes are explicitly marked post-run only. Call-graph review used worktree `work/recover-rag-evidence-20261126` at `c5051e38`; the current `main` tree does not contain that selector implementation.

Next is a no-behavior-change diagnostic: instrument pre-overlay selection, direct-file accepted/skipped items with reason codes, and final writer input/output. Keep the current public behavior unchanged during measurement. First verify a 240/240 byte-identical baseline, then assign every span's fate; only after that should a size-aware selector change be proposed and independently reviewed.

Independent high-reasoning plan review: **GO for trace-only instrumentation, conditions C1–C6** (see `PLAN-REVIEW.md`). It recommends keeping the public `EvidencePack.deduplicated` field unchanged during the diagnostic run, because changing its semantics would invalidate the byte-identical control and risks compatibility.