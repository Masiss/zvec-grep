# Statistical re-read of the three negative arms, 2026-11-29

Recounted from the stored `arm-{off,on}/RESULTS.json` of E11, E10 and E9b (paired, same 240 cases, same
binary per arm). The question is not what the gates said, but **whether the observed differences are
distinguishable from noise** — a gate with a fixed "+5 total" threshold does not answer that.

Method: per-case paired difference in assertion hits; paired bootstrap (10,000 resamples, seed
20261129) for the mean and 95 % CI; McNemar-style transition counts on "case has any hit at all";
`σ_diff` is the per-case dispersion, and the minimum detectable effect (MDE) at 80 % power / α=0.05 is
`≈ 0.181·σ_diff` per case, i.e. `43.4·σ_diff` hits over 240 cases.

| arm | mean Δ/case | 95 % CI | cases down / up | any-hit lost / gained | σ_diff | MDE over 240 |
|---|---|---|---|---|---|---|
| E11 entity_alloc (1:1 swap) | −0.008 | **[−0.025, +0.000]** | 1 / 0 | 1 / 0 | 0.13 | ≈ 5.6 hits |
| E10 per_file_cap (+refill) | −1.008 | **[−1.233, −0.792]** | 75 / 3 | **53 / 2** | 1.71 | ≈ 74 hits |
| E9b entity_exchange (2:1) | −0.050 | **[−0.104, −0.008]** | 5 / 0 | 2 / 0 | 0.39 | ≈ 17 hits |

## What this changes

1. **E10 is unambiguously negative.** The CI excludes zero by a wide margin, 53 cases lost *any* hit while
   2 gained, and the effect (−242 hits) is 3.3× its own MDE. No statistical caveat needed.
2. **E11 is "no detectable effect", not "negative".** The CI touches zero, one case moved, σ_diff is tiny.
   The honest statement is that a byte-neutral 1:1 replacement at this dose cannot be distinguished from
   doing nothing — which is what the 93.5 % size-guard refusal already suggested mechanistically.
3. **E9b is negative but small**: CI excludes zero by a hair, 5 cases down, 2 of them losing any hit. It is
   a real but tiny regression (−12 hits, MDE 17), i.e. below the detection floor of the preregistered
   "+5 total" gate that it never reached anyway.
4. **The "+5 total" gate has an arm-dependent detection floor.** For a low-dispersion arm (σ ≈ 0.13) +5 is
   right at the MDE; for a high-dispersion arm like E10 (σ ≈ 1.71) the same gate would miss a true +74-hit
   effect. So the gate is not wrong in direction, it is **underpowered for volatile arms** and must be
   reported with its MDE.
5. **This does not rescue E10 or promote E11.** It changes the wording of two ledger rows and adds a rule.

## Ledger rule 6 (added)

Every arm reports, alongside the preregistered gate: per-case mean Δ with a paired bootstrap 95 % CI,
the down/up and any-hit transition counts, and `σ_diff` with the implied MDE over 240 cases. A result
whose |effect| is below its own MDE is reported as **"no detectable effect"**, never as "negative", and a
result whose CI includes 0 may not be cited as evidence in either direction. Power is computed from the
observed dispersion, not assumed from the literature.

## Sources for the method (not for the numbers)

Paired bootstrap and McNemar conventions are standard; the power expression used here is the paired
two-sided approximation `n ≈ (1.96+0.84)²σ²/Δ²`, i.e. `Δ ≈ 2.8σ/√n`. The literature memo
(`~/.cache/zvec-grep/e13-rag-pipelines-lit-20261129/LITERATURE.md`) independently flagged that a fixed
total-over-cases threshold is invisible for high-variance arms; this note replaces that general warning
with our measured dispersions.
