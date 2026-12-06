# D5 — Recovery strategy decision

> **Historical snapshot:** this decision predates the plan-based GC merge to
> `main`. Its E1 branch status and next steps are not current-main status; the
> E1 objective is addressed by the successor maintenance planner. See
> [current engine bottleneck status](CURRENT-ENGINE-BOTTLENECK-STATUS-20261206.md).

## 1. Evidence that decides it

- The merge resolution is formatting-only; no local implementation was dropped
  (D1 §2.2).
- The incremental cost is upstream design `#246`, present since 2026-10-13 and
  identical before and after the merge (D3 §7).
- Pre-merge and post-merge trees measure the same within host noise; the native
  0.8.1 library does not change the optimize cost (D3 §2).
- The one high-value missing capability — durable, bounded maintenance — exists in
  history (E1), was never merged, and ports cleanly onto `main`: **9.87 s vs
  39.99–55.70 s, 556 MB vs 1.9 GB, 92 k vs 5.9 M FS blocks** for the same one-file
  edit, with 54 storage tests green.
- D2's G1–G4 microbenchmarks were real but were judged <1% of the then-profiled
  Ricons pass. A separate Dec 4 pipeline profile later measured 254 s extraction
  and 97 s readback; it did not isolate these candidates, but makes G1/G3 worth
  selective requalification rather than treating the old ranking as final. See
  [current status](CURRENT-ENGINE-BOTTLENECK-STATUS-20261206.md) and the
  [pipeline profile](../index-engine-pipeline-profile-audit-20261204.md).
- The pre-merge tree lacks the merge's durability/correctness fixes; recovering it
  would re-do the merge in reverse (D4 §7).

## 2. Strategy comparison

Scores: ▲ good, ● neutral, ▼ bad. Effort is engineering time on this repository.

| Criterion | A — repair `main` | B — recover pre-merge foundation | C — selective reconciliation |
|---|---|---|---|
| Preservation of historical work | ▲ all of `main` kept; E1/G1 ported deliberately | ▼ discards Dec 1–3 work unless re-ported | ▲ keeps `main`, adds selected history |
| Preservation of upstream value | ▲ `#380/#381/#396/#409/#451/#456` kept | ▼ must forward-port all six + local fixes (D4 §7) | ▲ keeps all |
| Correctness / durability | ▲ keeps skipped-state, WAL, rebuild, table verify | ▼ loses them until re-ported; regression window | ▲ keeps them |
| Native compatibility | ▲ 0.8.1 WAL path already integrated | ● pre-merge is 0.8.0; porting 0.8.1 again is work | ▲ 0.8.1 |
| Performance / scalability | ▲ can reach −80 % incremental with E1 | ▼ no measured gain; same optimize path | ▲ same as A plus micro-optimizations |
| Architectural complexity | ▲ one maintenance policy added | ▼ re-merging two divergent branches | ● more moving parts than A |
| Regression surface | ● bounded (one subsystem) | ▼ large (whole engine re-merge) | ▼ largest (three subsystems at once) |
| Maintenance burden | ● one policy + debt format | ▼ two lineages to reconcile again | ▼ three |
| Effort | 1–3 days to productionize E1 | 1–2 weeks + re-qualification | 1–2 weeks + low-yield work |
| Future development | ▲ continues on the tested line | ● clean but older base | ▲ |

## 3. Verdict

**TARGETED_RECOVERY_RECOMMENDED** — Strategy A, with the E1 bounded-maintenance
port as the recovered capability, followed by the cgroup resource config
(`2e7d0f90`). Strategy B is not justified: it has no performance advantage and
would re-open durability work that is already merged. At the time, Strategy C's
G1–G4 qualification cost was not justified by D2's profile. The later Dec 4
pipeline profile makes targeted G1/G3 requalification reasonable (not a blind
port); see the current status note for the updated disposition.

## 4. Experimental recovery candidate (already built and measured)

| Field | Value |
|---|---|
| Branch | `recovery/e1-bounded-20261204` — two commits on `main` `e783d594` (`6145c891` recovery, `7e580ae0` hardening), the two engine commits touch only `storage/maintenance.rs`, `storage/mod.rs`, `storage/store/mod.rs`, `storage/store/tests.rs`, `pipelines/indexing/service.rs`. The per-commit port history lives on `audit/e1-bounded-port-20261204` |
| Base | `e783d594` (`main`); the measurement-instrumentation commit exists only on the audit branch |
| Original commits | `cc567c47` (policy + debt record), `f152526c` (bench knob), `0a09b71a` (debt restored across sessions), `90de9d68` (crash/concurrency tests), `47cb38b4` (clippy), plus one test-helper adaptation for lazy fragment open |
| Recovered capability | `MaintenancePolicy` (`immediate` default, `scalar-deferred:K`, `bounded:K` via `ZVEC_GREP_MAINTENANCE_POLICY`), durable `{version,dirty,pending,retry}` debt record in `optimize.pending`, per-pass planning, settlement that keeps debt from concurrent writes, fail-safe legacy marker |
| Retained upstream changes | all of `main` (`#380/#381/#396/#409/#451/#456`, skipped content, rebuild probe, table verification) — the candidate is `main` + E1 only |
| Known missing | no CLI entry point to settle debt without a write; no age/time trigger; default remains `immediate`; no native segment statistics; ANN parity only sampled (D3 §6) |
| Tests | on the clean branch: `cargo test -p zg-engine --lib storage::store::tests::` → **55 passed, 0 failed, 6 ignored**; `cargo fmt --all -- --check` → pass; functional checks in `receipts/e1-hardening-checks.txt` |
| Measured result (Ricons-derived, 2.72 GB index, one-file edit) | pipeline **39.99 s → 9.87 s**, optimize **33.5 s → 0.039 s**, peak RSS **1.95 GB → 0.56 GB**, FS output **5.95 M → 92 k blocks**; 4-edit amortized **15.3 s/edit** vs ~50 s |
| Measured result (medium corpus) | line-shift edit **6.77 s → 2.01 s**, optimize **4.71 s → 0.004 s**, RSS **949 MB → 452 MB**, FS **802 k → 37 k blocks** |
| Behaviour risk | deferred states answer queries; FTS/vector top-10 identical on 4/4 queries, hybrid 3/4 (one file lost from top 10); index growth +0.68 % after 3 deferred edits at 2.7 GB |
| Re-assessment findings (both fixed in `7e580ae0`) | (1) a bounded policy also deferred a **full build**, leaving the fresh index unoptimized — now `force_maintenance()` is set on rebuild; (2) a **clean-scan Hit** short-circuited before storage opened and stranded a debt record even under `immediate` — the marker now blocks the Hit. Verified: full build clears debt; an immediate no-op with debt catches up (990 ms vs a 5 ms hit) |
| Remaining blockers | policy default and rollout decision (owner); acceptance of ANN drift; `--maintain` entry point; age trigger; release-profile receipt |

The candidate is deliberately **not** merged into `main` and defaults to today's
behavior. Setting `ZVEC_GREP_MAINTENANCE_POLICY=bounded:4` is what changes the
cost, so the existing production contract is unchanged unless opted in. The
measurement-instrumentation commit (`03002241`) is **not** part of the recovery
branch.

## 5. If the owner prefers to keep `main` untouched

The same numbers can be obtained without any source recovery only by changing
operational practice — there is no configuration knob on `main` that defers
maintenance, because `finalize_writes` has no policy. Concretely, `main` offers
no way to avoid the full merge after an incremental write. That is why the
candidate is the smallest evidence-backed step.

## 6. Recommended sequence

1. Decide the E1 policy and exposure (env-gated experimental → default for
   incremental passes). Keep full builds immediate.
2. Add `zg --index --maintain` (or equivalent) so debt can be settled without a
   write, and an age threshold so a quiet workspace does not stay deferred.
3. Port `2e7d0f90` (cgroup-aware native config) on top; it is independent and
   addresses the 2.6–3.0 GiB peak.
4. Re-run the Ricons one-file and 4-edit scenarios at release profile, plus the
   retrieval parity set with gold labels.
5. Do not restore G1–G4 blindly. Requalify G1/G3 against the newer extraction
   and readback timings; keep G2/G4 archived unless a workload/profile shows
   their paths matter. The Dec 4 profile does not measure candidate-vs-main
   end-to-end effects.
6. Keep the staged-publish-for-incremental design as the next durability item
   (D4 §4), separate from maintenance.

## The bound was already swept — K = 4 is the measured choice

`rust/docs/e1-bounded-maintenance-results-20261110.md` (commit `6012ef4e`) ran
the arms on a dense 300-file corpus with 8 chained trailing edits each:

| Arm | Wall/edit | FS blocks | Growth | Vector p50 | Verdict |
|---|---:|---:|---:|---:|---|
| control | 1.58–1.61 s | 208 k | 1.000 | reference | reference |
| A4 `scalar-deferred:4` | 1.66 s (−3 %) | 172 k (−18 %) | 1.000 | PASS | FAIL |
| B2 `bounded:2` | 1.31 s (−17 %) | 122 k (−41 %) | 1.022 | PASS | FAIL |
| B4 `bounded:4` | **0.97 s (−38 %)** | 78 k (−62 %) | **1.072** | p50 PASS, p95 inconclusive | best safe arm |
| B8 `bounded:8` | 0.81–0.91 s (−42…−50 %) | 56–57 k (−73 %) | 1.134 (thin) | p50 PASS, p95 inconclusive | acceptable, thinner margin |
| B16 `bounded:16` | 0.88 s (−44 %) | 33 k (−84 %) | **1.159 ✗** | **FAIL (1.41×)** | reject |

Why K = 4:
- growth stays at 1.07× (K = 8 is 1.13×, one segment away from the 1.15 gate);
- vector p50 stays inside the noise band in every run; K = 8's p95 straddles
  1.25× and K = 16 clearly fails p50;
- process FS output drops 62 % already at K = 4, and the Ricons-scale run
  (D3 §4) measured +0.68 % index growth after 3 deferred edits at 2.7 GB, which
  is far below the 1.072× of the dense corpus.

The old gate failed K = 4 on wall time because that corpus spends ~0.85–0.9 s
per edit outside maintenance (`≥50 %` was unreachable). On the Ricons-scale
index the same K removes 84 % of the pass, so that objection does not transfer;
the growth/latency constraints that chose K = 4 do. K = 8 is defensible only if
the p95 question is settled on a quiet host; K > 8 is rejected by evidence.

## Annex — index type: HNSW, IVF or exact (Flat)?

"HNSW vs ANN" is a category error: HNSW **is** an ANN structure. The choice is
which native index zvec builds for `embedding`; the engine hardcodes
`IndexParams::hnsw(metric, 50, 500)` in `storage/fragments/mod.rs`.

This is **not an open lever**. HNSW was already compared against Flat in the M4
cost-model point checks (1,024 and 10,000 docs, 256 dims, eight fixed top-10
queries, `rust/docs/archive/v1/m4-incremental-native-index.md` §33): at 1k HNSW
was slower on 6/8 pairs with saturated visits; at 10k it was 0.923 vs 1.062 ms
median with 3/8 slower, wide spread and an unresolved 78/80 vs 80/80 hit
discrepancy — the document explicitly says *"do not infer a stable win"*. The
owner then closed the base+delta line and kept the single HNSW index (2026-11
decision), recording base+Flat as noted-but-not-implemented. zvec exposes
`Ivf`, `IvfRabitq`, `Flat`, `Diskann` and `Invert`, but the evidence does not
support switching.

Recommendation: **keep HNSW**. E1 removes ~80 % of the incremental cost without
touching retrieval semantics or requiring a schema change. Reopening index-type
work needs a product requirement (for example a corpus small enough that exact
search is cheaper than maintaining a graph), not the maintenance cost.
