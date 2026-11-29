# Preregistration — answerability reserve signal (holdout confirmation)

Frozen **before** any run on the holdout batch. Written 2026-11-28.
Authorized scope: isolated offline experiment; no engine patch, no reindex, no
model change, no production/default/schema change, no commit/merge/push/deploy.

## Question

TES satisfies 255/351 assertions on the 96 exposed cases (32 v3.1 + 64 B64);
96 are missing, 64 of them with a complete occurrence of the gold literal inside
a single existing pool fragment. The engine's fused rank is *anti-correlated*
with "this fragment proves the missed assertion" (within-case AUC 0.037; the
proving fragment sits at fused rank 31–367 while ~38–55 fragments are packed).

Hypothesis: an **answerability signal** computed over the existing pool —
IDF-weighted *set coverage* of the question's aspects, plus a declaration
relation and a file anchor — selects proving fragments far better than route or
fused rank, and used as a bounded additive reserve it raises assertion coverage
without a material loss.

## Frozen signal and policy (`work/policy.py`, SHA recorded below)

For each pool fragment (query-derived only; no case id, gold literal, or
benchmark-specific branch):

```
probes = file stems + identifier tokens + content words of the question (stopwords removed)
idf(w) = ln((N+1)/(df(w)+0.5)) over the whole corpus source tree (N = source files)
cov    = Σ idf(p) for distinct probes present / Σ idf(p) over all probes
decl   = #question identifiers with a declaration occurrence in the fragment
         (fn/struct/enum/trait/type/const/static/mod/class/interface/record/
          impl NAME, impl ... for NAME, type-prefixed NAME( )
mention= #question identifiers present anywhere
file   = 1 iff the fragment file stem is named in the question
value  = cov + 1.50·min(decl,1) + 0.50·min(mention,3) + 0.75·file
```

Selection: drop fragments already fully covered by A0, drop `cov < 0.15`, sort by
`value` desc (ties: pool order), accept while `≤3` fragments and `≤4096`
incremental bytes. Accepted fragments are offered **ahead of** the A0 items; the
audited replay (`rag-fusion-replay-20261128/replay.py`) clips overlap against
later items and enforces the unchanged caps 24,576 delivered bytes / 64 items.

Diagnostics frozen with the primary: `cov`-only and `cov+decl`/`cov+file`
variants are reported as sensitivity, not as candidates for promotion.

## Holdout batch (`benchmark-holdout.json`, SHA recorded below)

48 cases (24 Rust, 24 C#), 192 assertions, 24 distinct files per split, generated
before any run by `work/make_holdout.py`:

- file order = ascending SHA-256 of the relative path; test/bench/example paths
  excluded; no function body overlapping any span used by an earlier frozen
  benchmark under `~/.cache/zvec-grep`;
- 8 locator / 8 symbol-only / 8 behavioural questions per split, templates fixed
  in the generator;
- gold assertions are the first four distinct literal code lines of the frozen
  function body, captured at generation time.

Corpora: the already-indexed `h3r10-index-fix-20261127/corpus-v2` (Rust) and
`rag-phase5-heldout-eval-20261127/work/csharp-corpus` (C#). Binary: frozen TES
bundle `rag-engine-port-20261127/bundle-tes-clean/bin/zg`
(`6572433457d3…`, commit `3178c8f`), flags `--hybrid … --fuse --limit 50
--trace --mode direct --refresh off`, `ZVEC_RAG_TARGETED_EVIDENCE=1`, isolated
`HOME`/`TMPDIR`/`ZVEC_GREP_HOME`.

## Gates (all evaluated on the holdout only; exposed-cohort numbers are design data)

- **Opportunity floor:** at least 10 missed assertions with a complete occurrence
  in a single pool fragment; otherwise the batch is reported inconclusive.
- **G1 primary:** net assertion change `hits − hits0 > 0`.
- **G2 safety:** `lost ≤ gained/3`; `sufficient ≥ sufficient0` (cases with all
  assertions covered).
- **G3 per split:** net change `≥ 0` for Rust and for C#.
- **G4 integrity:** zero pack integrity errors, delivered union bytes ≤24,576,
  items ≤64, no source/index/benchmark/model mutation.
- **G5 cost:** signal computation ≤10 % of measured per-case wall time (Python
  implementation used as a conservative upper bound; the engine-side port is
  **not** implemented or measured here).

Diagnostic to report, not gated: within-case AUC of `value` vs fused rank for
"proves a missed assertion", recovery by question tag, reserve bytes admitted,
and the count of reserves that add no missing assertion.

## Stop rules

- No parameter, template, case or corpus change after this file is written.
- If G1 fails, the arm is NO-GO and is not retuned on the holdout.
- If G2 fails, report the loss cases and their displaced A0 items; do not widen
  the reserve budget to compensate.
- Any integrity error or mutation stops the run.

Abort conditions: disk available <2 GiB; any single case >120 s; index/model or
corpus hash change detected by the runner's snapshot.
