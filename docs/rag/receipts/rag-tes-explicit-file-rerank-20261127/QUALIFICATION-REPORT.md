# TES explicit-file rerank — qualification report

Date: 2026-11-27  
Verdict: **NO-GO — candidate rejected and source restored to base.**

## Preregistration and scope

- Plan: `rust/docs/rag-tes-explicit-file-rerank-plan-20261127.md`
- Base commit: `3178c8fcba40697054ed564c31a6c1be200dda3c`
- Branch/worktree: `work/recover-rag-evidence-20261126` in
  `/home/masis/src/zvec-grep-rust-rag-20261126`
- One arm only: explicit-filename candidate ordering by normalized query-term
  overlap with content/metadata before generic facet density.
- No trigger, cap, default, model, index, ranker, storage or corpus change.

## Implementation and parent review

Subagent implemented 83 added lines in `targeted.rs`: one `Scored` field, one
conditional comparator key, and two gold-blind tests. Parent review found no
scope drift and accepted the diff for qualification.

The candidate is preserved in:

- `candidate.patch`
- `targeted.rs.candidate`

After the NO-GO result, `targeted.rs` was restored to HEAD. No candidate code is
left in the worktree.

## Static and test verification

- `cargo fmt --all -- --check`: PASS.
- Focused TES tests: **10 passed / 0 failed**.
- Full `zg-engine --lib`, serial, isolated task-specific `/tmp` TMPDIR:
  **839 passed / 0 failed / 28 ignored**.
- Initial full-suite run under `/home/masis/.cache`: 829 passed / 10 failed; all
  10 failures were the known `/home/masis/.zvec-grep` symlink ancestor error.
  The isolated `/tmp` rerun passed without source/test changes.
- `cargo clippy -p zg-engine --all-targets`: no diagnostic in `targeted.rs`;
  command remains non-clean because of 34 pre-existing `unwrap` diagnostics in
  `fragment_recovery.rs` tests.
- `cargo build -p zg --release`: PASS.
- Research binary SHA-256:
  `fc583f4bf65b9bf91bc4d36753039200151cbd0d0c727ddf829865ebf082e38d`
- Build-info: base commit `3178c8f`, `dirty=true` (expected for an uncommitted
  research candidate).

## Frozen v2.1 regression — PASS

Benchmark SHA-256:
`a8c643d9f36f6cba8b13b47a5dd4e42b7cdb52eef4cea5d677636ce997e56b39`

- All 32 C0 packs identical to baseline.
- Rust TES: 16/16 semantic-complete, 89/89 assertions.
- C# TES: 16/16 semantic-complete, 112/112 assertions.
- Precision and mean tokens identical to baseline.
- Zero integrity/surface errors; zero protected mutation.
- Campaign wall 2:16.08; user 100.21s; system 37.44s; max RSS 430,352 KiB.

v2.1 did not discriminate the candidate: every quality metric remained exactly
at baseline.

## Frozen held-out-v3 confirmation — FAIL

Benchmark SHA-256:
`a9442a721da392e55baef066e5ea8ece59b531f7f06d6def7f4dc6528965bd01`

| Metric | Baseline TES | Candidate | Result |
|---|---:|---:|---|
| Rust semantic assertions | 54/70 | 54/70 | unchanged |
| Rust semantic-complete | 11/16 | 11/16 | unchanged |
| Rust macro precision | .01911999 | .01911954 | **lower** |
| C# semantic assertions | 72/89 | 72/89 | unchanged |
| C# semantic-complete | 12/16 | 12/16 | unchanged |
| C# macro precision | .02987808 | .02978838 | **lower** |
| Total target accuracy | 5/27 = 18.5% | 5/28 = 17.9% | **lower** |

Failed preregistered gates:

- `rust_macro_precision_not_lower`
- `csharp_macro_precision_not_lower`

Other checks passed: no semantic-complete regression, no integrity/budget/
surface errors, tokens within 1.10x, zero protected mutation.

Only six TES packs changed: `H3R01`, `H3C01`, `H3C02`, `H3C03`, `H3C05`,
`H3C10`. The candidate did not recover any incomplete case and added one wrong
C# target. Per-case precision decreased in `H3R01`, `H3C01`, `H3C02`, `H3C03`,
and `H3C10`; `H3C05` improved slightly but remained incomplete.

Campaign wall 1:11.36; user 52.44s; system 20.14s; max RSS 437,784 KiB.

Latency was **not run**, as required by the preregistered stop condition after
quality failure.

## Integrity and runtime

- Zero protected benchmark/source/model/index-manifest changes in both campaigns.
- Two Proxima cache files changed on read in each campaign; operational caches
  only.
- No reindex, merge, push, deploy, production default change or commit.
- Runtime daemon was not touched.
- Final worktree contains only the untracked parent-authored plan; candidate
  source diff is clean/restored.

## Interpretation and next action

The raw query-overlap count hypothesis is not supported. It was insensitive on
v2.1 and slightly harmful on held-out-v3. Do not iterate this scorer after seeing
v3 results.

A separate preregistration is required before any next arm. The cheapest
evidence-backed candidate remains the low-confidence target safety gate
(`tier2:facets` and `tier4:declaration` were 0/5 correct on frozen v3), followed
by a separately designed within-file action/entity coverage scorer if a rerank
arm is still desired.

## Artifacts

- `v21-quality/{RESULTS.json,GATES.json,CHANGED-PACKS.json}`
- `v3-quality/{RESULTS.json,GATES.json,CHANGED-PACKS.json}`
- `logs/tests.log`, `logs/engine-suite-isolated-tmp.log`,
  `logs/clippy-build.log`
- `build-info.json`, `BUNDLE.sha256`, `bundle/`
- `v21-quality-host-{before,after}.txt`, `v21-quality-time.txt`
- `v3-quality-host-{before,after}.txt`, `v3-quality-time.txt`
- `invalid-v21-quality-*` preserves the schema-preflight failure.
- `run_quality.py`, `check_gates.py`, `snapshot_host.sh`, `build_bundle.sh`
