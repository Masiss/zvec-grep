# RAG public integration and dogfooding proposal

**Status: interface decisions approved; implementation and dogfood preparation in progress.**
On 2026-12-28 the owner approved the additive typed Rust API shape in this
proposal, stateless untrusted references with per-use reauthorization, and an
opt-in/default-off MCP tool. The resident path may repeat `Wait` temporarily;
the duplicated work must remain visible in accounting. No installed runtime has
been changed. The M1 checkpoint is `f0f3aa05`; the current public integration
checkpoint is `9a382ea7` on `work/rag-intelligence`. This proposal does not
replace the accepted
[Architecture Proposal](RAG-ARCHITECTURE-PROPOSAL.md) or
[Technical Specification](RAG-TECHNICAL-SPEC.md). Those remain the behavior
authorities. This document records the surface decisions and the tests needed to
make that behavior usable through Rust and MCP.

## 1. Implementation review against the Technical Specification

| Contract area | Current implementation | Gap or evidence still needed |
|---|---|---|
| Shared retrieval engine | `ZvecGrep::retrieve` is a public typed method backed by the existing retrieval pipeline. Direct MCP and the resident `IndexOperationProvider` delegate to that method; adapters do not retrieve or select evidence. | Compile-only integration passes. Runtime parity fixtures are present but cannot yet run because the local native library is missing eight symbols used by the Rust wrappers. |
| Request actions and references | Discover, Inspect, Follow and Verify are public typed actions with bounded validation. Serialized references are untrusted locators. Each use checks the requested workspace, current scope and scan eligibility, then the shared evidence reader verifies the whole source and exact range. | Runtime tests for source exclusion, stale references and resident parity are compile-checked only. Non-UTF-8 reference paths fail closed as unsupported. |
| Acquisition and context | Adaptive acquisition, selected-origin links, request-local source reuse, caller-held continuation, marginal context selection and explicit gaps are present. Direct focal witnesses are reserved during selection; deterministic cases cover C#, Markdown, controls and no-benefit stopping. | The scheduler currently rotates across subjects and uses a fixed gain/cost heuristic. It does not implement the full §4 per-entry turn ledger, componentwise reservations, follow-on fit check or direct-check protection veto. Existing fixtures prove basic rotation/stop behavior, not those full scheduling invariants. M1 receipts are deterministic development evidence, not independent real-workload or broad-family evidence. |
| Evidence integrity | Whole-source hashes, range checks, request-local reuse/invalidation and safe opens are shared with the existing evidence implementation. All reference actions pass through current authorization and source revalidation. The private reader checks cancellation between bounded 64 KiB reads and charges bytes already consumed. | Windows replacement-race parity is not established. Runtime cancellation tests remain blocked by the native link issue. |
| Result and delivery | The engine provides typed groups, links, passages, gaps, verification states, cumulative usage (including reference reauthorization attempts) and one canonical renderer. MCP returns that renderer as one text body and rejects a serialized `CallToolResult` above 1 MiB rather than clipping it. | The test verifies the adapter conversion and byte guard, not the complete host-delivered envelope. Tokenized delivery, retries, failed-call cost and child work are not measured. CPU, RAM and physical I/O remain unknown until local dogfood. |
| Empty and failed outcomes | The result type distinguishes `Empty` from `Failed`. | `Empty` was unreachable because an observed zero-hit discovery was turned into a `MissingEvidence` gap. The private result builder now reserves `Empty` for a completed zero-hit search and keeps failed/unchecked outcomes distinct; a deterministic regression test covers both. |
| Cancellation and deadline | Runtime-only cancellation stays out of JSON/schema. MCP supplies the request token; the resident provider supplies its shutdown token. The engine checks between actions, Core calls and 64 KiB evidence-read chunks. | A blocking OS read itself cannot be preempted mid-call. Verify request cancellation and daemon shutdown at runtime after the local native link is repaired. |
| Source-derived query privacy | The original caller need may use the request's explicitly permitted remote route. Acquisition probes derived from checked source text and Inspect expansion now suppress that remote permission. | The policy test is compile-checked, not runtime-executed. Any future remote use of source-derived terms needs a separate explicit request-scoped consent rule; it must not inherit authorization implicitly. |
| Direct/resident lifecycle | `IndexOperationProvider` has a default-unsupported retrieval method; direct and resident implementations call the engine. Retrieval exposure is default-off and can be enabled with `--mcp-retrieval`. Resident `Wait` performs its barrier then repeats the engine's normal `Wait`, as approved. | Verify exact direct/resident behavior at runtime. Do not add a second retrieval implementation or a client-set refresh-completed flag. |
| Resource envelope | Caller limits are bounded by engine service ceilings. Current request defaults include 12 actions, 16 evidence requests, 8 source files, 16 MiB source reads, 64 KiB intermediate text, 12 KiB retained source and 32 KiB engine-rendered output. MCP caps the serialized `CallToolResult` at 1 MiB. | These are implementation bounds, not qualified workload targets. CPU, peak/retained RAM, physical I/O, host-visible tokens, aggregate concurrency and failed-call cost still need local measurements. |
| Generic contract and qualification | Markdown is an early same-contract probe. M1's accepted gate demonstrates utility over helper lookup under deterministic fixtures. | No dogfood on immutable real-workspace snapshots and no public-surface compatibility qualification have been run. Formal statistical qualification remains deferred. |

The review found no need to reimplement Core search, extraction, source reading,
refresh, or indexing. The public API, opt-in transport route, authorization
boundary and direct/resident call paths are implemented. `cargo check` covers
their production and test targets. Runtime verification remains blocked by the
local native link issue described in the roadmap. Remaining engineering gaps
include the full fairness/direct-protection scheduler, Windows replacement-race
parity, host-delivered payload receipts, and independent real-workload evidence.

## 2. Typed Rust API proposal

Keep one additive async operation on `ZvecGrep`:

```rust
pub async fn retrieve(
    &self,
    request: RetrievalRequest,
) -> EngineResult<RetrievalResult>;
```

Use one tagged `RetrievalAction` with `Discover`, `Inspect`, `Follow`, and
`Verify`. `Follow` takes a reference and an optional refined need. The request
contains an explicit workspace root, a scope that reuses `QueryFilter` semantics,
permitted Core routes, refresh policy, lower caller limits, and an optional
bounded list of references whose exact text the caller declares it still holds.
Add a runtime-only cancellation token alongside these fields, following
`ContextOptions.signal`; skip it during serialization and never accept it as an
MCP input value.
Do not put policy counters, authorization grants, refresh-completed facts, trace
paths, or adapter state in a serialized request.

Keep the existing result semantics as public typed values: status/stop reason,
effective scope and observations, ordered passages, groups, directed evidence
links, per-reference verification statuses, gaps, and cumulative usage. Preserve
the current existing `ContextOptions`, `ContextResult`, public evidence API, and
their exhaustive enums. RAG results are additive; they do not reinterpret
`ContextOptions.limit` or change legacy output.

Caller limits can lower service ceilings, never raise them. Freeze public
defaults only after host and workload measurements. Reject a request whose
requested strict physical guarantee cannot be enforced. Keep unsupported
measurements unknown rather than reporting zero.

### Reference trust and authorization

Recommend a versioned typed reference that serializes as a self-contained
workspace/source/revision/interval locator. Treat every decoded reference as an
untrusted request to read again, not as a capability or proof that ZG issued,
authorized, or delivered it. On each use, independently resolve the current
workspace, reapply file eligibility and effective filters, check source identity,
revalidate the full source and exact range, and derive any wider extent from
trusted source metadata. A reference cannot widen current authorization. Do not
resolve by rank or an implicit prior result.

If a host requires “only references issued by this server” semantics, keep that
mapping in the host and pass only a validated mapping result into the shared
engine path; otherwise refuse that mode. The engine must not rely on an
untrusted serialized `issued` or `authorized` flag. A caller-held reference still
gets current source and scope revalidation before its text is suppressed.

Approved on 2026-12-28: references are stateless, untrusted locators. Every use
reapplies workspace and current scope authorization, current file eligibility,
whole-source verification and exact-range validation. No issued-reference
capability or host-side remembered-handle requirement is added.

### Cancellation, limits and failures

Use the existing runtime-only cancellation pattern (`ContextOptions.signal`):
the direct caller may cancel by dropping the future; MCP/daemon passes its
request-scoped token. The private RAG request now carries this runtime value and
checks it at action boundaries and after awaited Core stages. Complete the
adapter propagation and make long evidence reads check between bounded chunks,
without changing public evidence result types. Keep cancellation outside
serialized MCP input. No request may outlive its host request or daemon shutdown.
Deadlines remain cooperative and are checked at the same safe points.

Treat invalid input, denied root/scope, unavailable required route, incompatible
index, cancellation, deadline and a result that cannot fit its agreed envelope
as typed request failures using existing `EngineError` categories. For valid
requests, represent stale/missing/out-of-scope references, unsupported
coordinates, optional route loss, ambiguity and exhausted lower limits as typed
per-item verification states or explicit gaps. Never turn an operational
failure into an empty success or silently tail-clip a result.

The request ledger stays in the engine and is cumulative across all actions.
Count reference reauthorization attempts, failed search and source attempts,
source bytes including whole-file verification, retained unique material and
canonical rendered bytes. Adapter/harness telemetry adds
serialized bytes, host-visible text/tokens, retries, child calls and wall time
through continuation. CPU, peak/retained RAM and physical I/O are measured by the
local qualification harness, not inferred from result fields.

## 3. MCP and direct/resident integration

Add one opt-in MCP tool, provisionally `zvec_grep_retrieve`, with a versioned
schema for the same four actions. It only validates/decodes the request, applies
existing authorization/consent and runtime controls, calls the engine operation,
and renders the canonical result. It must not search, read evidence, expand
candidates, verify references, rerank, or select context itself.

Default-off exposure is important for existing clients. Current Agent and Full
tool lists stay unchanged unless the host is explicitly configured with
`--mcp-retrieval`. A requested capability that the host cannot serve returns an
explicit unsupported error. Exact tool-list and canonical-body fixtures are
present; their runtime execution remains pending the native link fix.

The engine operation remains the only retrieval implementation. Add a
default-unsupported retrieval entry to `IndexOperationProvider` so existing
implementers remain source-compatible. The direct provider calls
`ZvecGrep::retrieve`; the resident provider wraps that same call with current
workspace activity, request admission, refresh handling, shutdown and
cancellation. It must not reproduce acquisition or context policy.

For resident `Wait`, never let a client assert that a refresh barrier completed.
Per the 2026-12-28 approval, the resident provider waits at its existing barrier
and then lets the engine perform its normal `Wait` path again, accounting for
the repeated work as required by Technical Spec §6. No public “already
refreshed” boolean is added. Revisit an opaque trusted handoff only if measured
duplicate work is material.

The canonical engine renderer owns source selection and order. MCP encodes one
visible result with relative paths, actual covered lines, source boundaries,
link authority/disposition, gaps, limits and copyable references. Count the
complete serialized envelope, including escaping and structured fields. If it
cannot fit, return a bounded error; do not clip after the engine. Verify both the
decoded content and the exact payload delivered by the MCP host.

Compatibility gates before exposure:

- Existing Rust API signatures, serialized result formats, CLI output, daemon
  framing, tool instructions and default tool lists stay unchanged.
- Existing implementers of public adapter traits compile with the default
  unsupported method.
- Unsupported request/reference versions fail closed with the existing typed
  error surface.
- No new runtime dependency package, persistent session, model default or
  implicit index setup is introduced. The resident parity fixture uses the
  already-present `hex` and `sha2` crates as dev-only dependencies.
- No public capability is enabled in the installed runtime as part of this
  branch work.

## 4. Dogfooding and M2 evidence plan

### Workload preparation

Use immutable, local snapshots of real code and Markdown workspaces. Start with
the ZG repository's Rust source and Markdown specifications. This checkout has
only synthetic C# cases under `benchmarks/rag-impact/cases/synthetic/`; they can
remain mechanism regressions but do not count as real C# dogfood. A C# M2 claim
needs an authorized local product snapshot. Do not restart the earlier HRM2
research campaign. Add an unfamiliar code repository only when it is already
available locally and authorized for use. Do not send workspace content to an
external service. Run each case against a disposable index/source copy under the
worktree `.tmp`, never the user's active index. Fix each task's source commit and
hash before scoring.

Select realistic information needs from these families:

| Family | Required evidence shape |
|---|---|
| Control/data flow | Focal implementation plus a checked caller/helper or downstream effect in another unit. |
| Qualification | Focal behavior plus the applicable condition, guard, exception or configuration constraint. |
| Definition/scope | Same-name alternatives or declarations separated by module/type/configuration scope. |
| Comparison | Both requested sides, their distinguishing evidence and any missing side made explicit. |
| Negative/opaque | No helper or convenient symbol name; expansion should stop if no affordable useful witness exists. |
| Continuation | Follow or inspect a chosen witness, then edit/remove/change its source and verify that stale content loses its credit. |
| Generic Markdown | Heading/section and cross-section qualification or reference using the same source identity, omission and continuation contracts. |

For each task, freeze the original need, scope, required witness sets, valid
alternative support, critical qualifiers, ambiguous relationships, forbidden
claims and expected stopping condition outside production code. Include losses,
no-benefit tasks and tasks where the current Core result is already sufficient.

An initial real-repository set can exercise refresh/admission across
`crates/zg-engine/src/pipelines/indexed_search/service.rs` and
`crates/zg-daemon/src/workspace_runtime/operations.rs`; MCP cancellation across
`crates/zg-transport-mcp/src/request.rs`, `server.rs` and
`crates/zg-engine/src/api/context/options.rs`; and source permission across
`api/context/options.rs`, the indexed search service and resident operations.
These are integration dogfood tasks over actual Rust/Markdown source, not C#
domain qualification. Keep task wording natural and let independent graders
identify the required witnesses from the pinned source.

### Matched comparisons

Compare the same task, snapshot, route availability, authorization, and maximum
result envelope across:

1. Native `rg` plus source reads.
2. Native tools plus current Core context/search.
3. The same Core discovery with verified evidence and rank-order context
   selection.
4. Full adaptive acquisition and context selection.

Use 3 vs 4 with identical frozen candidate pools to measure context-selection
contribution. Use current Core vs discovery-only vs adaptive with the same
selector and equal work ceilings to measure acquisition contribution. Preserve
the current interface as a visible control; do not normalize its payload away.
Include a verified-read-only continuation control to isolate engine initiative.
Record task success and follow-up effort through the last action, including
native fallbacks, failed calls, retries and duplicate delivery.

The first dogfood pass is diagnostic and family-visible, not a statistical
qualification. Independent graders reconstruct source witnesses from the fixed
snapshot and score only material visible to the caller. Keep task labels and
expected answers out of production code and request-time decisions.

### Measurements

Record exact commit/artifact, toolchain, host, source snapshot/hash, index/model
identity and route, concurrency, cache state, task, policy limits and control.
For each request and full investigation collect:

- complete valid witness sets, missing qualifiers, unsupported links,
  consequential omissions, false claims, stale-reference handling and gaps;
- search groups/actions/hits, verification attempts, unique source files,
  whole-source bytes read, repeated bytes, retained unique bytes, rendered
  bytes, serialized bytes, and bytes/tokens actually visible to the caller;
- elapsed time per call and through the last follow-up, p50/p95 by task family,
  CPU time, process-tree peak/retained RSS/PSS, allocator/native peaks where
  available, physical I/O, throughput and unrelated-search latency;
- work abandoned or repeated, native fallback, number of sequential caller
  turns, and whether the delivered context was actually used.

Sample memory during calls and at request boundaries. Keep engine counters,
adapter serialization and host-visible measurements separate. If a dimension
cannot be observed, mark it unknown. Run cold and warm cases and intended
concurrency on the same fixed workload. A small run is useful for finding
mechanism and integration failures; it does not establish stable tails or
competitive superiority.

### M2 envelope and acceptance criteria

Do not copy an earlier absolute MiB, latency or improvement threshold into M2.
Stage 3's warm-query figures and Stage 3.1's cycle-end PSS figures are different
Core operations and cannot set a RAG per-request budget. First capture a matched
current-ZG baseline and measurement repeatability for each supported host and
concurrency level `c`.

Let `H(c)` be memory available to the service after system/co-tenant headroom and
`U(c)` a conservative matched current-ZG peak at that load. The candidate's
absolute peak must remain below `H(c)`; incremental headroom is at most
`max(0, H(c) - U(c))` and may be smaller if the smallest useful RAG working set
needs less. Set operational limits from the measured cost of useful witness sets
and the measured tail/variance, not from a single-query delta or an equal split
across concurrency. If no safe headroom remains, qualify reduced concurrency or
scope without weakening evidence integrity.

M2 engineering acceptance should require all of these gates:

1. **Integrity:** no unauthorized disclosure, false verification, fabricated
   supported relationship, silent critical omission, exceeded hard bound or
   existing-search compatibility regression in the exercised surface.
2. **Information utility:** on real non-helper needs, full RAG repeatedly adds
   complete useful witness sets or removes consequential omissions against the
   matched Core and discovery-only controls. Report each workload family and all
   material losses. Acquisition and selection contributions are separately
   attributable.
3. **Delivered context:** score the exact caller-visible payload, including
   transport encoding and any host/model truncation. Do not credit hidden source,
   reference-only evidence or text supplied only in a later action for the
   first-response result.
4. **Investigation cost:** compare successful completion, elapsed effort,
   cumulative engine and adapter work, retries and caller turns through the last
   action. A gain in one dimension cannot mask an unreported material regression
   in another.
5. **Resource fit:** CPU, RAM, I/O and latency stay within the measured host
   envelope at the tested concurrency, cold/warm state and refresh/cancellation
   cases. Set numerical materiality margins after the paired baseline's
   repeatability is known and before evaluating held-out dogfood tasks.
6. **Generic contract:** Markdown passes the same evidence, selection, omission
   and continuation assertions without code-specific types or fabricated
   coordinates.

The pilot can support an engineering milestone or a narrowed supported scope.
It cannot support a superiority claim. If the pilot passes, freeze workload,
resource envelope, controls, numerical margins and statistical method before a
separate formal qualification. If it fails, diagnose the first lost witness or
avoidable cost and make the smallest policy change with measurable expected
benefit.

## 5. Decisions and remaining owner gates

Approved on 2026-12-28:

1. The additive typed Rust API shape in §2.
2. Stateless untrusted references with per-use authorization and source
   revalidation.
3. Default-off MCP exposure; the resident path may repeat `Wait` temporarily.

Still open for later review:

1. Deployment profile and resource envelope, after matched local measurements.
2. Numerical criteria and methodology if formal qualification is proposed.

No statistical gate is required for engineering preparation. These open gates do
not authorize an installed-runtime change, active-index mutation, merge or push.
