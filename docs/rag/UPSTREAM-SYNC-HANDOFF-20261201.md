# Handoff — upstream sync (engine) and its impact on the RAG work

**Written 2026-12-01 for a separate agent that will own the upstream check/merge.** Scope: engine.
The RAG selection layer is *not* that agent's deliverable, but a merge will move the ground the RAG
measurements stand on. Read this before touching either tree.

## 1. Snapshot (verified, `git fetch` done)

| item | value |
|---|---|
| upstream/main | `bc9779ec` (2026-12-01, 62 commits after our sync point) |
| fork main | `5390e0ca` (276 commits after the sync point) |
| last-synced upstream = merge-base | `e1f93d25` (2026-10-30) |
| RAG selection layer | branch `work/recover-rag-evidence-20261126` @ `c5051e38` (37 commits ahead of main, **unmerged**) |
| upstream files under `rust/` changed since sync | 392 |
| fork files under `rust/` changed since sync | 250 |
| **overlap (conflict surface)** | **90 files** |
| worktrees | `/home/masis/src/zvec-grep` (main, dirty docs) and `/home/masis/src/zvec-grep-rust-rag-20261126` (experiment, dirty) — repo rule: at most two |

Full evidence: `~/.cache/zvec-grep/upstream-delta-20261201/DELTA.md` (`305a2798…`, recovered verbatim
from the scout session artifact `ce79e20e…`) and `delta.json` (`e008582e…`).

## 2. What the merge is really deciding

The fork's **default path** (plain `zg`, no `ZVEC_*`) is **not** upstream-equivalent. Verified by the
parent, not taken from prose:

| # | ungated difference | evidence | severity |
|---|---|---|---|
| R1 | FTS query became `"t1" OR "t2" …` (≤64 terms) instead of `set_match_string`; boolean operators are stripped as terms | fork `storage/fragments/mod.rs:586-599` vs upstream `:229` | **high** |
| R2 | C# lexical text drops `scope`, so `Namespace.Class` prefixes are no longer indexed | fork `indexing/pipeline.rs:1593-1601`; no such branch upstream | **high** for C# |
| R3 | `.cs` yields declaration + gap entities instead of text chunks: entity count, fragment bounds, FTS corpus, dedupe keys all change | fork `extraction/code.rs:112,118,251,316`; zero `csharp` refs upstream | **high** |
| R4 | ranking scores the whole pool and discards fusion slots; upstream now reranks code candidates only | fork `ranking/mod.rs:263-306` vs upstream `:87-142` | medium-high |
| R6 | zvec 0.8.0 vs upstream 0.8.1 + WAL; foreign index readability **untested** | `Cargo.lock:4519` | medium |

R5 (no `matched_symbol_recall` tie-break), R7 (embedding reuse default-on), R8 (`=0` **enables**
presence-gated paths on main), R9 (`ZVEC_RAG_RANK_LIMIT` redefines the cut) are also in `delta.json`.

So the merge owner must decide, per class, whether the fork keeps these as intentional product
decisions (then they belong in a spec and in tests) or reverts to upstream semantics. That decision
is owner-level, not a merge mechanic.

## 3. What a merge does to the current RAG work

1. **Order matters.** Merge upstream into `main` first; only then rebase/merge
   `work/recover-rag-evidence-20261126` onto it. Merging the RAG branch first forces the 90-file
   conflict surface to be resolved twice.
2. **Shared seam files.** The RAG layer edits `pipelines/indexed_search/{pipeline.rs, context.rs,
   ranking/mod.rs, storage/fragments}` — exactly the files upstream changed in #447/#441. Expect
   textual conflicts in `pipeline.rs` (recall/fusion), `ranking/mod.rs` (rerank scope) and
   `context.rs` (selection).
3. **Presence-gate trap becomes a real bug after merge.** On `main`, `ZVEC_RAG_FRAGMENT_FLOW` and
   `ZVEC_RAG_NO_DIVERSITY` are tested with `var_os(..).is_some()`, so `=0` *enables* them. The fix
   lives only on the experiment branch (`selection.rs`). If the merge lands on `main` without that
   file, the operator footgun survives into the merged tree.
4. **Every frozen RAG number is tied to `c5051e38`.** 770/927 hits, 229/301 spans, the stage-trace
   contract, the 240-case packs used as C0 parity, and the M1/d200 receipts were all produced on that
   source. R1/R3 change FTS corpus and fragment boundaries, so **after a merge the baseline must be
   re-frozen and re-measured**; the old receipts stay valid only as history, never as the new control.
5. **Stage-trace instrumentation may collide with upstream's `stage_trace.rs` (#441).** The fork
   replaced it with `ZVEC_DISCOVERY_TRACE_FILE` JSONL. Pick one mechanism; do not keep two
   diagnostic schemas alive by accident.
6. **Benchmarks and receipts stay pinned to their source.** `docs/rag/receipts/**` and the cache
   artifacts are evidence for a specific commit; a merge does not retroactively validate them.

## 4. Post-merge verification the RAG side needs (not optional)

- Default-path parity: plain `zg` query set, no `ZVEC_*`, old binary vs merged binary — byte-identical
  ranking/pack, or an explicit, listed diff accepted by the owner.
- C0 re-freeze: rebuild the 240-case baseline, publish a new manifest hash, and record which numbers
  moved because of the merge (expected: FTS ranks and C# entity counts).
- Re-run one cheap safety arm (fragment profile, depth 50, 24 KiB) to confirm 0 integrity errors and
  the 24 KiB / 64 item caps; do not treat the drift as a RAG result.
- Re-check the presence-gate semantics on the merged tree (`ZVEC_RAG_*=0` must mean off).

## 5. Do not

- Do not rebase a frozen gate after seeing results, and do not edit a frozen prereg.
- Do not overwrite existing receipts, manifests or the Rev7 trace artifacts; corrections go in dated
  addenda.
- Do not delete the experiment worktree while it holds the only copy of the RAG layer.
- Do not claim transfer or product quality from the exposed 240 cases after the merge.
