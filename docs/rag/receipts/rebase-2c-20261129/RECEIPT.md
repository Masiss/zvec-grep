# Rebase and merge of 2c (one shared tokeniser) — receipt

Written by the parent after the assigned agent died twice (paused/timed out) before writing it. Every claim
below was verified by the parent; anything not verified is marked as such.

## Result

| step | outcome |
|---|---|
| `git rebase work/recover-rag-evidence-20261126` on `experiment/rag-single-tokenizer` | **conflict-free**, `3b79c87` → **`d763b2d`** |
| merged-tree check | contains both sides: `text::*` delegation **and** base's `verify_delivered_ranges`, `resolve_pack_path`, ambiguous-stem rule, `tracing::debug!` |
| behaviour gate | **`NODRIFT_OK`**: flag-off 128/128, flag-on 240/240 packs byte-identical; binary `191bfee8…` built 08:55:27, after the rebase 08:47:11 |
| merge | `git merge --ff-only` → base **`d763b2dd`** |
| formatting fix | **`a11a28d6`**, formatting-only, 4 files (`domain/admission.rs`, `pipelines/indexing/{admission,pipeline,service}.rs`) — repairs `8529570`, which was committed without `cargo fmt` |
| suites after merge | engine lib **874**/0/28 (869 base + 5 tokeniser tests), CLI 183+6, MCP 63, `cargo fmt --all --check` clean |

## Gate provenance note (honest record)

The first gate attempt was invalid: the agent launched `nodrift_gate.py` as a background job inside a tool
call, the job died with the call, and `SUMMARY.json` still held its old mtime and the old binary hash. The
agent then ran it synchronously; that run produced all 368 packs but was killed by the agent's timeout
before writing the summary. The parent **recomputed the verdict from those 368 packs** with the gate's own
reference paths and byte comparison (`off 128/128`, `on 240/240`, zero differs, zero missing) and used the
binary hash of the build made after the rebase.

## Not verified

- The gate compares rendered packs, not CPU or memory; no resource numbers were captured for this step.
- No isolated re-run of the L2 holdout after the merge; only the exposed 240-case parity above.
