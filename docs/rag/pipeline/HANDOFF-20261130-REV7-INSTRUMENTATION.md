# Handoff — Rev 7 stage-trace repair (2026-11-30)

## Status

`CLOSED for the instrument gate, still no product authorization` — the repair cycle has since been built,
tested and rerun: `cargo test -p zg-engine --lib` reports **908 / 0**, and the v3 instrument run reproduces
**240/240** packs identical across three arms and against the frozen L3 baseline (evidence:
`docs/rag/receipts/l3-h1-delivery-20261130/REV7-AMENDMENT-CODE-GATES.md`,
`~/.cache/zvec-grep/l3-stage-trace-20261130/v3/run-manifest.json`). The instrument may now be used to
attribute the remaining 22 582 B; that is not an authorization for any product-pipeline change.

## Scope and authority

Active task: execute only the reviewed Revision 7 instrumentation loop in the
existing RAG experiment worktree, then perform sequential verification. Do not
change ranking, budgets, selection, direct-file policy, `EvidencePack` public
schema, or `deduplicated` aggregation as product behavior.

- Authoritative plan: `docs/rag/pipeline/20-PIPELINE-FIX-PLAN-20261130.md`, Revision 7.
- Reviewed conditions: `docs/rag/receipts/l3-h1-delivery-20261130/PLAN-REVIEW.md`.
- Repair plan and detailed W-checklist:
  `docs/rag/receipts/l3-h1-delivery-20261130/STAGE-TRACE-REPAIR-PLAN.md`.
- Parent worktree `/home/masis/src/zvec-grep` (`main`, HEAD `5390e0ca`):
  documentation-only changes by this workstream plus unrelated pre-existing
  storage work; do not stage or commit unrelated files.
- Experiment worktree `/home/masis/src/zvec-grep-rust-rag-20261126`, branch
  `work/recover-rag-evidence-20261126`, HEAD `c5051e38`, upstream
  `origin/work/recover-rag-evidence-20261126` at `6b6f2944`. All source changes
  below are **uncommitted and unpushed**.
- Only two local worktrees exist: the two above. Keep that invariant.
- Seven untracked `rust/docs/rag-*.md` files in the experiment worktree are
  historical handoffs and must remain byte-for-byte untouched.

## What is already measured (old evidence; not invalidated by source repair)

Consolidated earlier arms are in `docs/rag/RESULTS-SUMMARY-20261129.md`;
Layer-state interpretation is in `docs/rag/pipeline/LOOP-STATE.md`. No arm was rerun to
write this handoff.

Profile and major arms (hits out of 927 assertions on 240 frozen cases):

- Product-default profile with all `ZVEC_RAG_*` removed (resolved `legacy`):
  **645/927** vs fragment flag profile **770/927**; 240/240 packs differ;
  36 loss cases vs 1 gain; total −125; wall 0.710 → 1.183 s/case.
- E12 depth 50→200: 770→800, net(T19) +15, 9 gains/4 losses. It missed
  `loss(221) ≤ 3` and L2 stayed 124→124, so it was not adopted.
- E19 per-file window cap 8: 770→733 at depth 50; 770→773 at depth 200 with
  32.5 % fewer candidates and lower wall, but below the ≥785 gate. Cost-only,
  negative for quality.
- E7, E9a, E9b, E10, E11, E14, E17, E18 were reverted or not adopted after
  their preregistered gates failed or produced no effect.
- `add-both` (`FLOW + RELEVANCE`) produced 775/927 twice; full five-flag
  `add-all` produced 770/927 twice. This is repeatable only on the assertion
  proxy and is not a product-default decision.
- P5 remains provisional: κ 0.55 < 0.70 from one **worker-agent rater, non-blind, non-independent**
  (checker consistency, not agreement); no answer-level claim is accepted.
- In-memory oracle ceilings were 926/927 and 908/927; they are not verified
  through the real writer and are not a product ceiling.

Serialized d50, fragment profile, 240 cases:

- 92 200 ranked identities = 92 200 `context_group_items`; no duplicate group
  rows.
- 301 gold spans / 212 667 B: 181 351 B in candidate windows; 161 751 B in
  selected/pack; 22 582 B candidate-but-not-final; 28 334 B neither candidate
  nor delivered; 2 982 B selected outside candidate windows.
- 240/240 packs byte-identical to baseline; selected `content_range` equals
  pack ranges in 240/240; no writer-side loss was found.
- `EvidencePack.deduplicated` conflates 400 overlay skip-count increments across
  118 packs, including missing-range, fully-covered, and per-segment cap skips.
  It is not a duplicate-count measure.
- Earlier Rev 7 raw rows (108 273 rows / 92 200 candidates) have valid
  product-output equivalence controls, but their fate/role/overlay diagnostics
  were found defective. They are **not** authority for attribution.

## Source work completed in this repair cycle

All paths below are relative to the experiment worktree unless stated.

### Trace foundation and mode declaration

- `stage_trace.rs` (new, untracked): versioned `rag_stage_trace_v1` stage,
  `ROW_CAP = 1000`, typed `CandidateTrace`/`EventTrace`, `AcceptPass` including
  non-recording `Trial`, `extra_lazy`, `data_row_limit`, shared candidate/extra
  row cap, `mark_overflow`, terminal-pass fate/reason logic, and tests.
- `context.rs`: passes the resolved `policy.mode` to
  `selector_summary(..., policy.mode == SelectionMode::Fragment)`. Fragment
  emits measured candidate/fate counts; Legacy/BudgetSelect/Coverage emit
  `null` for candidates/accepted/rejected/never_visited and
  `selection_instrumented: false`.
- Tests: Fragment and unsupported-mode summary rows; disabled `extra_lazy`
  closure; multiple events from the highest-priority terminal pass; `Trial`
  exclusion; `ROW_CAP` overflow with emitted canonical prefix.

### W1 — overlay-summary semantics

- `direct_file.rs`: `OverlayCounts` uses `Option<usize>` so unknown fields stay
  JSON `null`; output metrics come from actual returned context items where
  available; no-window and all-covered branches use measured base pack values
  and null partition fields.
- Five full-row tests cover no windows, all-covered pack fallback, initial
  `InvalidRoot`, base gap/hash mismatch, and missing byte offsets.
- Parent source review found the expected rows aligned with the branch logic;
  tests were not executed.

### W2 — disabled-path laziness

- `stage_trace.rs`: `extra(Value)` delegates to `extra_lazy`; closures are not
  invoked when tracing is off or the data-row cap is full.
- `direct_file.rs`: all overlay/summary rows use lazy emission; trace-only
  scans, formatting, JSON construction, and arithmetic are gated by
  `trace.is_enabled()`. Product `skipped`, request/origin construction,
  accepted items, `used_bytes`, intervals, and pack assembly were preserved.
- `context.rs`: writer hash, gap-code formatting, fragment/direct scans, and
  item sums moved inside the success-row lazy closure.
- `pipeline.rs`: `dump_stage_lazy` opens/checks the sink before constructing
  rows; `raw`, `fragment_fused`, `loaded`, `fused`, `ranked`,
  `context_group_items`, and `context_selected` are lazy. Existing
  `dump_stage(Vec<Value>)` remains only for `StageTrace::flush`, which returns
  before render when disabled.
- `fragment_recovery.rs`, `answerability.rs`, `targeted.rs`: visit hooks and
  candidate instrumentation were changed to record terminal decisions without
  recording speculative `Trial`; source-reviewed, not compiled.

### Writer ordering and failure evidence

- `write_verified_pack` now calls `fs::write(path, text.as_bytes())` first.
  The success `writer` row (including `pack_sha256` and `written`) is emitted
  only after a successful write. A failed write emits a distinct
  `writer_failure` row with request count, `direct_changed`, and error text,
  without a success/hash claim. Assemble-error rows remain distinct.
- Deterministic test forces failure by targeting an existing directory; it
  asserts the failure row and absence of a success row.

### Accounting / arithmetic hygiene (partially complete)

- Candidate records now share the `cap - 1` data-row allowance with extra rows;
  excess candidates set overflow and are skipped. Canonical prefix indices are
  preserved; uncaptured visits fail closed/mark overflow.
- Added tests for duplicate-identity merges, stable `Role::label()` strings,
  and trace role matching `coverage_group` for entity-continuation and
  facet-source actions.
- `add_count` preserves `None` as unknown, uses `checked_add`, nulls the counter
  and marks trace overflow on overflow. `trace_byte_sum` and checked window
  subtraction are used for production overlay byte metrics. Invalid window
  lengths mark overflow and skip that window's diagnostic processing.
- **Not fully complete:** diagnostic arithmetic inside the changed-overlay base
  loop (`end - start` totals, covered/capacity/retained byte accumulation,
  row-level range byte formatting) remains unchecked in places. Product/budget
  arithmetic was deliberately left unchanged and must be reported separately,
  not silently converted.

### Documentation updated with this handoff

- `docs/rag/pipeline/LOOP-STATE.md`: Layer 0 state and exact next action.
- `docs/rag/receipts/l3-h1-delivery-20261130/STAGE-TRACE-REPAIR-PLAN.md`:
  implementation status.
- `docs/rag/receipts/l3-h1-delivery-20261130/TRACE-OFF-PATH-AUDIT.md`: current
  call-site state and unresolved items.
- This file: durable resumable checkpoint.

## Reviewer findings and parent-source caveats

High-reasoning independent review of the intermediate implementation found:

1. Disabled tracing had eager diagnostic work in overlay paths; it has since
   been gated, but the changed-overlay path still has diagnostic arithmetic that
   was not all converted to checked operations.
2. Overlay summary semantics are source-aligned but unverified until tests run.
3. No build/test had been run; compilation/borrow checking remains unverified.

Resolved after the first handoff draft:

- The unused duplicate `trace_sum` helper was removed; `trace_byte_sum` is the
  sole checked-sum helper.
- `window.end.checked_sub(window.start)` no longer uses `continue` on an
  invalid range. It marks the trace overflowed, substitutes zero for the
  diagnostic byte count, and keeps product window processing unchanged.
  `window_for` still guarantees `start < end`.
- `cargo +1.98.0 fmt --all -- --check` passes from the `rust/` workspace.
- Task-specific `target/debug` was removed after checking that no compiler,
  RAG runner, or `zg` process was using it. Release artifacts and receipts were
  preserved. The target directory is now about 1.2 GiB; disk free is about
  7.9 GiB.

Not yet formally re-reviewed after those edits: compilation, borrow checking,
and the full test/corpus gates.

## Validation performed

- `git diff --check` passed after each focused worker pass and again at the
  latest checkpoint.
- `cargo +1.98.0 fmt --all -- --check` passed after the final helper/fallback
  edits and formatting pass.
- Source review of the listed call sites and tests was performed by the parent
  and by reviewer subagents.
- **Not performed in this cycle:** `cargo build`, `cargo test`, clippy, any
  240-case run, verifier rerun, or concurrent-server test. There is no
  successful build/test artifact for the repaired source to cite. The existing
  release binary SHA-256 `723efaaa9725940027917eff55e517d13fb521b3ef7654dd73d7f4eddaa26673`
  is from the earlier Rev 7 run and must not be treated as a build of these
  repaired sources.

## Exact next authorized action

1. Complete a final source review of `direct_file.rs` changed-overlay
   arithmetic and resolve the caveats above without changing product behavior.
2. Run offline code gates from the experiment worktree with the pinned runtime:
   - `export CARGO_TARGET_DIR=/home/masis/.cache/zvec-grep/l3-stage-trace-20261130/target`
   - `export ORT_DYLIB_PATH=/home/masis/.cache/zvec-grep/rag-answerability-20261128/port/lib/libonnxruntime.so.1`
   - `export CARGO_NET_OFFLINE=true`
   - `export TMPDIR=/home/masis/src/zvec-grep/.tmp`
   - verify `rustc +1.98.0 -Vv`, Cargo version, `df -h`, `free -h` first.
   - `cargo +1.98.0 fmt --all -- --check` (or the scoped equivalent), focused
     trace tests, then `cargo +1.98.0 test -p zg-engine --lib`.
   - The pinned ORT SHA-256 is
     `3c8181b339025dd18899916357e74290029722e1d5a5778b4071a733f813420d`.
     Do not let the build script fetch ONNX Runtime; the earlier focused-test
     attempt failed with HTTP 404 when `ORT_DYLIB_PATH` was omitted.
3. Only after code gates pass, run the serialized baseline / instrumented-off /
   instrumented-on 240-case controls with the frozen corpus. Use a new versioned
   receipt; never rewrite the Rev 7 receipt.
4. Apply the plan gates: 240/240 pack hashes equal to frozen L3 and each other;
   770/927 hits; 229/301 full spans; no written-pack gaps or exact duplicate
   ranges; successful writer rows match files; existing discovery-stage rows
   multiset-identical 240/240; fate/byte equations reconcile; one overlay
   summary per request with measured or null values; ≤1000 rows including
   summary and zero overflows.
5. If any gate fails, preserve the failure, classify it, repair only instrumentation
   within scope, and rerun the affected gate. Do not infer a product decision
   from a failed or invalid arm.
6. Only after all trace gates pass may the next owner decision be requested for
   a product-pipeline experiment. Current 22 582 B attribution remains open.

## Provenance snapshot

Experiment source SHA-256 at handoff:

```text
fc0b1e2acb637fea1d4aa2aaa32bbdbd96f8f2a148eb59b1eba48db560e428f0  context.rs
5f5f2084699a2dc35ae8bc7609aa85f595f56219cbee43aa822adfc9146b5a2a  direct_file.rs
d41abcb0a5704fde21a1d4656752826cd869c4d0a67669237256391c618f61bd  fragment_recovery.rs
ccd0fec75a8dba793b147a16e7edfc4e974692c6bcd409674b865a773c55bdee  fragment_recovery/answerability.rs
d543c87a2bbb09dfe2bc7ca5075e3664ea4df4002c5de0fad5d1196aec6f7e25  fragment_recovery/targeted.rs
bf9bf5990ed81401e6ad0afb096b5ffb90aef4de349c9aee95f173bb3776f2a6  mod.rs
5d401931df30a09d01422ca09f1f4861e69fa80dc042ae5f95d1bc3de132b5af  pipeline.rs
1b6f68b2afc67fcebc882138c39e24930b30cf74c997407ac7af1c9fbfb03584  stage_trace.rs
```

Frozen receipt identities:

```text
accd4a58b7cc2f04e7044fa46d8c2e3e33c3ad320914374e0cee996ce7dfc12a  run-manifest.json
2728dff27498fa9d749810de9a0a8360819a2bbdf75c076b3bb77c06a3ed51c6  raw-artifact-manifest.json
13453e85646d524e9bc9077996cb30805cb51bb624f4e9c89aabd40eec34fb4c  l3h1.json
```

The hashes above supersede the earlier snapshot in the first draft; they are
from after the duplicate-helper removal, checked-substitution repair, and Rust
formatting pass.

No commit, push, install, runtime promotion, benchmark launch, or frozen receipt
rewrite occurred in this continuation.
