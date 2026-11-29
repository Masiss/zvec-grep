# Phase 2 — direct-file/header policy on frozen Rust cases

Date: 2026-11-26/27  
Verdict: **Measurement gates PASS; NO Rust quality gain.**  
Recommendation: **Do not enable this route for Rust; keep it C#-only operationally or add an explicit scope gate in a separate change.**

## Preregistered scope

Source plan: `docs/rag/rag-implementation-plan-20261126.md`, Phase 2.

- Run the identical opt-in `ZVEC_RAG_DIRECT_FILE_HEADERS=1` policy on the frozen
  Rust development benchmark.
- Do not broaden the C# namespace heuristic or tune the policy to create a Rust
  gain.
- Keep index, model, ranker, selector and 24 KiB/64-item caps unchanged.
- Mandatory gates:
  - R10 remains 3/3;
  - no C0 all-gold loss, including R09;
  - exact and macro precision do not regress;
  - mean tokens <=1.10x C0;
  - zero integrity/source/index-payload mutation.
- Report any Rust case improvement. If none, keep the feature C#-only or reject
  it for Rust.

## Artifact and input identity

- Binary: `bundle/bin/zg`
- Binary SHA-256:
  `755123055fa50e6a171df9edc8dea1b80238fe69f141410e860fdfb00977c7cd`
- Frozen cases:
  `/home/masis/.cache/zvec-grep/fragment-coordinate-repair-20261126/final/frozen/rust-cases.json`
- Corpus: private copy at `phase2/work/rust-corpus`; no reindex.
- Model: private copy at `phase2/work/model-cache`.
- Baseline: frozen C0 packs at
  `fragment-coordinate-repair-20261126/final/packs/rust/G1K4`.
- Current source hashes: `audit/SOURCE-FILES-PHASE2.json`.
- Tracked source diff: `audit/source-final.diff`, SHA-256
  `59f8a69d51cfc6c31e8f23793f05c7ac0bddf6b75c040638fcc954a9618ee387`.

## Results

| Metric | Rust C0 | Direct-file flag on |
|---|---:|---:|
| All-gold cases | 2/12 | 2/12 |
| Exact spans, byte union | 7/30 | 7/30 |
| Macro precision | 0.0353558146 | 0.0353892137 |
| Mean tokens | 7,873.17 | 7,866.08 |
| Token ratio | 1.0000 | 0.9991 |
| Gained / lost all-gold cases | — | 0 / 0 |
| Integrity errors | 0 | 0 |

Mandatory regressions:

- R10: **3/3 exact, all-gold**.
- R09: **1/1 exact, all-gold**.
- No C0 all-gold case lost.

Only **R09** changed pack bytes. It did not gain exact coverage. The direct
route selected:

1. `clap_mangen/tests/testsuite/roff.rs` bytes `[0,1024)`;
2. `clap_complete/tests/testsuite/common.rs` bytes `[0,1024)` as a referenced
   file.

The R09 question asks about `clap_mangen` production ROFF assembly. These direct
windows are test support files, not the gold production span. The gold span
remained covered through clipped C0 remainders. R09 changed from 38 items /
24,576 bytes to 37 items / 24,285 bytes; exact stayed 1/1 and per-case precision
moved from `0.0334473` to `0.0338481`.

All other 11 Rust packs are byte-identical to C0.

## Gates

| Gate | Result |
|---|---|
| R10 remains 3/3 | PASS |
| No C0 all-gold loss | PASS |
| R09 preserved | PASS |
| Exact not regressed | PASS |
| Precision not regressed | PASS |
| Tokens <=1.10x C0 | PASS |
| Zero integrity errors | PASS |
| Zero source mutation | PASS |
| No unexpected index mutation | PASS |

`GATES.json`: `phase2_measurement_pass: true`, `rust_improvement: false`.

## Independent verification

`audit/INDEPENDENT-CHECK.json` recomputes byte-union exact coverage and precision
without the Phase 1 scorer. It independently confirms:

- exact `7 -> 7`;
- all-gold `2 -> 2`;
- precision `0.03535581462261767 -> 0.035389213683412656`;
- no gained/lost cases;
- R10 3/3 and R09 all-gold.

## Mutation and resource evidence

- No corpus source file changed.
- The only private index delta was the known read cache:
  `.zvec-grep/index/fragments_bf8b/0/embedding.index.5.proxima`.
- No unexpected index payload changed.
- The private model copy changed only its copied artifact completion marker;
  protected original inputs were not modified.
- Single-run timing over 12 cases:
  - mean wall `1.0325 s`;
  - nearest-rank p95 `1.17 s`;
  - max wall `1.17 s`;
  - mean user/sys `0.6175 / 0.4575 s`;
  - peak RSS `393,976 KiB`;
  - total case wall `12.39 s`.
- Load average before/after:
  `[1.398, 2.203, 2.708] -> [1.491, 2.196, 2.700]`.

These are single-run development measurements, not a production p95 claim.

## Decision

The policy is safe on the frozen Rust cases but provides **no Rust quality
benefit**. Its only effect is an irrelevant R09 test-file prefix with no exact
coverage gain. Per the plan, do not broaden the Rust heuristic.

Recommended operational scope: keep `ZVEC_RAG_DIRECT_FILE_HEADERS=1` disabled for
Rust and use it only for the qualified C# route. If the engine must enforce that
scope rather than relying on operator choice, add a separate explicit
language/scope gate with its own tests; do not infer one by tuning this phase.

No engine code, repo file, production binary, daemon, local index, model, or
default flag was changed in Phase 2. No commit was made.

## Exact next authorized action

Proceed to Phase 3 only with owner authorization: repair D07/D12 query context
as benchmark v3, freeze it before running C0/direct-file, and keep that work
separate from engine quality claims.
