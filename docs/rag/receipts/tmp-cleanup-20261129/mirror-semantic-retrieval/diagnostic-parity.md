# Observation seam parity check

The seam is gated by `ZG_DIAGNOSTIC_TRACE`; the CLI search trace flag `--trace` was held constant. For each frozen ANTLR development query, the baseline binary and the diagnostic binary with `ZG_DIAGNOSTIC_TRACE` unset were run against the same immutable index, with the same argv, environment and model cache. `cmp` succeeded for both stdout and stderr.

| Task | Baseline stdout SHA-256 | Seam-off stdout SHA-256 | stderr SHA-256 (both) |
|---|---|---|---|
| DEV-ANTLR-01 | `bbcd25f5e1c8138548976808a651d82c5bb69d491b7c4d727deb4595479356a7` | `bbcd25f5e1c8138548976808a651d82c5bb69d491b7c4d727deb4595479356a7` | `e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855` |
| DEV-ANTLR-02 | `95eb3cc0d33d903e884e5e299129195f329674e82c7adf7436fa5317d5f9aac1` | `95eb3cc0d33d903e884e5e299129195f329674e82c7adf7436fa5317d5f9aac1` | `e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855` |

The trace captures `SearchRecallTrace` route ID/query/rank/score and the candidate fragment IDs/ranks/ranges. It does **not** expose adaptive recall round counts or the depth at each round. No adaptive-depth or round-count claim is made.
