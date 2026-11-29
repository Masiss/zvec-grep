# Sol GPT-6.1 High — Phase B review 2 (final design gate)

**Verdict: `APPROVE_EXPERIMENT`.** Approval is limited to a bounded public scratch experiment; it is not approval to change maintained behavior or claim an improvement.

## Authorized experiment

1. Build the pinned maintained baseline in an isolated experimental worktree using offline dependencies and explicit native-runtime identities. Create fresh public scratch indexes only.
2. Add a scratch-only observability seam recording actual recall rounds/depths, route/fragment IDs and ranks, entity fusion/ranking, ordered evidence fragments and delivered ranges. First verify the seam does not change baseline output.
3. Require **two reproducible public development cases** where a useful source fragment exists in acquired evidence but is absent from delivered content. Synthetic fixtures alone do not pass this prevalence gate.
4. Only after that reproduction, test one experimental correction: select the already-acquired fragment with greatest per-fragment RRF support. Keep acquisition, query routes, entity order/scores, chunks, model and source-range mapping unchanged.
5. Freeze correction as `fragment_score = Σ 1 / (60 + route_rank)`, counting each distinct supporting route once with its best rank; adaptive rounds do not multiply support; preserve current order for exact ties. Do not concatenate fragments, acquire additional source, add route weights, or change entity ranking.

## Required Phase C gates before source edits

- Freeze ten public behavior tasks across at least two repositories, with development cases separate; freeze source commits, eligible paths/languages, questions, acceptable targets/alternate implementations, positive/negative/ambiguous controls and adjudication before implementation.
- Gold custody: question-only querying and separate gold verification; immutable manifests. Fresh context alone is not file isolation. If independent custody/receipt auditing cannot be established, report exploratory and do not claim `SEMANTIC_VALUE_DEMONSTRATED`.
- Score target fragment acquisition, fragment selection, and useful delivered source separately. Grade `content_range`/`excerpt_range` and actual text, not enclosing entity range. Incidental line overlap is not a win.
- Freeze 10 items and 24,576 UTF-8 source-text bytes, duplicate and oversized-item behavior, and serialized envelope bytes separately.
- Strong native `rg`: question-only strategy, explicit term/case/identifier/reformulation/context-read policy, all relevant matches, actual discovery output and reads; no path-sorted/first-hit-only baseline and no new capped-rg packing framework. Unrestricted `rg` is a separately labelled acquisition diagnostic, not a complete semantic ceiling.
- Success: at least two **net useful-source task wins** over both current indexed delivery and preregistered native-`rg` workflow, gains in both repositories, no negative-control failure or budget violation. Report losses and ties.
- Resource gates: H3 warm p95 ≤1.25× current baseline and absolute warm p95 ≤2 seconds/query, peak RSS increase ≤50 MiB, zero added model calls and zero index growth. Confirm ceilings using source-independent smoke calibration before task-quality runs; define repeats, paired order, process lifetime and cold conditions before freeze. Do not relax after results.
- Provenance: source/diff, lockfile, build settings, binary/native-library hashes, model/tokenizer identity, scratch generation and eligible-source inventory. Verify range readback and ownership; reconcile indexed-file inventory. If reproducible build/index qualification fails, stop at mechanism evidence; do not substitute cached binaries or repair protected indexes.

## Stop/pivot

If two public acquired-but-dropped development cases cannot be reproduced, stop H3 and pivot once to H1 using the existing multi-query interface. If the correction fails frozen evaluation, discard it; no tuning weights/ties. H1 must prove useful target-fragment acquisition, not merely a larger union; control route unions separately from ranking/query-feature/context effects. H2 remains deferred: C# scope omission deliberately addresses crowding and needs separate public evidence.

Sol explicitly warns the prior R4 handoff embeds private historical task summaries; none of those are causal evidence here. No raw private artifact, protected index, source, question or gold was inspected by Sol.
