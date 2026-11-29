# R4 external-agent adapter — review start here (2026-11-20)

## What this is
Private experimental integration letting an external agent use zvec-grep
capabilities under the frozen R0 cumulative budget, plus the audit that
qualifies it for the three-arm benchmark (A: hybrid search control;
B: engine-managed R4 workflow; C: agent-driven evidence tools).

## Read in this order
1. docs/r4-external-agent-adapter-20261120.md — implementation report.
2. docs/r4-adapter-audit-20261120.md — audit findings F1-F9, verdicts.
3. source/zg-r4-adapter/src/lib.rs — session, ledger, budget enforcement,
   flock transaction (the file to scrutinize hardest; see `call`, `admit`,
   `lock`, `reload_ledger`, `apply_file_budget`).
4. source/zg-r4-adapter/tests/contract.rs — 29 contract/safety controls,
   including concurrency races, crash sweeps and budget invariants.
5. driver/r4_bench_driver.py — the mediated answerer boundary.
6. receipts/ — race, crash, isolation, perf and sanitized smoke evidence.

## Critical/high findings (fixed and pinned by tests)
- F1 CRITICAL concurrent budget race (repro pre-fix: 5/8 racers admitted;
  post-fix: 1/12) — flock transaction + reload-under-lock.
- F2 HIGH final verification could be budget-blocked — verify now consumes
  no investigation slot (bytes still accounted).

## Rejected suspicions (evidence in the audit report)
- "117 files violate <=32": pool visibility vs delivered files distinction.
- Ledger corruption on crash: all-or-nothing commit verified by kill sweeps.
- CLI-level errors as accounting bypass: pre-admission; the mediated driver
  halts on any non-envelope output.

## Gates not passed (owner decisions outstanding)
- Private-source inference authorization (identified openai endpoint) for
  frozen D01-D12.
- Push authorization for the experimental branch.
- Answer quality (C1-C6/C3): NOT_MEASURED until the above opens.

## Reproduce the important tests
cargo test -p zg-r4-adapter          # 29 contract tests incl. races
python3 driver/r4_bench_driver_selftest.py <adapter-bin> <corpus-root> <out-dir>
Build (see git/identities.txt for the exact tree):
ZG_ORT_CACHE_DIR=<ort-cache> CARGO_TARGET_DIR=<target> cargo build -p zg-r4-adapter
