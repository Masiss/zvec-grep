# Loop state (updated 2026-12-01)

> **2026-12-01 snapshot** — see `docs/rag/pipeline/HANDOFF-20261201-STATE.md` for the resumable version and
> `docs/rag/AGENTS.md` for the traps. Net: fragment profile 770 / 229; **depth 200 free in tokens →
> 800 / 240**, depth 200 + 32 KiB → **814 / 248**; oracle ceiling at 24 KiB is 835 / 256. Writer,
> BM25, declarative windows, enclosing symbols and dynamic depth are closed. Open: budget
> non-monotonicity (M1 refuted the reserve-gate explanation; suspect `fragment_recovery.rs:564`),
> accuracy at fixed 24 KiB, transfer (both previous instruments saturated), and the P5 power limit
> (216 units ⇒ ≈2:1 bet). The layer texts below predate this snapshot and describe the d50 24 KiB
> configuration unless they say otherwise.

## Layer 0 — instrument: closed only for controls that have been revalidated

**Rev 7 stage-trace repair is ACCEPTED for its own instrument gate.** In `/home/masis/src/zvec-grep-rust-rag-20261126` @ `c5051e38`, W1 full-row overlay tests, W2 lazy emission across `StageTrace`/`direct_file.rs`/`context.rs`/`pipeline.rs`, explicit selector-mode declaration (`null` fate counts in uninstrumented modes), writer success-after-write with `writer_failure`, row-cap/candidate-limit, terminal-pass/duplicate/role/mapping tests, checked overlay counter/byte arithmetic, and the early-return summary repair are implemented, built and measured. Gates on the final source: `cargo fmt --check` PASS, `check --all-targets` PASS with zero warnings, 30/30 focused trace/overlay tests, **908 passed / 0 failed / 29 ignored** full `zg-engine --lib`, and a serialized 3-arm 240-case corpus rerun returning **`status: OK`, 0 per-case failures** (240/240 packs identical across arms and to frozen L3; 770/927 hits, 229/301 full spans, 0 gaps, 0 duplicate items, `deduplicated` 400; 108 273 trace rows, 876 max rows/case, 0 overflow). Evidence: `docs/rag/receipts/l3-h1-delivery-20261130/REV7-AMENDMENT-CODE-GATES.md` and `~/.cache/zvec-grep/l3-stage-trace-20261130/v3/run-manifest.json`. Instrumented binary `64a7b7f5…da838`, baseline `6474dc2f…f565f8`, runner v3 `b19cb63b…782cda5`. Product-pipeline changes are still NOT authorized by this result: the repaired trace is a validated measurement instrument, nothing more.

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

P5 remains provisional: κ 0.55 < 0.70, and that κ comes from one **worker-agent rater, non-blind, non-independent** (it had seen the answer key and the grader's verdict), i.e. checker consistency on 20 cases, not inter-rater agreement (`receipts/p5-answer-level-20261129/P5-RESULT.md`). h1/h1b P5 differences cannot accept an arm.

## Layer 5 — add-one profile repeats

Two repeats each: `add-both` (FLOW + RELEVANCE) **775, 775**; full five-flag `add-all` **770, 770**. This is repeatable on the measured assertion proxy, but is not yet a product-default decision; P5/L2 and a broader regression gate remain.

## Where 2026-12-01 left the loop

Closed today, each with a receipt under `../receipts/`: owner nomination (NEGATIVE, −7 599 B and
171 → 164 complete, owner gold identical), behaviour-query rewrite (NEGATIVE, `on` ≡ `placebo`), behaviour
cards (NEGATIVE, `bag_null` ties the treatment exactly), identifier lane (NEGATIVE, 4/4 definition-site
tasks both arms, reverted), cross-encoder (NEGATIVE, 6/22 = RRF), member completion (PARTIAL, only the
512 B dose gains, 171 → 173), declaration gate on the 240 set (PARTIAL, +2 665 B but 171 → 170).

The one positive result is task-level and unshipped: a prose cap of 15 % of the byte budget moved
**strict first-pack success 2/8 → 4/8** on eight blind-reader tasks on a fresh repository, with prose
falling 42 % → 18 % of pack bytes and D7/D8 regressing. The code was reverted; the measurement is in
`../receipts/dogfood-20261201/RESULT.md`.

State of the reasoning: `92,3 %` of gold sits in owners the pipeline already loads, `76,1 %` is delivered,
and the oracle over *loaded* owners reaches only 173 complete cases against 203 over the whole index. The
binding constraint is therefore not reach and not budget but **what a delivery unit is** — 27 cases are
owner-complete and pack-incomplete because the deciding body is not a unit the pipeline can deliver
(`PIPELINE-LOSS-STATE.md` §11).

## Rules in force

Two CPU jobs · one writer per worktree · scratch under `./.tmp` · controls before interpretation · never rebase a frozen gate after seeing results · every claim names its coordinate system · a fail triggers diagnosis and a new prereg, not a verdict rescue.

## Exact next action

The instrument gate is closed. Two runs on the final source are recorded: `v2`
(`TRACE_INCONSISTENT`, 605 failures over exactly the 121 `no_direct_windows`
cases) and `v3` (`OK`, 0 failures) after the early-return overlay-summary
repair. Treat `v2` as the diagnostic precedent, not as a competing verdict.

Open, owner-level, and deliberately not implemented:

- **Plan item 7, bound stored candidate records.** Emitted rows are capped by
  `ROW_CAP = 1000`; stored per-candidate events are not. No bound is specified
  and no `EVENT_CAP` exists. A new cap changes which traces are marked overflow,
  i.e. it changes measurement validity, so it needs an explicit bound.
- **P5 remains provisional** (κ 0.55 < 0.70 from one **worker-agent rater, non-blind, non-independent**). C1–C6 say nothing about
  answer quality; no arm is acceptable on P5.
- **The frozen `RECEIPT-20261130.md` is contradicted by its own runner log**
  (`TRACE_INCONSISTENT`, 10 failures on `v31-H3R06/07/09/10` with `base=0`) and
  must not be cited as proof that the trace reconciles. It is left in place; the
  amendment supersedes its claim.
- **`unwrap_used = deny` already fails at baseline** on
  `facet_recovery.rs` (33 sites, untouched by this work). The 9 `.unwrap()` this
  change introduced were repaired; the pre-existing 33 were not.
- No commit or push. The branch carries 7 tracked modifications and one untracked
  `stage_trace.rs`; the 7 pre-existing untracked `rust/docs/rag-*.md` files are
  untouched.