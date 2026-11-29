# Arm P1 preregistration — potion similarity rerank

Date: 2026-11-27  
Base HEAD: `3178c8fcba40697054ed564c31a6c1be200dda3c`  
Flag: `ZVEC_RAG_POTION_RERANK=1` (default-off)  
Arm: `P1 = TES + potion rerank`

## Prior evidence

Historical potion capability audit:

- `potion-capability-20261126/checkpoint.md`: static full-rank token table;
  P1 rerank was the best supported reuse; P6 below threshold; projection,
  multi-view, late interaction and MMR were NO-GO.
- `rag-fragment-flow-status-20261126.md`: no headroom for rerank/late
  interaction was established; this arm is therefore explicitly bounded and
  must fail closed if it regresses.

Current sufficiency check: deployable lexical AUC .62/.67. Potion may improve
similarity but cannot model code relations.

## Scope

In:

- Opt-in RAG fragment-flow rerank using the already configured
  `local/potion-code-16m-v2` model and existing model cache.
- Reuse/derive a query embedding from existing vector route machinery; do not
  load a second model or change model identity.
- Embed only a bounded candidate slice (at most 64 fragments) at query time.
- Add a bounded potion cosine term to existing fragment relevance, with a
  small fixed weight, and deterministic ties.
- Preserve C0, TES and flag-off behavior; no reindex, index-format, storage,
  model, cap, daemon or production-default change.

Out:

- Late interaction, cross-encoder, multi-view, training, projection, MMR.
- Gold/case literals or benchmark-specific synonyms.
- Changes to TES trigger/target logic or context budget.

## Bounded algorithm

The child may choose the smallest maintainable implementation consistent with:

- Exact-string flag `1`.
- Only active in fragment flow with a usable model/vector route.
- At most 64 candidate fragment texts embedded per query.
- Potion term is bounded to a small fixed weight (<=0.10) and cannot by itself
  overturn an otherwise identical ordering.
- Deterministic tie-break by existing rank/id.
- Trace records the potion term if tracing is enabled.

## Gates

- Parent diff review.
- fmt, focused tests, full `zg-engine --lib` isolated `/tmp`, release build.
- Frozen v2.1: C0/TES identity; no semantic-complete regression; semantic
  coverage not lower; macro precision not lower; tokens <=1.10x; zero
  integrity/budget/surface errors and protected mutation.
- Only if v2.1 passes: frozen v3.1 index-fixed benchmark confirmation.
- Latency only if both quality gates pass; p95 <=1.10x TES, zero failures.
- Stop on primary regression; no tuning after v3.1.

Artifacts under:
`/home/masis/.cache/zvec-grep/rag-potion-rerank-20261127/`
