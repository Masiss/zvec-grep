# D5 — Recovery strategy decision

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
- G1–G4 are real but micro-scale against the current profile (D2 §D); they target
  <1 % of a Ricons pass, not the 45 s optimize.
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
would re-open durability work that is already merged. Strategy C's extra
component (G1–G4) is not worth its qualification cost at current scale; keep it on
the shelf.

## 4. Experimental recovery candidate (already built and measured)

| Field | Value |
|---|---|
| Branch | `recovery/e1-bounded-20261204` — one commit directly on `main` `e783d594`, engine files only (`storage/maintenance.rs`, `storage/mod.rs`, `storage/store/mod.rs`, `storage/store/tests.rs`). The per-commit port history lives on `audit/e1-bounded-port-20261204` |
| Base | `e783d594` (`main`); the measurement-instrumentation commit exists only on the audit branch |
| Original commits | `cc567c47` (policy + debt record), `f152526c` (bench knob), `0a09b71a` (debt restored across sessions), `90de9d68` (crash/concurrency tests), `47cb38b4` (clippy), plus one test-helper adaptation for lazy fragment open |
| Recovered capability | `MaintenancePolicy` (`immediate` default, `scalar-deferred:K`, `bounded:K` via `ZVEC_GREP_MAINTENANCE_POLICY`), durable `{version,dirty,pending,retry}` debt record in `optimize.pending`, per-pass planning, settlement that keeps debt from concurrent writes, fail-safe legacy marker |
| Retained upstream changes | all of `main` (`#380/#381/#396/#409/#451/#456`, skipped content, rebuild probe, table verification) — the candidate is `main` + E1 only |
| Known missing | no CLI entry point to settle debt without a write; no age/time trigger; default remains `immediate`; no native segment statistics; ANN parity only sampled (D3 §6) |
| Tests | on the clean branch: `cargo test -p zg-engine --lib storage::store::tests::` → **54 passed, 0 failed, 6 ignored**; `cargo fmt --all -- --check` → pass; functional check `ZVEC_GREP_MAINTENANCE_POLICY=bounded:4` on the medium corpus wrote `{version:1,dirty:15,pending:1,retry:false}` and skipped optimize (2.7 s pass, receipt `clean-branch-bounded-check.out`) |
| Measured result (Ricons-derived, 2.72 GB index, one-file edit) | pipeline **39.99 s → 9.87 s**, optimize **33.5 s → 0.039 s**, peak RSS **1.95 GB → 0.56 GB**, FS output **5.95 M → 92 k blocks**; 4-edit amortized **15.3 s/edit** vs ~50 s |
| Measured result (medium corpus) | line-shift edit **6.77 s → 2.01 s**, optimize **4.71 s → 0.004 s**, RSS **949 MB → 452 MB**, FS **802 k → 37 k blocks** |
| Behaviour risk | deferred states answer queries; FTS/vector top-10 identical on 4/4 queries, hybrid 3/4 (one file lost from top 10); index growth +0.68 % after 3 deferred edits at 2.7 GB |
| Blockers before production | policy default and rollout decision (owner); acceptance of ANN drift; catch-up trigger design; receipt at release scale |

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
5. Leave G1–G4 archived; revisit only with a profile that shows the
   embedding-input/projection path above noise.
6. Keep the staged-publish-for-incremental design as the next durability item
   (D4 §4), separate from maintenance.
