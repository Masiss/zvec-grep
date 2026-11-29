# Arm 4 preregistration — TES target safety gate

Base HEAD: `3178c8fcba40697054ed564c31a6c1be200dda3c`  
Flag: `ZVEC_RAG_TES_SAFETY_GATE=1` (default-off)

## Evidence

Frozen held-out-v3 targeting:

- `tier4:declaration`: 0/2 correct (`H3R10`)
- `tier2:facets`: 0/3 correct
- `tier5:filename`: 4/18 correct
- `tier5:path-stem`: 1/4 correct

Wrong targets displaced useful baseline evidence in `H3C03` and spent reserve in
`H3R10`/`H3C05`. arm2A showed that merely activating more targets can add wrong
targets without semantic gain.

## Bounded rule

When flag is on:

- Suppress `tier4:declaration` fallback targets.
- Require a `tier2:facets` candidate to add at least one facet not already in
  the baseline source/path facet set.
- Preserve all existing explicit filename, path-stem, exact-symbol and
  scope-strong routes.
- Do not change caps, eligibility beyond these target tiers, stop rules,
  pipeline, ranking, model, index or defaults.

## Tests/gates

Gold-blind focused tests for gate-off parity and tier suppression. Parent then
runs fmt, focused/full tests, release build, v2.1 quality, and v3 only if v2.1
passes. C0/TES identity; no semantic regression; coverage/precision not lower;
tokens <=1.10x; zero integrity/budget/surface errors/protected mutation.
Stop on regression; no tuning after v3.
