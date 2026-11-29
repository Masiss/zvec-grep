# Level-2 holdout — first evaluation (gate partition only)

Corpus: zvec-grep @ `7a2d1ba` (302 `.rs`, fresh, never used for tuning). Gate partition: 40 of 60 cases
(132 assertions). Reserve partition (20 cases) **not read**. Binaries: pre-fix `266426e1`, post-fix
`aa7ec636`; packs and scores per case under `eval/`.

## Result (pre-fix binary)

| Arm | Assertions | Δ vs off |
|---|---:|---:|
| `off` — base env (fragment selection, 24 KiB/64, no TES/answerability/anchored) | **124/132** | — |
| `w1024` — TES + answerability + anchored, 1 KiB | 120/132 | **−4** |
| `w2048` | 120/132 | −4 |
| `w4096` | 120/132 | −4 |

Per-layer ablation (same 40 cases):

| Arm | Assertions |
|---|---:|
| anchored only | 124/132 |
| TES only | 124/132 |
| answerability only | 124/132 |
| all three | 120/132 |

## What the numbers say

1. **No layer helps on a fresh corpus.** The whole research stack is neutral-to-negative here; the +19/+16/+36
   measured on the exposed 240 do not transfer.
2. The entire deficit is **one case, `L2R42`**, and it only appears when the layers combine.
3. Root cause, read from the packs: the question names `pipeline.rs`, a stem that exists in several
   directories. `direct_windows` built a `stem → first path (alphabetically)` map, so the anchored path
   delivered a **1024-byte header of the wrong `pipeline.rs`** (`use super::storage::SearchStorage; …`)
   and displaced the baseline item that actually contained `struct IndexWriteStats {`.
4. This is the third instance of the same failure mode (anchored/extra evidence *replaces* answering
   evidence): `v31/H3C04` (−5, window 4096) and `B64-csharp15` (−1) are the other two.

## Fix under test

`direct_windows` no longer anchors an **ambiguous stem**: a map slot becomes `None` when two files share
the stem, and the anchor is skipped unless the question supplies an unambiguous name. Unit test
`ambiguous_file_stems_are_not_anchored`. The L2 gate was re-run with the fixed binary; the result is in
`eval/RESULTS.json` (see the table in the parent report).

## Decision

No promotion. The research stack stays opt-in and default-off; the ambiguity fix is a defect fix that
belongs to the anchored path regardless of promotion. The remaining question for the stack is not "does it
add evidence" but "how does it avoid replacing evidence it did not earn" — the displacement guard's value
proxy, not its admission rules.
