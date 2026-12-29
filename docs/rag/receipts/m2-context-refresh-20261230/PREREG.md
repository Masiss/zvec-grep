# M2 context refresh reuse check — preregistration

**Date:** 2026-12-30
**Baseline source:** `work/rag-intelligence` at `9ed9f05e`
**Authority:** RAG Technical Specification §§3, 6 and 9; no change to accepted acquisition or context policy.

## Question

Does the acquisition loop recompute context state for an unchanged candidate/need state, and can a request-local cache avoid that work without changing candidate selection, evidence, stop behavior, or rendered output?

## Hypothesis

A context-state result is deterministic for the same interpreted need entries and checked candidate set. Candidate insertion or role/provenance merge is the only mutation that can affect this result. A cache invalidated at that mutation boundary can reuse the previous result safely and remove duplicate recomputations between the in-dispatch check and the next loop check.

## Workload and method

Use the existing release diagnostic on the independent three-file snapshot pinned to local revision `1cf061cf`:
- Rust resident lifecycle investigation.
- Markdown release-artifact investigation.

Use three warm repetitions per case and the existing FTS-only route. The disposable index, local embedding fixture, controls, result envelope, and source hashes remain as specified in `m2-release-cost-profile-20261230/RECEIPT.md`. Measure context-state recomputation count and elapsed time separately from Core routes, EvidenceReader, final context construction, and rendering. Compare the instrumented pre-cache run to the implementation run on the same snapshot. Wall time is descriptive at this sample size.

## Correctness gate

- Add a deterministic unit test proving repeated refresh on unchanged state returns the cached stop decision and that a candidate delta invalidates it.
- Existing acquisition, context, evidence and API suites pass.
- Per-workload status, stop reason, candidate/query/evidence counts, selected passages, groups, links, gaps, and canonical output match the prior fixed snapshot behavior. Any unexplained difference blocks adoption.

## Decision rule

Keep the cache only if the correctness gate passes and measured repeated recomputations are eliminated. Report refresh calls, cache hits, recomputation time, and request latency separately. Do not claim a stable latency gain if the difference is within three-sample noise. Do not modify query dispatch, early-stop policy, budgets, Core, installed runtime, or public interfaces in this experiment.

## Known limits

The task marker grader is diagnostic rather than semantic. This check addresses repeated local computation only; it does not prove RAG utility, dispatch removability, M2 product qualification, C# transfer, or safe concurrency limits.
