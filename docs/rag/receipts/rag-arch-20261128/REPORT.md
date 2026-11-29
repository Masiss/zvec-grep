# RAG architecture implementation — Phase 0/1 receipt (2026-11-28)

Plan: `/home/masis/src/zvec-grep/docs/rag/15-RAG-ARCHITECTURE-AUDIT-AND-IMPLEMENTATION-PLAN.md`
Code worktree: `/home/masis/src/zvec-grep-rust-rag-20261126` (branch `work/recover-rag-evidence-20261126`, base `be466fd`, **uncommitted changes**)
Docs worktree: `/home/masis/src/zvec-grep` (main, `7a2d1ba`, docs only)

## 1. Gate A1 — pristine tree qualification (closes handoff D2)

| Item | Evidence |
|---|---|
| Cold build | `cargo build --release -p zg`, target dir external, `-j1`, `ORT_DYLIB_PATH=~/.local/lib/libonnxruntime.so.1` |
| Result | exit 0, **14m18s**, peak RSS **1.1 GB**, no OOM |
| Binary | `target/release/zg` sha256 `59e99aa6…` |
| Flag-off parity | **128/128** byte-identical to frozen TES receipts (`parity/SUMMARY.json`: v3.1 32/32, H1 48/48, H3 48/48) |
| Lib suite | **843 passed / 0 failed / 28 ignored** with `TMPDIR` outside `$HOME` |
| Known flake (pre-existing) | 2 `config::tests` fail when the suite runs in parallel because a temp workspace under `$HOME` hits the `~/.zvec-grep` symlink; reproduced on pristine `be466fd` and passes with `--test-threads=1`. Not caused by this change. |

Reproduce: `python3 parity_gate_a1.py` (this directory).

## 2. Phase 0 — docs truth (main worktree, uncommitted)

- `docs/rag/13`: commit status (`be466fd`, not pushed), flag prerequisite, graph-relation reality, `+48/−7`, 927 denominator.
- `docs/rag/14`: D-A5, graph row, 15 link, resolved 864-vs-927 open question.
- `docs/rag/11`: graph "target not capability", budget enforcement scope.
- `docs/rag/15`: Phase-4a diagnostic result folded into §1 and §5.
- `HANDOFF-20261128-NEXT.md`: benchmark hashes, B64 loss classes, trace attribution note.
- `~/…/rag-answerability-20261128/REPORT-2.md:67`: 864 → 927.

## 3. Phase 4a diagnostic (read-only, decides the next quality step)

19 wrong-file cases: **0** missing-on-disk, **0** unsupported format, **0** not-indexed (all indexed with fragments).
At the qualification depth only 7/19 had a gold-file fragment in the pool and 0 were delivered; at `--limit 200`
18/19 do (fused best rank 38–1266, median 441); 5 with rank ≤ 200 still undelivered; 2 lack any span-carrying
fragment; 1 genuine retrieval hole (`rust20`, fused 1297 at limit 800). C# shows the same signature (5/5).

⇒ The acquisition gap is **recall depth + selection**, not admission/format/extraction. Receipt:
`phase4a-diagnostic.md`, probes under `/tmp/diagprobe/`.

## 4. Phase 1 — default-path contract hardening (implemented, behavior-preserving)

Files changed (all additive; no caller passes a budget yet):

| File | Change |
|---|---|
| `zg-engine/src/api/context.rs` | `ContextBudget {max_bytes,max_items}` + `ContextOptions.budget: Option<…>` (serde default, `deny_unknown_fields` kept); `ContextStatus {ok,partial,error}` + `ContextGap{code,detail}` + `ContextGapCode` on `ContextResult` (serde defaults) |
| `…/indexed_search/context.rs` | budget validation (non-zero), `NormalizedContextRequest.budget`, one delivery choke point `apply_request_budget` (rank-prefix cursor, rendered surface only), pack-write outcome surfaced as gaps (`EvidencePackWriteFailed`/`EvidencePackIncomplete`), `context_status` (budget truncation, pack failure, stale item ⇒ Partial), 5 unit tests |
| `…/direct_search/mod.rs` | rg path result gains `status: Ok, gaps: []` |
| `zg-cli/src/{render,path_lookup}.rs` | test literals updated |
| `zg-transport-mcp/src/lib.rs` + `compat/mcp/toolsets.json` | search-tool description now states what the engine can deliver (no relation/call-graph claim); agent/full profiles kept in sync |

Verification:

- `cargo fmt --all` clean.
- `cargo test -p zg-engine --lib -- --test-threads=1`: **848 passed / 0 failed / 28 ignored** (843 + 5 new).
- `cargo test -p zg-cli -p zg-transport-mcp`: **180 + 6 + 61 passed, 0 failed**.
- No-drift gate (`nodrift/SUMMARY.json`): with `budget: None`, flag-off **128/128** and flag-on **240/240** packs are byte-identical to the frozen receipts (`NODRIFT_OK`) — the Phase 1 change is provably behavior-preserving.
- Release rebuild with the patch: `1m58s` after formatting, final binary sha256 **`db226ad0…`**; re-gated: flag-off parity **128/128** (`PARITY_OK`). The earlier `3e4246fc…` binary produced `NODRIFT_OK` (off 128/128, on 240/240); the only later code change is the MCP tool-description string.

## 5. Phase 2a — one resolved `SelectionPolicy` (verified)

- New `zg-engine/src/pipelines/indexed_search/selection.rs`: `SelectionPolicy::from_env()` reads every switch once, strict values (`=0` disables everywhere; unrecognised value disables with a warning), prerequisites reported as warnings, budgets/caps/mode derived from one place. `pipeline.rs`, `ranking/mod.rs`, `facet_recovery.rs`, `direct_file.rs` use the same parser.
- Tests: engine **853/0/28**; no-drift **off 128/128, on 240/240** byte-identical (final binary `94233dc5`, after the follow-up fix and the E2 revert).
- Follow-up defect fixed in `3e63622`: `flag()` warned on *unset* variables (warning spam, one per context item) and the dedupe key re-read the environment per item; unset is now silent and the flag is read once per selector.

### E2 — anchored window selection: NEGATIVE (inert)

Densest-identifier window inside the anchored file vs the declaration window: 773 = 773 hits, 230 = 230
gold files, **0/240** changed vectors. The rule requires two question identifiers, but this population
names one (the file/class); where it could fire, the declaration already covers it. Code reverted
(`/tmp/e2-window.patch`); receipt in `e2-window/RESULTS.md`. The 6 "file delivered, zero asserted lines"
cases need a *size/span* policy for anchored delivery, not a different start offset.

## 6. E1 — anchored acquisition, preregistered (`e1-anchored/PREREG.md`)

| Arm | 19 targets | 240 regression |
|---|---|---|
| A0 | 0 | 754 (reference) |
| D (+`DIRECT_FILE_HEADERS=1`) | **+11**, 9/19 gold files (was 0) | **+19 net** (20 gained, 1 lost) |

- E1a (before the anchor fix) was exactly 0 on all 240: `direct_windows` compared `X.cs` against a bare-stem map, so the flag was unreachable for the question form; unit tests only used bare stems.
- Fix: `file_anchor_stem` (strip path + known extension) + one unit test; opt-in path only, default untouched.
- Changed hit vectors: 8/240 (7 gain, 1 loss `B64-csharp15`). 6 of 9 delivered files still score 0 because the 1 KiB window misses the asserted lines.
- Limits: exposed cohorts, no fresh holdout, anchorless questions unaffected, wall time invalid (concurrent jobs), no promotion.

### E3/E4 — anchored delivery size (opt-in knob, measured)

`ZVEC_RAG_DIRECT_WINDOW_BYTES` (default 1024, clamped 256..12288). Paired against the E2 baseline
(773 hits), arm D env unchanged:

| Window | Hits | Gained | Lost | Net | Changed cases |
|---|---:|---:|---:|---:|---:|
| 2048 | 789 | 16 | 0 | +16 | 6 |
| 4096 | 809 | 41 | 5 | +36 | 14 |
| 4096 + displacement guard | 786 | 13 | 0 | +13 | 4 |

The 4096 loss (`v31/H3C04` −5) is pure displacement: the anchored file already had three delivered
regions, and 3 KiB of extra window pushed out the item holding the asserted lines. A guard that shrinks
the window when the file already has a delivered region removed the loss but also 28 of the 41 gains, so
it is dominated by simply using 2048; the guard was reverted. Receipt: `e2-window/RESULTS-E3.md`.

### Phase 2b/3 — selection diagnostics (`e8ae221`)

`ContextDiagnostics.selection` (additive, absent for non-indexed sources): mode, budgets, `candidates`,
`selected`, per-group `recall_depth`, `depth_truncated` (the pool saturated every route's depth, so absent
evidence is not evidence of absence), enabled `layers` and policy `warnings`. `--trace` prints one footer
line, verified on both corpora:

```
selection: mode=fragment candidates=400 selected=64 depth=50 truncated=true budget=24576B/64i layers=fragment_flow,rank_only,targeted_evidence
```

Gates: engine 854/0/28, CLI 180, MCP 61; no-drift off 128/128, on 240/240 (binary `0a40c017`). Pack bytes
and defaults unchanged.

### 2c measurement before/after (user asked for numbers before merging)

Both binaries frozen, same env (TES + answerability + anchored files), 240 cases:

| Build | Assertion hits | Cases with a different hit vector |
|---|---:|---:|
| base `e8ae221` (`b8bc3215`) | 773 | — |
| branch `3b79c87` (`b11c91c4`) | 773 | **0 / 240** |

Quality-neutral measured twice (pack bytes and per-case hit vectors). Binary hashes differ between
builds of the same commit on this host, so the pack/hit-vector evidence is the reproducible one.

### P2-7 — pack path and a gated debug print (`5958f9d`)

Relative `ZVEC_RAG_EVIDENCE_PACK_FILE` now resolves against the workspace root (`resolve_pack_path`,
unit-tested); the ungated `eprintln!` on the companion budget path becomes `tracing::debug!`. No-drift
off 128/128 and on 240/240 byte-identical.

### P1-7 — displacement accounting: both variants measured NEGATIVE

| Variant | Hits | Net |
|---|---:|---:|
| A: `sum` + partial-overlap credit + reserve protection | 763 | −10 |
| B: `max` + partial-overlap credit + reserve protection | 771 | −2 |

Reverted. The lenient `max` guard is what lets the reserve replace redundant head items; charging those
items at full value removes evidence that was answering. Receipt: `p17-accounting/RESULTS.md`.

## 7. Deliberately not done (and why)

- **P0-3 freshness text split** (drift vs index activity): the text is asserted by ~40 test occurrences across CLI/MCP/daemon; changing the signal is a visible behavior change and needs its own test-update review. Deferred to Phase 1b.
- **CLI/MCP flag for the budget**: waits on owner decision Q2 (default-path budget). The DTO and enforcement exist; no transport exposes it yet.
- **Phase 2 contract extraction** (InterpretedQuery / CandidateSet / MatchSignals): the next work unit; not started.
- **Any reindex, model change, default-flag change, push or deploy.**
