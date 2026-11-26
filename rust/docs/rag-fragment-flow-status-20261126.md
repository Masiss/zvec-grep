# RAG fragment-flow status — 2026-11-26

This is the current research checkpoint for the active branch
`work/recover-rag-evidence-20261126`. It does not change the promoted RC3
runtime described in [`continuation-20261125-rc3-promotion.md`](continuation-20261125-rc3-promotion.md).

## Bottom line

- **Implementation**: `DONE` for the corrected fragment-centric flow, all four
  contract fixes, and the opt-in direct exact-file/header evidence prefix.
- **Qualification**: the direct-file route passes Phase 1/2, C# v3 and held-out
  non-regression gates. Held-out gains are neutral (C# precision/tokens improve
  slightly without an exact/all-gold gain; Rust is identical), so this is not a
  both-split quality-improvement claim.
- **Production**: the new flag remains off by default. Promotion/deployment is a
  separate Phase 6 action conditional on clean release and rollback gates.

## Branch and artifacts

- Active branch: `work/recover-rag-evidence-20261126` @ `bef0252`
- Base for this research line: `main` @ `51c9eba`
- Worktree: `/home/masis/src/zvec-grep-rust-rag-20261126`
- Installed runtime binary remains SHA-256
  `940180c7c74a199c5effbaec604bb69af1a9e9bdfb46881beb6231a838a9be2d`.
- Artifact roots:
  - `~/.cache/zvec-grep/rust-rag-20261126/`
  - `~/.cache/zvec-grep/potion-capability-20261126/`
  - `~/.cache/zvec-grep/discovery-selection-20261126/`
  - `~/.cache/zvec-grep/recover-rag-evidence-20261126/`
  - `~/.cache/zvec-grep/fragment-flow-20261126/`
  - `~/.cache/zvec-grep/fragment-ranking-20261126/`
  - `~/.cache/zvec-grep/correct-flow-20261126/`

## Research progression

| Stage | Branch tip | Result |
|---|---|---|
| Rust RAG investigation | `c20257f` | Independent `clap` corpus; selection dominates; no universal arm |
| Potion capability | `2e932ae` | Static token embedding; no headroom for rerank/late interaction |
| Discovery/selection | `b05960d` | Fusion clean; rank/cutoff and packing lose evidence |
| Recover RAG evidence | `5eab0b5` | RAG-only lineage switches; no universal arm |
| Fragment-centric flow | `0ca0090` | Fragment identity preserved; no universal arm |
| Fragment relevance/selection | `6eef417` | Ranking and budget flow implemented; quality/latency regression |
| Corrected flow | `bef0252` | Four contracts fixed and verified; still NO-GO |

## Current implementation contract

Flow:

`Fragment Discovery → Fragment Fusion → Fragment Ranking → Budget-driven Selection → Verified Evidence Pack`

1. Fusion uses each fragment's own route rank and raw score; entity recall
   contributes only route query text.
2. Ranking reads `SearchHit.signals` (runtime FTS/Potion), never optional
   observability trace.
3. Selection source identity is `(relative_path, file_sha256)`; overlap is
   computed on `content_range`; only duplicate source lines are clipped.
4. Byte budget (24 KiB) is primary; item count (64) is a safeguard.

Env gating keeps normal search unchanged:
`ZVEC_RAG_FRAGMENT_FLOW`, `ZVEC_RAG_FRAGMENT_RELEVANCE`,
`ZVEC_RAG_BUDGET_SELECT`, `ZVEC_RAG_RANK_RRF_ONLY`,
`ZVEC_RAG_FRAGMENT_SELECT_RANK_ONLY`,
`ZVEC_RAG_BYTE_BUDGET`, `ZVEC_RAG_ITEM_BUDGET`,
`ZVEC_RAG_EVIDENCE_PACK_FILE`.

## Verification

- Focused engine suite: **54 passed, 0 failed, 1 ignored**.
- Real trace lineage audit: Rust `400/400`, `400/400`; C# `800/800`, `400/400`
  fragment route rank/score checks.
- Normal-search parity: **6/6 sampled Rust/C# cases byte-identical**.
- Corrected-flow qualification at 24 KiB:
  - K0 baseline exact: Rust `0.250`, C# `0.083`
  - K1 previous fragment exact: Rust `0.153`, C# `0.167`
  - K4 best corrected exact: Rust `0.125`, C# `0.083`; p95 C# `7.77 s`
  - No arm passes the preregistered both-language gate.
- Task correctness Rust: K0 `3/12`, K1 `0/12`, K4 `2/12`; C# `0/12` for all.
  C# keyword grading remains weak/high-abstention.

## Reports and receipts

- `benchmarks/rust-rag/REPORT.md`
- `benchmarks/potion-capability/REPORT.md`
- `benchmarks/discovery-selection/REPORT.md`
- `benchmarks/recover-rag-evidence/REPORT.md`
- `benchmarks/recover-rag-evidence/FRAGMENT-FLOW-REPORT.md`
- `benchmarks/recover-rag-evidence/FRAGMENT-RANKING-REPORT.md`
- `benchmarks/recover-rag-evidence/CORRECT-FLOW-REPORT.md`
- Preregistrations and tools live alongside those reports.

## Selection recovery continuation (2026-11-26)

The owner-authorized execution of `docs/rag/selection-recovery-plan-20261126.md`
is recorded in [`../../docs/rag/selection-recovery-report-20261126.md`](../../docs/rag/selection-recovery-report-20261126.md).
The follow-up coordinate repair and verified-pack replay is recorded in
[`../../docs/rag/fragment-coordinate-repair-report-20261126.md`](../../docs/rag/fragment-coordinate-repair-report-20261126.md);
all 24 dev packs now have zero verifier gaps, while the quality verdict stays
NO-GO. The owner-authorized entity-anchored span replay is recorded in
[`../../docs/rag/entity-anchored-span-replay-report-20261126.md`](../../docs/rag/entity-anchored-span-replay-report-20261126.md).
Both expansion arms passed integrity but added zero all-gold questions; B only
improved byte precision. The measured blocker was anchor scheduling: many
gold-bearing entities are already in the frozen pool but their fragment
anchors are not eligible before the byte cap or four-entity resolver quota.
The single authorized oracle anchor-order probe is recorded in
[`../../docs/rag/oracle-anchor-order-report-20261126.md`](../../docs/rag/oracle-anchor-order-report-20261126.md).
Prioritizing gold-bearing entity anchors raised all-gold cases from 2 to 7 Rust
and 1 to 3 C#, with no C0 losses. This is a gold-aware upper bound, not a
deployable ranker. The authorized gold-blind RRF/path scheduler v1 is recorded
in [`../../docs/rag/entity-scheduler-v1-report-20261126.md`](../../docs/rag/entity-scheduler-v1-report-20261126.md);
it rescued R11 but lost mandatory R10, rescued no C# case and lost D11, so its
verdict is NO-GO. The stored-metadata hybrid reranker plus soft entity-byte
scheduling is recorded in
[`../../docs/rag/hybrid-ranking-v1-report-20261126.md`](../../docs/rag/hybrid-ranking-v1-report-20261126.md).
Independent parent review passed the frozen offline gates: R10 remains 3/3, D11
is preserved, C# D04 becomes all-gold, precision improves in both splits and
mean tokens fall. Rust adds no all-gold case and R11 remains unresolved, so this
is a research candidate only. A follow-up feature study and concrete fix design
are recorded in
[`../../docs/rag/ranking-fix-proposal-20261126.md`](../../docs/rag/ranking-fix-proposal-20261126.md):
use a reserved multi-route entity slate (base, content TF-IDF, metadata and query
facets) before soft budget scheduling, rather than one additive score. The
authorized multi-route v1 replay is recorded in
[`../../docs/rag/multi-route-slate-v1-report-20261126.md`](../../docs/rag/multi-route-slate-v1-report-20261126.md);
it rescued R12 and preserved D04/D11/R10, but failed the stronger gates
(Rust 3/12 and 9/30 exact; C# 2/12 and 3/25; R11 still 2/3), so verdict is
NO-GO.
The G1 coordinate adapter was fixed (exclusive evidence endpoint and all
clipped remainders preserved) and an env-gated coverage selector was tested and
rejected. Rust G1K4 exact coverage rose from `0.125` to `0.208`, but C# exact
`0.083` remains below K1 `0.167`; promotion verdict remains **NO-GO**. No
production binary, daemon, index, model, default or held-out data changed.

## Direct-file/header checkpoint (2026-11-27)

The staged plan in `docs/rag/rag-implementation-plan-20261126.md` was executed
through Phase 5. The engine change is opt-in via
`ZVEC_RAG_DIRECT_FILE_HEADERS=1`; it transforms the actual `ContextResult.items`,
not only the research evidence-pack file. Flag-off behavior remains unchanged.

- Phase 1: 24/24 flag-off parity; C# v2 only D10 changes, reaching 3/12 all-gold
  and 5/25 exact. Real indexed-context tests cover returned items with and
  without a pack-file env.
- Phase 2: Rust R10 3/3 and R09 preserved, exact 7/30 unchanged, no Rust gain.
- Phase 3: benchmark v3 adds source-grounded query context for D07/D12 without
  changing gold. C0 reaches 5/25 exact; direct-file reaches 7/25 and 3/12
  all-gold, gaining D10 with no C0 loss.
- Phase 4: one targeted R11 late-overlap pair arm keeps R11 3/3, R10 3/3 and
  D11 byte-identical; one minimal D04 exact-symbol prefix arm gains D04. Both
  are development-only KEEP results and are not ported by this checkpoint.
- Phase 5: 16 frozen held-out cases (8 Rust, 8 C#/SQL), 352 invocations. All
  quality/integrity/mutation/latency gates pass. C# changes only HC05 with no
  exact/all-gold gain; Rust packs are identical. p95 ON/C0 is 1.0 for both
  splits. No both-split improvement claim is made.

Held-out v1.1 corrects HC02's AppSettings direction before evaluation: the SQL
uses `NOT EXISTS (...) OR o.Type IN (SplitString(...))`, an inclusion list, not
an exclusion list. v1 is preserved. Detailed parent receipts live under
`~/.cache/zvec-grep/rag-plan-execution-20261127/` and the phase artifact roots.

## Local engine/binary audit (2026-11-26)

The read-only audit is recorded in
[`../../docs/rag/zg-engine-binary-audit-20261126.md`](../../docs/rag/zg-engine-binary-audit-20261126.md).
The installed `51c9eba` engine and daemon are healthy and search-capable, but
they intentionally predate the research ranker and coordinate repair. The
wrapper hardcodes `zg-51c9eba`; G1 is a dirty `313e48d` build and needs
`LD_LIBRARY_PATH=/home/masis/.local/lib`. Direct CLI use from the research
worktree also fails before search because `/home/masis/.zvec-grep` is a symlink.
No binary, wrapper, daemon, index or service was changed.

## Remaining bottleneck and next authorized action

No further ranking variant is authorized by this checkpoint. The direct-file
route is qualified as an opt-in, default-off capability; it does not resolve the
remaining Rust/R11 representation and recall limits, and the separate D04/R11
development arms are not integrated. The next action is Phase 6 only: one clean
release build from the committed checkpoint, packaging/loader/parity checks,
rollback rehearsal and controlled local deployment. If any gate fails, stop at
NO-GO and leave the current runtime unchanged.
