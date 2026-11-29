# L2/h1 — oracle-ordering bound (RECEIPT)

2026-11-30. **Verdict: dose gate FAILED — 15/16 material cases differ = 93,75 % (< 95 %) ⇒ ARM_INVALID.** The byte numbers below are exploratory; an ARM_INVALID arm cannot decide h1.

## Instrument (test-only; never shipped)

- `ZVEC_RAG_ORACLE_SPANS` = per-case JSON `{relative path: [[start, end], …]}` (the path is carried because 3/240 cases have two gold files). Read only when set, inside the `utility` closure of `baseline_select` (`fragment_recovery.rs:478`): a candidate whose path matches and whose `content_range` overlaps a span gains `1e6`. Not a pre-sort — the closure re-picks the maximum every iteration and `accept_actions` re-orders the reserve path afterwards.
- Gated by cargo feature `oracle-override` (`zg-engine/Cargo.toml`, `#[cfg(feature = "oracle-override")]`): a default build cannot read the variable. `rag-arm.py --oracle-spans DIR` sets it per case and clears it otherwise. Unit test: unset ⇒ fixture order unchanged; set ⇒ the overlapping candidate is picked first (the set half runs in a child process: `set_var` is unsafe and the crate forbids unsafe code). `cargo test -p zg-engine --features oracle-override --lib fragment_recovery`: 43 passed.
- Binaries: product `rust-target-recovered-20261105/release/zg` sha256 `5acec01629c7…` **never touched**; arm `l2-h1-oracle-20261130/zg-oracle-override` sha256 `545b11b107ee…` (feature build, differs).

## Controls (arm-off: 240 cases, `--limit 50`, PREFLIGHT-v3.1 + ARM_ENV)

**240/240 packs byte-identical** to `profile-baseline-20261129/arm-fragment`; **770 hits / 927 assertions**; 0 errors.

## Dose — FAILED as registered

- Packs differ on **15/16 material-residue cases = 93,75 %**, below the 95 % gate.
- Median first-gold-item position 29 → 4 (undelivered counts as one past the last item; 2 cases at position 1, the rest 4–5 behind the TES + answerability reserve block the override does not govern).
- The non-differing case is `H3-TC22`; its 472 B is unreachable at this pool configuration (finding below).

## Raw measurements (exploratory)

- Delivered residue 17 092 B off → 6 026 B on; **recovered 11 066 B**, **12/17 material spans** fully recovered, 15 improved, 0 worsened; hits 770 → 835. No percentage is stated against 17 089 B — that denominator is under revision because of the finding below.
- P5 answer-level (rubric v1): **188 → 196 of 218 gradable** (+8, 0 losses) — provisional, κ 0,55; **cannot be used to accept this arm until κ ≥ 0,70**.

## Finding (layer 3) — the classifier over-counts reachable residue

`context_group_items` dumps `item.range`, the **entity** range, while the selector and this oracle act on `content_range`, the delivered window. `H3-TC22`: the gold path has two candidates, rank 189 (entity 331–1855, content 334–1858) and rank 230 (entity 284–4438, **content 287–2087**); gold span 3482–3954 overlaps neither, so nothing can be boosted and the pack is unchanged. Nothing was deduplicated — the `fragment_id`s differ and `context_item_dedupe_key` is `fragment:{fragment_id}` (`indexed_search/context.rs:1296`). Therefore `make-fate-classes.py` (main worktree) over-counts orderable residue, and `H3-TC22` (472 B) plus `v31-H3C16` are **chunking artifacts inside large entities, not orderable residue**: chunking creates spans that no delivered window can cover at this pool configuration. The 472 B is not recovered and not excused.

## State

Instrument reverted from the tree; patch kept as `l2-h1-oracle.patch`; product binary unchanged (`5acec016…`); artifacts in `~/.cache/zvec-grep/l2-h1-oracle-20261130/`.
