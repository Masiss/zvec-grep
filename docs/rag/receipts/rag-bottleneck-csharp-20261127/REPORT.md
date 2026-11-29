# C# bottleneck lane report

**Lane verdict: REJECT.** The investigation deliverables are complete; the one
valid preregistered selection arm did not recover HC03 or HC06 and is not a
KEEP. No production or repository action is authorized or recommended from this
result.

## Frozen scope and identity

- Protocol SHA-256:
  `dfee59d57f8b36e77e595dfa17b40e5b98906931c3202e6ec7d7f6d8fc32c560`.
- Held-out v1.3 benchmark SHA-256:
  `2ee2553c81258b2a1d16d392f111f4ff657c882152db2fe9aa1b6f35b7c3c87b`.
- Held-out v1.3 manifest SHA-256:
  `3703298dc9d7d4892a584e79d9e9c957529c9a8579895196530ab068d25c0c38`.
- C# v3 development benchmark SHA-256:
  `8816d5ecfff2bd767d52f3fa62d985e9cedb80518bd9e0b9ff35bc308da4fe7b`.
- Final preregistration seal:
  `048740ace7bc5bd18e60d8381a142b4042015801c010488d5a47c08c8035d1c4`
  (`PREREGISTRATION-ARM-1.sha256.sha256`).

All writes are under this external task root, plus the authoritative parent
output file requested for this run. Git worktrees remained read-only.

## Root-cause result

The full ledger is `ROOT-CAUSE.md` and `ledgers/root-cause-ledger.json`.

- **HC03 — budget starvation.** Complete 1,033-byte gold content is full in
  loaded, ranked, and pool unions. The complete 1,034-byte pool candidate is
  rank 29. C0 had used 24,117 bytes across 26 items/14 files/21 entities, leaving
  459 bytes. Pack coverage was 0/1,033.
- **HC06 — late-rank budget starvation.** Complete 1,609-byte gold content is
  full in loaded/ranked/pool unions. The first full ranked/pool candidate is
  rank 124, cost 1,778; C0 had used 24,544 bytes across 28 items/25 files/28
  entities, leaving 32 bytes. The exact declaration candidate at rank 147 was
  also unavailable. Pack coverage was 0/1,609.
- **HC04 — pool representation loss, out of lane.** Only 2,906/4,181 content
  bytes exist in loaded/ranked/pool unions; `[1882,3157)` (1,275 bytes) is absent
  from every candidate. Selection cannot recover it.
- **HC07 — exact after erratum.** Corrected v1.2/v1.3 content `[365,3527)` is
  fully covered by C0 union `[365,6258)`. The v1.1 nine-byte whitespace/LF
  shortfall is preserved as historical benchmark-coordinate evidence, not a
  scheduling target.

Development cross-checks separate budget starvation (D04/D07), early exact
coverage to preserve (D09/D11/D12 Organization), and representation/context loss
(D07/D12 SQL, D10). D09 and D11 remained exact throughout.

## ARM-1

Policy: choose exactly one lowest-original-rank pool candidate from a
`(path,SHA256)` absent from the C0 pack, insert it at its original pool rank,
then replay C0 selected actions with unchanged 24,576-byte/64-item caps and
whole-piece budget accounting. No gold, question text, entity sums/caps,
ranker-weight tuning, multi-route slate, reindex, or model execution was used.
The exact algorithm and gates are in `PREREGISTRATION-ARM-1.md`.

### Implementation correction

The first execution is preserved under `invalid-run-1/` and is not quality
evidence. It used selected-event order rank instead of original pool rank,
contrary to the preregistration. `CORRECTION-ARM-1-001.md` records the defect
and exact correction. The original run, code, seal, scores, logs, packs, and
mutation receipts were preserved before editing. The correction changed no
policy feature, constant, tie-break, input, gate, or scorer. Nine synthetic tests
and all 20 byte-identical C0 control reconstructions passed before the first
valid replay. The valid ARM-1 was then executed once; the invalid execution does
not count toward the one-valid-arm limit.

### Valid result

ARM-1 is a **semantic no-op on all 20 cases**. The reserve was placed at its
preregistered rank but no budget was reserved ahead of earlier C0 actions:

- HC03 reserve: rank 29, `[0,1034)`, `used_before=24117`, remaining 459,
  requested 1,034, accepted 0, `byte_cap`.
- HC06 reserve: the globally lowest-rank absent-file candidate was rank 33
  (`EmployeeOrganizationMany.cs`, cost 1,817), not the target file's later full
  candidate. It arrived with `used_before=24544`, remaining 32, accepted 0,
  `byte_cap`. HC06's full candidate at rank 124 was never promoted by this
  policy.

Thus the negative result is mechanistic: rank-position insertion without
reserving/promoting budget cannot rescue a candidate that is already starved at
that rank. All output JSON packs are semantically equal to C0; see
`audit/semantic-pack-comparison.json`. Serialized file hashes differ only because
outputs were pretty-printed, so the scorer's `changed_packs` hash list must not
be read as evidence changes.

## Scores and gates

| Dataset | Metric | C0 | ARM-1 | Gate |
|---|---:|---:|---:|---|
| Development (12) | all-gold cases | 2 | 2 | no loss PASS |
| Development | exact spans | 5/25 | 5/25 | non-regression PASS |
| Development | macro precision | 0.01582275149517105 | 0.01582275149517105 | PASS |
| Development | mean full tokens | 6609.333333333333 | 6609.333333333333 | 1.000x PASS |
| Held-out (8) | all-gold cases | 5 | 5 | no loss PASS |
| Held-out | exact spans | 5/8 | 5/8 | **required increase FAIL** |
| Held-out | macro precision | 0.030493811859720114 | 0.030493811859720114 | PASS |
| Held-out | mean full tokens | 6555.25 | 6555.25 | 1.000x PASS |

Additional results:

- HC03/HC06 recovered: **none** — KEEP requirement FAIL.
- D09/D11 preserved: PASS.
- Integrity errors: zero in every C0 control, pool, output pack, and score.
- Protected payload mutations: zero across 3,706 files / 221,626,823 bytes.
- Protected metadata changes: zero.
- Repository worktrees/status/HEAD unchanged; staged files: zero.

Machine-readable gates: `GATES.json`. The lane stops after this one valid arm,
as preregistered. A true budget reservation or late-candidate promotion would
be a different policy and would require a new parent-authorized preregistration;
it is not a post-result constant/tie-break tweak. HC04 separately requires a
representation/index proposal and reindex authorization.

## Artifacts

- Root cause: `ROOT-CAUSE.md`, `ledgers/root-cause-ledger.json`.
- Historical boundary audit: `historical-v1.1/boundary-ledger.json`.
- Preregistration/correction: `PREREGISTRATION-ARM-1.md`,
  `CORRECTION-ARM-1-001.md`, `PREREGISTRATION-ARM-1.sha256{,.sha256}`.
- Code/tests: `scripts/`, `tests/test_arm1.py`.
- Valid packs/ledgers: `packs/ARM-1/`, `ledgers/ARM-1/`, `RUN-ARM-1.json`.
- Scores: `scores/development-C0.json`, `scores/heldout-v1.3-C0.json`,
  `scores/ARM-1-development.json`, `scores/ARM-1-heldout.json`, token chunks.
- Integrity/mutation: `audit/c0-control-reconstruction-corrected.json`,
  `audit/semantic-pack-comparison.json`, `audit/protected-before-arm-1.json`,
  `audit/protected-after-arm-1.json`, `audit/mutation-arm-1.json`.
- Invalid implementation receipt: `invalid-run-1/`.
- Final gates/report: `GATES.json`, `REPORT.md`, `ARTIFACTS.sha256`.

## Limitations and next action

This was an offline fixed-pool selection investigation. It did not measure
engine latency, change an index/model/default, deploy, or qualify production.
The only evidenced next action requiring owner authorization is a separately
preregistered budget-reservation/late-promotion policy for HC03/HC06; HC04 needs
a separate representation/index decision. No further arm should be run under
this preregistration.
