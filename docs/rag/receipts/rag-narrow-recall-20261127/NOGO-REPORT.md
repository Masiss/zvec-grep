# Narrow identifier recall arm — NO-GO (B64/v3.1)

Prereg `NARROW-RECALL-PREREG.md` frozen before source edit. Research patch `candidate.patch` (SHA below) kept uncommitted on rag worktree @ 3178c8f. No production default/schema/index/selector change.

## Result

- Correct fragment did enter the research trace: H3R16 ID `context_group_items` contains `clap_derive/src/dummies.rs:730-1230` appended at rank 367.
- It was **not selected** into the pack: H3R16 ID pack is byte-identical to TES, still 2/5 assertions (baseline 2/5). Across all 32 cases, ID hit vectors are identical to TES: rust 55/70, C# 72/89; precision, tokens, item/byte caps unchanged.
- Gates: all quality checks pass except the primary requirement H3R16 2/5 → 5/5. `zero_protected_mutation` also reports the known operational Proxima read-cache change, matching prior v3.1 runs.
- Full `cargo test -p zg-engine --lib`: 829 passed / 10 failed / 28 ignored; the 10 failures are the pre-existing symlink `~/.zvec-grep` environment issue, not touched by this patch. Focused narrow-recall tests 2/2 PASS. `cargo clippy -p zg-engine --lib` warnings in changed code were resolved; repo-wide historical clippy warnings remain outside this patch. Release build PASS.

## Decision

Per prereg, stop. Do not tune the trigger, threshold, lookup, or pack-selection path after seeing the B64 result. Do not promote the research binary, do not change TES/blind_v4/schema, do not continue to H3R15/H3C03 under this patch.

Interpretation: narrow recall solved the **pool-entry** half of H3R16 but not the **pack-selection** half. It is not a reason to reindex or to widen recall routes.

## Artifacts

- `candidate.patch`, `bundle/bin/zg` (sha `b22d3ce6…`), `quality/RESULTS.json`, `GATES.json`, `run.log`, `host-before.txt`, `host-after.txt`, `quality/H3R16/*`.
9d466fc4850f2a5906d05b1647056f2de7c51315639bf8cb1b7fe08c171bf75e  candidate.patch
b22d3ce6a94655eb0c28f925f75105c3a78696aba66daf613f113b2af4cf30e2  bundle/bin/zg
79bc821e75c2b96a8d03321b6851dbb99cd16083869e6fffc153b7f48838377c  quality/RESULTS.json
d77aab4252ab75b1994680b8417b98f8f0b2c66b0d15d9ee737a845bcc1b03a8  GATES.json
