# 13 — RAG answerability research & engine checkpoint

**Date:** 2026-11-28. **Status:** AGENT_REPORTED / IMPLEMENTED_EXPERIMENTAL (reported); no independent access to local worktree or receipts. Current evidence is the owner-provided agent reports [R1–R5]; not production qualification. Preserve historical benchmark definitions; do not merge numbers across versions.

## 1. Why the research exists

Previous fragment-flow corrections separated true fragment route signals from entity rank aggregation, corrected source-range/BOM and byte-union verification. Research moved toward fragment retrieval and budgeted evidence, not a claim that the production ranker mixes entity and fragment scores. TES baseline targets selected evidence within 24 KiB/64 items. Old broad ranking, reserve-by-route and Reflection variants did not establish generalized gains. [R1]

Reported TES commit `3178c8fcba40697054ed564c31a6c1be200dda3c` on `work/recover-rag-evidence-20261126`, default-off `ZVEC_RAG_TARGETED_EVIDENCE=1`; later local base for answerability is `088fa23` (ancestry not independently inspected). The source baseline is not installed/runtime identity.

Reported v2.1 regression TES improved semantic completeness Rust 11/16→16/16, C# 14/16→16/16; independent v3 32 cases showed much smaller gains (Rust sufficient 11→11, C#/SQL 10→12). Scratch v3.1 fixed Clap scan exclusion of `env/` using explicit no-ignore; not production scan policy fix. Missing evidence must be separated into absent from pool vs present but not selected. [R1]

## 2. First answerability checkpoint (offline)

96 previous traces: TES 255/351 assertions, 61/96 sufficient, 96 missing of which 64 reportedly present in complete single fragments. Fused rank AUC .037 and best-route .107 were reported on the residual selected population; do not generalize to overall rank performance (possible orientation/selection bias). Median pack headroom 8 B; reserve displaces existing evidence.

Frozen signal used query aspect set coverage weighted by corpus-IDF, file anchor and declaration relation; <=3 reserve fragments / 4096 B, pack 24576 B/64. Two frozen new holdouts total 96 cases / 384 assertions: +12 net, zero loss, +3 sufficient; theoretical oracle opportunity 39 under reported reserve cap (not guaranteed realizable without displacement). More recall (`--limit 200`) cost 4.1× wall in reported probe for +4 assertion; no general expansion authorized. [R2]

## 3. Offline v3 follow-up

Residual in-pool 64 assertions across exposed cohorts: coverage floor 35, rank beyond reserves 27, classification edge 2, admitted-but-missed 0. v3 `work/policy_v3.py` prefix `92bb94ed…` introduced file-mention eligibility when matching file in pool, relaxed floor within that file, `cov_new` (aspect mass absent from A0 pack). Same pool and caps; no additional model/schema/depth.

Holdout-3 frozen prefix `d89d98fa…`: 48 cases / 192 assertions.

| Policy | Correct | Gain vs A0 | Lost | Sufficient | Precision | Signal total |
|---|---:|---:|---:|---:|---:|---:|
| A0 TES | 143 | — | — | 35 | .01837 | — |
| Checkpoint | 156 | 13 | 0 | 38 | .02054 | 10.10 s |
| v3 | 164 | 21 | 0 | 40 | .02123 | 3.31 s |

G2 +8 vs checkpoint (required +4) PASS; G3 C# precision .024999→.024993 FAIL by 6e-6; reported G1/G4/G5 PASS. **Not full prereg PASS.** Across five offline cohorts 240 cases/927 assertions (the earlier 864 figure was a stale line in `REPORT-2.md`, not a different denominator); checkpoint +52, v3 +71; in-pool opportunity recovery 54/131→74/131 (Rust 38→57, C# 16→17). 3 B64 losses remained. C# residual intra-file ambiguity example H3C05: correct 601 B fragment offset 3772 held 3 assertions, other same-file offsets 13180/36723/16582 admitted. Do not assert every C# miss has same cause.

Rejected variants: novelty token/range, byte dedupe/min_new_frac (overlap can be useful after displacement), size normalization, floor sweep, escape hatch, flow/definition prior, DF-filtered probes, require_anchor. No re-opening heuristic sweep by default. [R3]

## 4. Latest Rust engine candidate (not exact port)

Reported local worktree `/home/masis/src/zvec-grep-rust-rag-20261126`, branch `work/recover-rag-evidence-20261126`, base `088fa23`. At report time the candidate was uncommitted. The checkpoint is now committed locally as `be466fd` (`research(rag): add opt-in answerability reserve with displacement guard`, 2026-11-28) and is **not pushed**.

| File (relative to engine indexed search) | Reported change |
|---|---|
| `fragment_recovery/answerability.rs` | 691 lines, anchors, candidate-pool IDF, cov/cov_new/decl/mention, file eligibility, <=3 reserves/4096 B, loss guard, 5 tests |
| `fragment_recovery.rs` | `RecoveryOptions::answerability_reserve`, `Role::Answerability`, TES→A0→reserve, +48/−7 lines (net +41) |
| `context.rs` | `ZVEC_RAG_ANSWERABILITY_RESERVE`, opt-in/default-off |

`ZVEC_RAG_ANSWERABILITY_RESERVE` is a silent no-op unless `ZVEC_RAG_FRAGMENT_RELEVANCE=1` (or `ZVEC_RAG_FRAGMENT_SELECT_V2=1`) is also set, because `fragment_budget_select` only runs in that branch (`pipelines/indexed_search/context.rs:251-253`).

Material deviations from offline v3:

- Corpus-IDF → **candidate-pool IDF**, reported corpus DF unavailable in engine. Different scope, distribution and sensitivity to retrieval depth. Not a parity port; do not assume native Zvec can provide equivalent DF.
- Displacement guard: accept reserve only when `value(reserve) >= 1.5 * value(A0 item displaced)` in trial pack using `accept_actions` (margin .5). Exact multi-item and overlap accounting unverified. Candidate-only guards did not solve losses in reported trials.
- Offline prediction for changed candidate +67/2 lost/184 sufficient; binary observed +63/2 lost/183 sufficient. Four assertion difference is not parity; inspect only if relevant to qualification/design. Reused exposed/holdout cohorts are regression cohorts for this changed policy, not fresh independent confirmation.

## 5. Reported binary qualification

Flag-off: 128/128 packs byte-identical to frozen TES receipts (v3.1 32, H1 48, H3 48), zero integrity errors. Does not imply all 240 flag-off packs independently checked against historical receipts.

Flag-on same binary against flag-off A0; 240 cases / **927 assertions** (159 + 192×4, matching the frozen benchmark files and every `RESULTS.json`; the 864 figure was stale, so offline and engine denominators agree).

| Cohort | A0→on | Net | Lost | Sufficient | Precision |
|---|---|---:|---:|---|---|
| v3.1 | 127→136 | +9 | 0 | 23→25 | .02545→.03014 |
| B64 | 128→149 | +21 | 2 | 38→42 | .03269→.03840 |
| H1 | 148→156 | +8 | 0 | 37→39 | .02002→.02107 |
| H2 | 145→149 | +4 | 0 | 36→37 | .02158→.02223 |
| H3 | 143→164 | +21 | 0 | 35→40 | .01837→.02118 |
| Total | 691→754 | +63 | 2 | 169→183 | increased each cohort |

Assertion coverage 74.5%→81.3% (+6.8 percentage points); sufficiency 70.4%→76.25% (+14 cases). Net +63 with 2 lost implies +65 gained if gain/loss definitions are consistent; report net as primary. Aggregate precision does not resolve language-level G3.

`cargo test -p zg-engine --lib`: 843 pass/0 fail/28 ignored with isolated TMPDIR; two default TMPDIR config test failures reported as pre-existing environmental issues, not independently verified. `cargo fmt` clean; new module 0 clippy diagnostics, 40 pre-existing elsewhere as reported. Only Proxima read-cache mutation reported.

Paired alternating arm latency: median ratios 1.025 and 1.062 (12×5 and 6×10); p95 1.147 and 1.089; median per-case +0.03…+0.08 s. Host load sensitive; no SLA and no engine signal instrumentation yet. No verified RAM/CPU delta for the Rust signal. [R4]

## 6. Build & receipts

Release workaround `ORT_DYLIB_PATH=~/.local/lib/libonnxruntime.so.1` (1.21.0), pinned archive download blocked. Bundle `bin/zg` SHA prefix `34052747…`, `lib/libonnxruntime.so.1`, `lib/libzvec_c_api.so`. Not a qualified release artifact; exact hashes/ABI/packaging pending. Cleanup: deleted 5.3 GB build target, zstd 368 traces SHA-256 round-trip, removed temporary latency traces, receipt 717 MB, free disk 11 GiB as reported. No new production install/reindex/merge/push reported.

Paths (agent host, not accessible here):
- `~/.cache/zvec-grep/rag-answerability-20261128/REPORT.md`, `REPORT-2.md`, `CHECKPOINT.md`, `PREREG*.md`, `FREEZE*.json`, `PREREG-holdout3.md`, `FREEZE-holdout3.json`, `benchmark-holdout3.json`, `run/`, `run2/`, `run3/`, `run-depth/`, `artifacts/*.json`.
- `PORT-QUALIFICATION.md`, `CLEANUP-PORT.md` (reported receipt filenames; parent path verify on agent host).
- `rust/docs/answerability-reserve-20261128.md` (inside commit `be466fd`, not pushed).

## 7. Verdict and next boundary

Agent verdict: port GO opt-in, default-off; promotion NO-GO. Advisor recommends preserving a research checkpoint, not fixing two B64 losses with new heuristics, not claiming exact port or release. Architecture alignment is next design task after owner approval, not a new implementation mandate. Policy changes require independent fresh holdout and pre-frozen gates. Current production status must be checked separately; no inference from binary build or research branch.

The [11](11-PRODUCT-ARCHITECTURE-SPEC.md) / [14](14-ARCHITECTURE-ALIGNMENT-AND-DECISIONS.md) claims about typed relations are not met today: no extractor emits a `FileGraphResult` (`extraction/spi.rs:66-70`), and `IndexStore::open` opens the graph store with `graph_enabled = false` (`storage/store/mod.rs:231-235`).
