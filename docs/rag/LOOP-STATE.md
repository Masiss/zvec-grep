# Loop state (updated 2026-11-30)

## Layer 0 — instrument: closed only for controls that have been revalidated

`python3 rust/scripts/verify.py`: **27 pass / 1 fail**; the only failure is the deliberate writer-emulation control (99 vs 240). L3 receipt verifier: **22/22 pass**, including raw-artifact hashes and source-offset checks. `h1.dose.literal` and h1b numeric checks pass, but those checks do not validate the corrected reachability denominator.

Prior fate summaries are superseded for L3 attribution. `context_selected.range` is the entity range; fate v2 used it as coverage. Fate v3 used delivered pack ranges but its L3 causal interpretation still depended on that earlier selected-range comparator. Both are retained as history, not as authority for a new clip/budget verdict.

## Layer 1 — acquisition: measured from preserved d50 content windows

Fresh 240-case d50 trace: 92 200 ranked identities = 92 200 `context_group_items` identities; no duplicate group rows. This does not prove there was no later deduplication. `EvidencePack.deduplicated` is overwritten with the direct-file overlay's 400 skip-count increments across 118 packs; increments include whole-item and per-segment cases and are not duplicate counts. Independent pack audit found 0 exact source-range duplicates and 0 gaps in 240/240. Gold bytes in candidate windows 181 351; 28 334 B are neither in offered windows nor delivered. `ranked.fragment_range` is entity-relative, while `content_range` is source-absolute; use only `content_range` for coverage. Separately, 17 719/92 200 decoded/entity `range` rows differ by +3 from source `content_range` on BOM files.

## Layer 2 — selection/oracle: both runs ARM_INVALID

- h1: registered dose 15/16, gate failed.
- h1b: control passed and dose 15/15, but its denominator/cutoff came from the invalid entity-range classifier. **ARM_INVALID**; 11 066 B, 12 spans, hits 770→835 and P5 188→196 remain exploratory. The earlier POSITIVE and INERT labels are both superseded. Test-only instrument reverted on experiment branch; patch/receipt retained.
- No post-hoc denominator substitution. Any new oracle run needs a prereg based on validated content-range fate data.

## Layer 3 — delivery/fate: L3/h1 complete; overlap-loss hypothesis not established

Fresh d50 trace: selected `content_range` = pack ranges in 240/240; all 240 packs byte-identical to baseline. 301 gold spans / 212 667 B: candidate 181 351 B; selected/pack 161 751 B; candidate-not-final 22 582 B; neither candidate nor delivered 28 334 B; selected-outside-candidate 2 982 B. Undelivered = 50 916 B; 2 982 B is delivered. The post-overlay trace cannot apportion the 22 582 B between base selector, overlay coverage, or caps. `EvidencePack.deduplicated` conflates 400 overlay skip-count increments (118 packs), including missing-range, fully-covered, and cap skips; some increments are per segment. 84 199 candidate-fragment gold-byte instances outside their same-identity final range are covered by prior final selected gold-bearing items; this is not unique bytes and does not establish the cause of narrowing. No writer-side loss.

The L3/h1 data do not establish overlap as the cause of net gold loss. The 2 982 B is attributed to direct-file overlay output; 400 overlay-skipped base items have mixed reasons, and 22 582 B candidate-not-final is still not apportioned across selector/overlay. Next (reviewed GO, conditions C1–C6): worker `d587fac7-a4a5-4c1a-b39b-c1e25b0acdbf` is implementing trace-only instrumentation and sequential three-way controls on `work/recover-rag-evidence-20261126` @ `c5051e38`. It must preserve seven known untracked handoff docs, build under external `CARGO_TARGET_DIR`, use pinned Rust 1.98.0, and abort on any control drift. Keep `EvidencePack.deduplicated` unchanged and measure byte displacement. Full review and receipt: `receipts/l3-h1-delivery-20261130/PLAN-REVIEW.md` and `receipts/l3-h1-delivery-20261130/`.

## Layer 4 — P5

P5 remains provisional: one rater, κ 0.55 < 0.70. h1/h1b P5 differences cannot accept an arm.

## Layer 5 — add-one profile repeats

Two repeats each: `add-both` (FLOW + RELEVANCE) **775, 775**; full five-flag `add-all` **770, 770**. This is repeatable on the measured assertion proxy, but is not yet a product-default decision; P5/L2 and a broader regression gate remain.

## Rules in force

Two CPU jobs · one writer per worktree · scratch under `./.tmp` · controls before interpretation · never rebase a frozen gate after seeing results · every claim names its coordinate system · a fail triggers diagnosis and a new prereg, not a verdict rescue.

## Exact next action

Subagent high-reasoning review of Revision 6 and the L3 receipt; then decide whether a single, bounded selector-capacity diagnosis can separate budget rejection from acquisition. No product code change until that review and preregistration.