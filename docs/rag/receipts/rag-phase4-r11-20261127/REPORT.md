# Phase 4 R11 — one late-overlap pair arm

**Verdict: KEEP (development replay gates only; not promotion).**  
Run root: `/home/masis/.cache/zvec-grep/rag-phase4-r11-20261127/`  
Frozen preregistration SHA-256: `b59a89e5d7510ad1462bd12d2769a0ff43fbb583ad75c2f40ae3fecbde29aa16`  
Replay policy SHA-256: `e59d645a9f4f9f94be9fe059239ecb2c2b7c1b6307a1dd4482dba05aced0c358`

## Outcome

Exactly one preregistered Rust replay was executed on the fixed 12-case G1K4 pool. R11 improved from 2/3 to **3/3 all-gold**; R10 remained **3/3**; R09 remained **1/1** with identical ordered item content; no C0 all-gold case was lost. C# D11 remained **1/1** and all 12 C# packs were copied byte-identically because the policy is explicitly Rust-only.

| Metric | C0 | late-pair | Gate |
|---|---:|---:|---|
| Rust all-gold cases | 2/12 | **3/12** | no loss; R11 gain |
| Rust exact gold spans | 7/30 | **8/30** | non-regression |
| Rust macro precision | 0.0353558146 | **0.0399737139** | non-regression |
| Rust micro precision | 0.0353588799 | **0.0399774813** | non-regression |
| Rust mean full tokens | 7873.1667 | **7871.9167** | <=1.10x |
| Candidate/C0 token ratio | — | **0.999841233** | pass |
| Rust delivered bytes | 294,834 | 294,866 | each pack <=24,576 |
| C# D11 | 1/1 | **1/1, byte-identical** | pass |
| Integrity errors | — | **0** | pass |
| Frozen-input mutations | — | **0 / 3,041 files** | pass |

The final machine-readable result is `scores/SUMMARY.json`; every entry in its `gates` object is true.

## Frozen rule

The arm is `rust_late_overlap_nonexpanding_pair_v1`. It preserves pool ranks and uses the existing locked arm-A selector/resolver mechanics, without entity RRF sums, route/path/query bonuses, broad entity priority, or increased resolver/pack caps.

At an anchor rank 1..16 whose entity was already attempted and not already paired, the policy may promote one remaining same-entity/path/SHA fragment with rank >=65 whose original content range strictly overlaps the anchor. It skips one intervening candidate from a different entity **and different file**, choosing by `(victim_cost - companion_cost, victim_rank, victim_fragment_id)`. The victim must cost at least the companion and fit the current caps. Anchor and companion must fit the caps; at most one pair is allowed per entity. Processing resumes in unchanged rank order.

The frozen non-expanding pair metric is `companion_accepted_bytes - victim_cost_before <= 0`. All four observed pair deltas are negative. No gold, expected answer, source reference, case-specific path/entity, or score is a policy feature; case IDs only locate fixed traces and name outputs. Gold is read only by the separate scorer/reporting tools.

## R11 rescue and mandatory regressions

`R11 validator.rs` gold-span evidence (`scores/SPAN-AUDIT.json`):

| Gold span | C0 coverage | Candidate coverage | Result |
|---|---:|---:|---|
| 624–2114 | 127/1490 | **1490/1490** | partial → exact |
| 2092–3453 | 1361/1361 | **1361/1361** | exact preserved |
| 7721–9962 | 2241/2241 | **2241/2241** | exact preserved |

The R11 exchange paired anchor rank 10 with same-entity rank 66. The companion accepted 1536 bytes after clipping versus a 1830-byte different-file victim, a **−294-byte** frozen pair delta. This supplied the missing prefix without a foreign entity ahead of it.

R10's three spans (4047–4195, 39860–40369, 45429–45798) each remained fully covered. Its exchange paired ranks 2/101 and skipped a different-file rank-36 fragment, with a **−291-byte** pair delta. R09's sole span remained 822/822 bytes, exact, with identical ordered item signature and token count. D11's 689-byte span remained 689/689, exact, with identical pack bytes and 6395 tokens.

## Pair ledger

| Case | Anchor → companion | Victim | Companion before → accepted | Victim bytes | Frozen pair delta |
|---|---|---|---|---:|---:|
| R01 | 7 → 142 | rank 26, `arg_matches.rs` | 1763 → 1479 | 1765 | **−286** |
| R06 | 5 → 75 | rank 54, `_tutorial.rs` | 1825 → 1541 | 1830 | **−289** |
| R10 | 2 → 101 | rank 36, `error/kind.rs` | 1767 → 1483 | 1774 | **−291** |
| R11 | 10 → 66 | rank 18, `_tutorial.rs` | 1820 → 1536 | 1830 | **−294** |

Full records are in `ledger-rust-late-pair.jsonl`, per-case `ledgers/R*.jsonl`, and `evidence/pair-audit.json`. No pair increased byte occupancy; every pack obeyed 24,576 bytes and 64 items.

## Per-case Rust scores

| Case | C0 exact | Candidate exact | C0 all-gold | Candidate all-gold | Precision C0 → candidate | Token ratio |
|---|---:|---:|---:|---:|---:|---:|
| R01 | 0/3 | 0/3 | false | false | 0.000000000 → 0.000000000 | 1.011634 |
| R02 | 0/3 | 0/3 | false | false | 0.000000000 → 0.000000000 | 1.000000 |
| R03 | 0/4 | 0/4 | false | false | 0.000000000 → 0.000000000 | 1.000000 |
| R04 | 0/2 | 0/2 | false | false | 0.065638480 → 0.065638480 | 0.994398 |
| R05 | 0/3 | 0/3 | false | false | 0.000000000 → 0.000000000 | 1.000000 |
| R06 | 0/2 | 0/2 | false | false | 0.000000000 → 0.000000000 | 1.010214 |
| R07 | 0/2 | 0/2 | false | false | 0.000000000 → 0.000000000 | 1.000000 |
| R08 | 1/2 | 1/2 | false | false | 0.014812403 → 0.014812403 | 1.000000 |
| R09 | 1/1 | 1/1 | true | true | 0.033447266 → 0.033447266 | 1.000000 |
| R10 | 3/3 | 3/3 | true | true | 0.041758242 → 0.041753144 | 1.008008 |
| R11 | 2/3 | **3/3** | false | **true** | 0.150887333 → 0.206307223 | 0.971466 |
| R12 | 0/2 | 0/2 | false | false | 0.117726052 → 0.117726052 | 1.000000 |

R10 has a tiny per-case precision decrease (−0.000005098) but remains all-gold; split macro and micro precision improve. R01 and R06 have collateral pair exchanges with no exact/all-gold change. R04 changed item partitioning (31→29) despite no pair because the preregistered candidate includes the inherited arm-A resolver; its scores and precision were unchanged.

## Integrity and immutability

- Frozen source/case/trace/pack/resolver/tokenizer/model/counter manifest: **3,041 files, 273,798,915 bytes**.
- Before replay, after replay, and after final scoring: **zero changed input paths** (`inputs/input-manifest-before.json`, `evidence/input-manifest-after.json`, `evidence/input-manifest-final.json`).
- Original frozen `SHA256SUMS`: **8/8 OK**.
- Pack checks: source hashes, bounds, UTF-8, exact content, line/column coordinates, no overlapping/duplicate delivered bytes, byte/item caps, pair invariants — **zero errors**.
- Resolver identity remained `32665259f9b43447f9b024a0df918203a99a1ea17571c916f88a71e6ca706395`; model/tokenizer/counter hashes matched preregistration.
- C#: **12/12 packs byte-identical**; D11 independently scored 1/1 (`evidence/csharp-untouched.json`).
- Git: main worktree remains clean at `7a2d1ba`; research worktree remains at `6b6f294` with its pre-existing Phase 1 dirty/untracked files, all mtimes predating this run. Neither worktree has staged files. This task wrote only external artifacts.

## Validation and scorer repairs

- `python3 -m py_compile tools/*.py`: passed before replay.
- Synthetic gold-free rule tests: **8/8 passed**, covering overlap, touch/gap rejection, entity/path identity, rank windows, cost-sufficient victims, tie-breaks, caps, C# bypass, and input immutability.
- Replay, tests, freeze utility, and copied support-code hashes were rechecked unchanged after results.
- The first scoring invocation failed before metrics due a ledger-path typo. With supervisor approval, only the scorer path was corrected to the existing run-root ledger and scoring reran on the same evidence.
- The next scoring invocation correctly showed all quality gates passing but falsely flagged four pair audits because it used `anchor + companion − victim`. With supervisor approval, only the audit formula was corrected to the already-frozen `companion − victim` definition and scoring reran on the same evidence. No replay, policy, constant, tie-break, or threshold changed.
- Failed/corrected receipts are preserved in `logs/score-failed-1.log`, `scores/SUMMARY-reject-before-audit-correction.json`, `logs/score-reject-before-audit-correction.log`, and `evidence/scorer-*-fix.sha256` / `evidence/scorer-*-correction.json`.
- The raw replay ledger field `actual_exchange_delta` includes anchor bytes and is not the frozen pair metric; it is preserved unchanged. `evidence/pair-audit.json` explicitly reports the correct companion-minus-victim values.

## Residual risks and limits

1. **Development-only KEEP.** No held-out set, real-binary p95, production port, deployment, or promotion was performed; Phases 3/5/6 remain untouched.
2. **Attribution limit.** The frozen candidate includes inherited arm-A resolver mechanics plus the one new pair rule. No resolver-only control was run because a second arm was prohibited. R04's no-pair item repartitioning demonstrates that not every pack difference is caused by the pair rule; the result must not be described as a pure pair-only ablation.
3. **Small development set.** Four pair exchanges fired (R01/R06/R10/R11); R11 is the only all-gold gain. Collateral reordering and the tiny R10 per-case precision decrease are disclosed above.
4. **Scorer implementation history.** Two scorer-only defects required approved corrections; the policy replay was never repeated, and all original receipts plus corrected hashes are retained.

## Stop and artifacts

Stopped after this one arm. No second arm, tuning, repository edit, commit, deployment, reindex, model/index/ranker change, or Phase 3/5/6 action occurred.

Key artifacts:

- `PREREGISTRATION.md`, `PREREGISTRATION.sha256`, `CODE-INPUT-SHA256SUMS`
- `tools/replay_late_pair.py`, `tools/score_gate.py`, `tools/freeze_inputs.py`, `tools/audit_results.py`
- `tests/test_late_pair.py`, `logs/unit-tests.log`, `logs/code-hash-check.log`
- `packs/rust/late-pair/R*.json`, `packs/csharp/late-pair/D*.json`
- `ledger-rust-late-pair.jsonl`, `ledgers/R*.jsonl`, `replay-stats-late-pair.json`
- `scores/SUMMARY.json`, `scores/c0-rust.json`, `scores/late-pair-rust.json`, `scores/SPAN-AUDIT.json`, D11 scores
- `evidence/input-manifest-{before,after,final}.json`, `evidence/pack-diff.json`, `evidence/pair-audit.json`, `evidence/csharp-untouched.json`, `evidence/git-final.txt`
- `logs/replay.log`, `logs/score.log`, `logs/mutation-check*.log`, preserved scorer-failure/correction receipts
