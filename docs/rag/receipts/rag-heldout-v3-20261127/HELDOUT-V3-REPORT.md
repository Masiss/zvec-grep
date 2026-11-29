# Held-out v3 — TES generalization qualification

**Verdict: GO** against the preregistered acceptance gates.

## Protocol

- Benchmark SHA-256: `a9442a721da392e55baef066e5ea8ece59b531f7f06d6def7f4dc6528965bd01`
- Binary: clean release from `3178c8fcba40697054ed564c31a6c1be200dda3c`, `dirty=false`.
- Binary SHA-256: `6572433457d3fc6a8c81060d3ebd1b34de06aee979ba26b8733309801bf0637f`
- Arms: C0 and TES only; all other recovery policies unset.
- Unchanged: 24 KiB/64 item cap, model, index, ranker and TES implementation.
- 32 new cases: 16 Rust, 16 C#/SQL; 17 explicit, 13 implicit, 28 multi-entity, 3 multi-source.
- Primary quality metric: union-byte delivery of frozen semantic assertions. Strict byte-exact is diagnostic.
- Two implementation/preflight failures were preserved under `invalid-preflight-1/` and `invalid-run-1/`; the valid campaign ran after fixes without changing the benchmark or policy.

## Quality

| Split | Semantic assertions C0 → TES | Semantic-complete cases | Strict all-gold | Macro precision | Mean tokens |
|---|---:|---:|---:|---:|---:|
| rust | 51/70 → **54/70** (0.7286 → **0.7714**) | 11/16 → 11/16 | 9/16 → 9/16 | 0.018138 → **0.019120** | 7987.62 → **7972.69** |
| csharp | 69/89 → **72/89** (0.7753 → **0.8090**) | 10/16 → 12/16 | 10/16 → 12/16 | 0.026870 → **0.029878** | 6853.50 → **6739.81** |

- Wins: **H3C13** and **H3C16** move from semantic-incomplete to semantic-complete and strict all-gold.
- No C0 semantic-complete case is lost.
- Rust semantic-complete cases remain 11/16, but assertion coverage improves from 51/70 to 54/70.
- Macro precision improves in both splits. Two per-case precision decreases remain: H3R01 `.0112 → .0109` and H3C03 `.0278 → .0119`.

## Latency

One warm-up plus 11 measured samples per case/arm (832 total invocations, 704 measured).

| Split | C0 p95 | TES p95 | Ratio | Failures |
|---|---:|---:|---:|---:|
| rust | 1.6245s | 1.5133s | **0.9315x** | 0 |
| csharp | 4.8380s | 4.9883s | **1.0311x** | 0 |

## Targeting and failure taxonomy

- TES selected 27 targeted fragments: 5 overlapped gold, 22 did not. **Direct targeting accuracy: 18.5%**.
- Rust targeting: 2/10 correct. C#/SQL targeting: 3/17 correct.
- Taxonomy: 21 preserved, 2 recovered, 4 no activation, 3 wrong target, 2 correct target but insufficient.

| Taxonomy | Cases |
|---|---|
| recovered | H3C13, H3C16 |
| no_activation | H3R03, H3R09, H3R16, H3C09 |
| wrong_target | H3R10, H3C03, H3C05 |
| correct_target_insufficient | H3R15, H3C11 |

## Per-case results

| Case | Split | Semantic C0→TES | Strict C0→TES | Precision C0→TES | Targets correct/total | Taxonomy |
|---|---|---:|---:|---:|---:|---|
| H3R01 | rust | 1→1 | 1→1 | 0.0112→0.0109 | 0/2 | preserved |
| H3R02 | rust | 1→1 | 0→0 | 0.0158→0.0159 | 0/2 | preserved |
| H3R03 | rust | 0→0 | 0→0 | 0.0134→0.0134 | 0/0 | no_activation |
| H3R04 | rust | 1→1 | 1→1 | 0.0067→0.0068 | 0/1 | preserved |
| H3R05 | rust | 1→1 | 1→1 | 0.0176→0.0176 | 0/0 | preserved |
| H3R06 | rust | 1→1 | 1→1 | 0.0086→0.0086 | 0/1 | preserved |
| H3R07 | rust | 1→1 | 0→0 | 0.0627→0.0627 | 0/0 | preserved |
| H3R08 | rust | 1→1 | 1→1 | 0.0138→0.0138 | 0/0 | preserved |
| H3R09 | rust | 0→0 | 0→0 | 0.0273→0.0273 | 0/0 | no_activation |
| H3R10 | rust | 0→0 | 0→0 | 0.0000→0.0000 | 0/2 | wrong_target |
| H3R11 | rust | 1→1 | 1→1 | 0.0071→0.0071 | 0/0 | preserved |
| H3R12 | rust | 1→1 | 1→1 | 0.0187→0.0187 | 1/1 | preserved |
| H3R13 | rust | 1→1 | 1→1 | 0.0533→0.0533 | 0/0 | preserved |
| H3R14 | rust | 1→1 | 1→1 | 0.0234→0.0234 | 0/0 | preserved |
| H3R15 | rust | 0→0 | 0→0 | 0.0000→0.0159 | 1/1 | correct_target_insufficient |
| H3R16 | rust | 0→0 | 0→0 | 0.0107→0.0107 | 0/0 | no_activation |
| H3C01 | csharp | 1→1 | 1→1 | 0.0214→0.0215 | 0/2 | preserved |
| H3C02 | csharp | 1→1 | 1→1 | 0.0476→0.0488 | 0/2 | preserved |
| H3C03 | csharp | 0→0 | 0→0 | 0.0278→0.0119 | 0/2 | wrong_target |
| H3C04 | csharp | 1→1 | 1→1 | 0.0279→0.0279 | 0/2 | preserved |
| H3C05 | csharp | 0→0 | 0→0 | 0.0219→0.0227 | 0/1 | wrong_target |
| H3C06 | csharp | 1→1 | 1→1 | 0.0262→0.0262 | 0/0 | preserved |
| H3C07 | csharp | 1→1 | 1→1 | 0.0080→0.0080 | 0/0 | preserved |
| H3C08 | csharp | 1→1 | 1→1 | 0.0285→0.0288 | 0/1 | preserved |
| H3C09 | csharp | 0→0 | 0→0 | 0.0117→0.0117 | 0/0 | no_activation |
| H3C10 | csharp | 1→1 | 1→1 | 0.0223→0.0225 | 0/1 | preserved |
| H3C11 | csharp | 0→0 | 0→0 | 0.0221→0.0229 | 1/1 | correct_target_insufficient |
| H3C12 | csharp | 1→1 | 1→1 | 0.0293→0.0293 | 0/1 | preserved |
| H3C13 | csharp | 0→1 | 0→1 | 0.0370→0.0527 | 1/2 | recovered |
| H3C14 | csharp | 1→1 | 1→1 | 0.0195→0.0195 | 0/1 | preserved |
| H3C15 | csharp | 1→1 | 1→1 | 0.0486→0.0486 | 0/0 | preserved |
| H3C16 | csharp | 0→1 | 0→1 | 0.0302→0.0749 | 1/1 | recovered |

## Integrity and mutation

- Zero integrity, budget and CLI/pack surface errors in 64 quality packs and 704 measured latency invocations.
- All protected benchmark/source/model/index-manifest hashes are unchanged: **1,548 files, 0 changed/added/missing**.
- Two Proxima cache files changed on read; these are operational caches, not protected inputs, and are reported separately.
- C0/TES quality and latency return codes are all zero.

## Verdict and limits

**GO** for the stated bounded generalization gates: semantic assertion coverage improves in both splits, no semantic-complete case is lost, macro precision and token/p95 limits pass, and integrity/mutation checks pass.

This is not a universal-ranking-quality claim. Direct targeting accuracy is only 18.5%, nine cases remain semantically incomplete, and two cases have lower per-case precision. No tuning, reindex, merge or deployment was performed. Any promotion remains a separate owner decision.

Artifacts: `results/RESULTS.json`, `results/LATENCY-RESULT.json`, `results/INPUT-MUTATION.json`, `ANALYSIS.json`, `validation-preflight.log`, `SEMANTIC-REVIEW.md`.
