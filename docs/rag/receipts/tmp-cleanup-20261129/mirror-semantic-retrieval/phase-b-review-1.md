# Sol GPT-6.1 High — Phase B review 1

**Verdict: `REVISE_HYPOTHESIS`.** No implementation is approved by this review.

## Required hypothesis revision

- Make H3 a specific acquired-fragment → delivered-fragment test, separate from entity recall and ranking cutoff. In maintained `d9a9b1a`, `add_recall_hits` accumulates fragment/route evidence under an entity; `candidate_to_hit` orders by per-route rank, then FTS before vector, route ID and document ID; `context_item_target` (`context.rs:481`) returns only `hit.evidence.first()` and its range. This is a plausible seam, not proof that it loses useful evidence.
- H1 multi-query comparison is confounded: added routes change route RRF normalization, adaptive recall stopping, `QueryFeatures` built from joined route queries, and context-group coverage. The engine normally stops once the union reaches `max(50, 5 × limit)` or routes cease to saturate; it does not ordinarily exhaust depth 2,000. Record actual depth and compare route unions separately from final ranked delivery.
- Narrow H2 to C# `scope` exclusion from FTS/vector metadata. Scope omission is deliberate (`894b71e`, “reduce C# scope crowding”); generic parent metadata is often already represented elsewhere. Test only with a C# public regression control and keep scope restoration deferred.

## Experiment gate before implementation

- First require at least two reproducible public development cases where a useful fragment exists in acquired evidence but not in delivered `content_range`. Add a scratch-only observability seam for route, actual depth, fragment ID/range/rank, entity fusion, pre-cutoff order, and final delivered range; it must not change baseline behavior. A synthetic example alone is not prevalence evidence.
- If the seam shows no acquired-but-dropped target spans, reject H3 and pivot once to H1. For H1, isolate raw per-route candidate unions and keep `fuse` semantics fixed for the attribution comparison; then report the end-to-end existing multi-query behavior separately.
- Only after that public reproduction, propose one gold-independent fragment-selection correction (candidate: score each fragment by the existing RRF formula across supporting route ranks, then preserve the best fragment for delivery; compare against current first-fragment policy and native `rg`). Do not concatenate all evidence or touch entity ranking until evidence demands it.
- H2 is deferred unless independent public C# failures specifically implicate scope.

## Phase C protocol gates to freeze before engineering

- Ten public behavior tasks across at least two repositories is bounded exploratory validation, not broad generalization. Separate development fixtures from held-out tasks; freeze repo commits, tasks, acceptable target spans, alternate implementations, positive/negative/ambiguous controls, and adjudication before any implementation.
- Use actual delivered `excerpt_range`/`content_range`, not enclosing entity range. A one-line overlap is not sufficient evidence of useful behavior; adjudicate whether the text explains the requested behavior.
- Strong native `rg` must use a question-only strategy, same query-author opportunity as indexed search, not just path-sorted or `--max-count 1`; retain unrestricted `rg` union as a separately labelled lexical ceiling. Do not recreate the rejected capped-rg pack. If a budgeted lexical arm is used, define its interaction/read policy without an extra ranking framework and capture actual reads/output.
- Freeze ten items and 24,576 source-text bytes, duplicate accounting and oversized-item behavior. Report serialized envelope bytes separately. For H3, require no extra model calls/index bytes, warm p95 ≤1.25× baseline, absolute warm p95 ≤2 seconds/query, and peak RSS increase ≤50 MiB (confirm the appropriateness before freeze). For H1, separately set its multi-query latency/RSS allowance and absolute ceiling.
- Success should require at least two **net** task wins over both the strongest indexed single-query arm and native `rg`, gains spanning both repos, no negative-control failures, and no hidden budget violation. Compare wins/losses/ties, not only totals.
- Fresh-context separation is not an enforceable filesystem ACL. The canonical handoff confirms shared tools/filesystem and incomplete per-agent receipts. A separate custodian can keep public targets in its context and expose only queries, but if that cannot be audited, label results exploratory and do not claim `SEMANTIC_VALUE_DEMONSTRATED`.

## Provenance/build gates

- No use of old unqualified R4/private metrics as independent evidence. No raw private benchmark artifact or protected index was inspected by Sol; latest handoff text contains historical summaries and is excluded from causal support.
- Build a locked Rust baseline from pinned maintained source offline before trusting retrieval results; verify engine/binary/native-library/model identity and index generation. The previous cached binaries are not source-pinned. Existing `build.rs` may need explicit local ORT/runtime paths; if no reproducible build or index integrity can be achieved, stop at mechanism evidence.

## Exact handoff material Sol reviewed

- `/home/masis/src/zvec-grep/docs/research/indexed-semantic-qualification-handoff-20261122.md`
- `/home/masis/src/zvec-grep/docs/research/indexed-semantic-qualification-20261122.md`
- `/home/masis/src/zvec-grep/docs/research/architecture-reset-decision-20261122.md`
- `/home/masis/src/zvec-grep-r4-evidence-20261119/rust/docs/r4-next-session-handoff-20261121b.md`

Sol noted the latest R4 handoff itself contains historical task-level private summaries; those are explicitly excluded here and will not be repeated or used as causal evidence.
