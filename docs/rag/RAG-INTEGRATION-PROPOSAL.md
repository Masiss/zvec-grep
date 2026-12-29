# RAG public integration and dogfooding proposal

**Status: public integration is implemented and Linux runtime-verified against an isolated native SDK. This remains an internal integration checkpoint, not public deployment or product acceptance.**
On 2026-12-28 the owner approved the additive typed Rust API shape in this
proposal, stateless untrusted references with per-use reauthorization, and an
opt-in/default-off MCP tool. The resident path may repeat `Wait` temporarily;
the duplicated work remains visible in accounting. The runtime implementation
receipt is `b562d017`, the indexed direct/resident parity receipt is `5f8df2c3`,
and the same-pool discovery-only control is `ee26e7df` on `work/rag-intelligence`;
the accepted M1
checkpoint is `f0f3aa05`, and the public-surface implementation checkpoint is
`9a382ea7`. No installed runtime or active index has been changed. The
[Architecture Proposal](RAG-ARCHITECTURE-PROPOSAL.md) and
[Technical Specification](RAG-TECHNICAL-SPEC.md) remain behavior authorities.
This document records integration evidence and the M2 diagnostic plan.

## 1. Implementation review against the Technical Specification

| Contract area | Current implementation | Gap or evidence still needed |
|---|---|---|
| Shared retrieval engine | `ZvecGrep::retrieve` is the sole retrieval implementation. Direct MCP and the resident `IndexOperationProvider` delegate to it. | Engine, public Rust API, MCP and daemon runtime tests now execute on Linux with an isolated native SDK. No adapter retrieval implementation was added. |
| Request actions and references | Discover, Inspect, Follow and Verify use bounded typed requests. References are untrusted locators; every use checks the current workspace, scope and scan eligibility and revalidates the whole source and exact range. | Public API runtime coverage verifies an excluded source is `OutOfScope`; Windows replacement-race parity remains unqualified. |
| Acquisition and context | Scheduler tracks request-local entry identities, counts a shared action once per served entry and once per subject, protects a direct check, and evaluates target purpose separately from target object terms. Context-only replay grades canonical caller-visible output from one acquired pool. | Reference trust now acquires and delivers both literal witness groups; the role-only selector on the same pool delivers neither. MCP/resident multi-anchor probes still reach the 16-request cap and need independent utility grading. |
| Evidence integrity | Existing evidence reader is reused for safe opens, whole-source hash verification, exact range checks, request-local reuse/invalidation, cancellation and cumulative accounting. Public evidence behavior remains unchanged. | Unix replacement-race regression passes. Windows parity is a platform-specific qualification gate; retrieval exposure is disabled there until safe source access is qualified. |
| Result and delivery | Typed groups, links, passages, gaps, verification status, cumulative usage and one canonical renderer remain engine-owned. MCP caps a serialized `CallToolResult` at 1 MiB. | The MCP suite passes 64 tests, including adaptive checked-source host-wire delivery and stateless reference Follow round-trip. External host/model truncation and token accounting remain unmeasured. |
| Empty, failed and cancellation outcomes | `Empty` is reserved for completed zero-hit discovery. Runtime cancellation stays out of schema and is passed by MCP/resident callers; engine checks between operations and 64 KiB source-read chunks. | Engine and MCP cancellation regressions pass. A blocking OS read cannot be preempted mid-call; process-tree shutdown and Windows cancellation parity remain unqualified. |
| Source-derived query privacy | Caller-provided search text can use only currently authorized routes. Queries derived from checked source text and Inspect expansion suppress inherited remote permission. | Deterministic policy and local FTS-only runtime probes pass. No private workspace text was sent to an external service. |
| Direct/resident lifecycle | MCP retrieval is default-off and `--mcp-retrieval` opt-in. Direct and resident providers call the same engine. Resident `Wait` still repeats the engine `Wait`, as approved. | Indexed retrieval parity now passes for `Off`, `Background` and `Wait` on a disposable loopback-embedded fixture. Groups, links, passages and evidence counters match. `Background` disposition intentionally reflects resident scheduling state. |
| Resource bounds | Defaults remain 12 actions, 16 evidence requests, 8 source files, 16 MiB whole-source reads, 64 KiB intermediate text, 12 KiB retained source and 32 KiB rendered output. MCP has a 1 MiB serialized-response ceiling. | These are implementation ceilings, not qualified workload targets. Dogfood measured request counters and process RSS/I/O; concurrent host-level and token accounting remain open. |
| Generic contract and qualification | A ten-source local snapshot includes Rust plus the Technical Specification Markdown. The Markdown evidence need completes with one checked passage under the same contract. | The pilot is first-party, FTS-only and four hand-selected needs with three repetitions. It does not qualify real C#, all Markdown, semantic/vector retrieval or a broad generic family. Formal statistical qualification is deferred. |

The review found no need to reimplement Core search, extraction, source reading,
refresh or indexing. The changes are at the shared engine scheduler/context
boundary and transport authorization boundary. The runtime evidence below is
Linux-local only; it does not enable the installed runtime or alter an active
index.

### Native SDK restoration receipt

The runtime blocker came from the `zvec-rust-sys 0.8.1` bundled library selected
when `ZVEC_LIB_DIR` was unset. It lacked these eight wrapper symbols:
`zvec_doc_set_fts_group_key`, `zvec_collection_options_set_enable_wal`,
`zvec_doc_add_string_parts`, `zvec_collection_build_indexes`,
`zvec_collection_maintenance_plan`, `zvec_maint_plan_free`,
`zvec_collection_optimize_segments`, and `zvec_collection_seal`. With
`ZVEC_LIB_DIR` unset, Cargo loaded
`.tmp/cargo-target/debug/build/zvec-rust-sys-953093b5d147ede1/out/zvec-prebuilt/libzvec_c_api.so`.
No matching profile existed in `~/.cache/zvec-grep/native-v2`; the older
`dist/native/linux-x86_64` artifact also failed the current verifier. The
pinned native source is
`8f6d600db769dcabf92f7af11a8242453b7ae5bf`. Patch 0125 is a zero-context patch,
so `native/build.sh` now applies the existing patch stack with
`git apply --unidiff-zero`; patch content and ABI are unchanged.

The Linux host uses glibc 2.44. The isolated Docker build used Ubuntu 20.04,
GCC 10 and CMake 3.31.6. `objdump` shows the resulting artifact needs GLIBC only
through 2.30. The artifact at `.tmp/native-sdk/linux-x86_64` passes
`native/verify.sh` and exports every required symbol. Build profile fingerprint
`1ef7fe1c6d0c28b08acd58bf6355ccf416691ceb894f0a4a5a09619d07918ae1`, source-tree key
`a860ce2ecce3111c33bab58e6bc63b5f06aeaba8b96e4dc66a351f226528946e`, build
configuration key `314ea7db990d8b66af81129a062a834d399fae36b9b2b2662beae7d63f9c9120`,
stamped package digest `bee044025116fa445de48d9e4f4a6854e5d1f9ecd299bda2a10d599409d87448`, and
library SHA-256 `bb69f0c9febce62c898ed4a1df2418497c2d54ece08dbec9c4d13b59e5032997`.
Cargo was pointed only at this isolated SDK under `.tmp`; no installed library
was overwritten.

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

### First local diagnostic receipt

The frozen snapshot is commit `b562d017`, six files, SHA-256
`6f5cdfd61adfec9ddbd5f0b2e75d418d8246361ceb3e8351e41c345eb206127c`:
`server.rs`, MCP `request.rs`, the typed retrieval API, retrieval pipeline,
resident operations, and `RAG-TECHNICAL-SPEC.md`. It was indexed only in a
disposable `.tmp` workspace. A loopback deterministic stub for
`qwen/text-embedding-v4` built the index; measured searches were FTS-only and did
not use query embeddings. No source text left the workspace.

The Core, verified discovery-only and adaptive arms use the same generated
query and 8-hit per-query limit. Discovery-only verifies the first candidate
pool and runs the same context selector; adaptive adds source-driven candidate
pools. The discovery-only-to-adaptive delta diagnoses added acquisition, while
Core-to-discovery-only shows what verification and context selection do to the
same initial pool. Core API payloads and RAG's 32 KiB canonical-render limit are
not identical envelopes, and task labels have no independent grading, so this
is mechanism attribution rather than matched product qualification.

Each task ran three warm repetitions after the scratch index was built. Values
below are medians; `n=3` is too small for stable p95 claims.

| Need family | Core FTS p50 (ms) | Verified discovery-only p50 (ms) | Adaptive RAG p50 (ms) | Initial adaptive work | Result |
|---|---:|---:|---:|---|---|
| Rust MCP cancellation and consent | 30.8 | 42.6 | 229.9 | 11 queries, 65 candidates, 16 evidence requests, 139,063 source bytes, 5 unique sources, 7,106 retained bytes, 11,125 rendered bytes | Partial; adaptive adds checked MCP request and resident-operation witnesses over discovery-only, with resource and omission gaps. |
| Rust resident freshness | 24.1 | 35.7 | 205.3 | 11 queries, 63 candidates, 12 evidence requests, 203,729 source bytes, 5 unique sources, 7,002 retained bytes, 11,492 rendered bytes | Partial; adaptive adds checked support but still omits resident-operation evidence and reaches resource gaps. |
| Rust reference trust | 25.6 | 39.2 | 152.1 | 7 queries, 48 candidates, 16 evidence requests, 222,107 source bytes, 5 unique sources, 8,294 retained bytes, 12,366 rendered bytes | Partial; adaptive adds engine inspection/cancellation evidence to the Markdown-only discovery control, with an omitted relationship and resource gaps. |
| Markdown evidence instrument | 22.5 | 33.6 | 33.6 | 1 query, 8 candidates, 8 evidence requests, 230,318 source bytes, 6 unique sources, 1,212 retained bytes, 1,953 rendered bytes | Complete; same checked Markdown passage in discovery-only and adaptive, with no additional acquisition. |

All three Rust requests reached the 16-request ceiling or the 64 KiB
intermediate ceiling; the two largest used 64,674 and 65,424 intermediate bytes.
Those positive needs did not return every requested support set, so they do not
pass an M2 task gate under the current defaults. The Markdown task completed
without role-specific anchors or code-only types. This is evidence for a useful
generic probe, not a Markdown-family claim.

A caller-held continuation revalidated its full source and returned a `held`
reference without redelivering source text. Across the first response plus that
follow-up, cumulative source bytes read were 147,274 (MCP), 232,951 (freshness),
283,518 (reference trust), and 321,573 (Markdown). The corresponding totals
were 12/12/8/2 actions, 17/13/17/9 evidence requests and 11/11/7/1 queries.
Per-call unique-source sums were 6/6/6/7; those values can include the same
source again on continuation because every untrusted reference is revalidated.

The direct test process included indexing, 12 Core queries, 12 discovery-only
controls, 12 adaptive Discover requests and 4 continuation requests.
`/usr/bin/time` measured 3.31 s user CPU, 0.33 s system CPU, 3.86 s wall,
198,160 KiB high-water RSS, 5,165,056 filesystem input bytes and 43,597,824
filesystem output bytes. Most writes came from constructing the disposable
index. The host reported 20 online CPUs, 8,997,940 KiB available memory and no
cgroup memory or CPU cap; co-tenant headroom is not defined. Per-call RSS
boundaries were sampled, while per-call peak RSS and allocator/native peaks
remain unknown. The small RMCP wire fixture separately received 495 text bytes
in a 557-byte serialized response; it validates real transport delivery for
Inspect, not a full adaptive Discovery response through a host model.

The diagnostic supports two routine fixes: identical gap records are emitted
once per subject, and identical verified spans shared by multiple subjects are
rendered and charged once while both groups point to the same passage. It also
shows acquisition churn: the three broad Rust needs required 7–11 queries for
3–4 selected passages. M2 should target this avoidable work before raising
request ceilings. No C# conclusion, superiority claim or stable tail estimate
follows from this six-file run.

### Scheduler contract correction and matched follow-up

The final scheduler ledger uses the stable index of an interpreted need entry
for this request. A proposal has one least-served scheduling owner and records
the other entries served by the same acquisition. The original focal query
charges each entry for that subject once; a shared source-derived action charges
one turn to each served non-focal entry and one turn to the subject. Turn counts
remain opportunities, never witness credit. Direct-evidence protection compares
owner identity `(subject, entry index)`, so two targets with the same subject
and role are not collapsed. The change is private to the engine; public request
and result shapes, Core ranking and native ABI are unchanged.

Deterministic tests cover fairness between same-role entries, shared service
accounting, direct protection for a same-subject same-role target, reservation
pressure, C# helper acquisition and context witness selection. The focused
retrieval suite passes 26 tests with one ignored diagnostic; the full engine
suite passes 955 with 34 ignored.

Several policy experiments were rejected. Appending the full original question
to a source cue caused the C# helper regression to lose its checked
complementary passage, so probes keep the existing cue query. A global
two-cue-per-subject cap removed a resident-operation witness. A frequency
tie-break did not improve all three needs. Allowing every unqualified
lower-case call added noisy `tool` and `retrieve` probes and displaced useful
context. The retained policy recognizes a Rust module-qualified call such as
`consent::retrieval_search_options` as a discriminating cue and orders
qualified call paths ahead of generic call names. This is still a small
development policy supported by a four-need diagnostic, not a generic-language
qualification.

The earlier matched follow-up used a nine-source Rust/Markdown snapshot. It adds
the MCP tool registration, server handler and consent policy/continuation files
to the earlier six-source set; the previous consent task lacked its target
source. All nine files were indexed from this local checkout. The test used
FTS-only measured searches, the local embedding stub only for index creation,
three warm repetitions, and the existing request limits. Snapshot SHA-256 is
`1e3c4d44c1d885941e8ed4dcc1630b536e7ceb30b439427b1a7cc0d4dbd19bf4`. Values
are medians; the small run is diagnostic only.

| Need | Core p50 (ms) | Verified discovery-only p50 (ms) | Adaptive p50 (ms) | Adaptive work: queries / candidates / evidence requests / source bytes / intermediate bytes | Required witnesses in adaptive / discovery-only canonical body |
|---|---:|---:|---:|---|---|
| Rust MCP cancellation and consent | 25.2 | 33.8 | 118.6 | 5 / 40 / 16 / 259,803 / 55,353 | 2/2 groups / 1/2 groups; request cancellation and server consent gate are both present in the rendered response. |
| Rust resident freshness | 21.6 | 29.2 | 116.6 | 6 / 43 / 16 / 264,887 / 45,418 | 2/2 groups / 1/2 groups; API policies and resident refresh handling are both present. |
| Rust reference trust | 21.4 | 31.6 | 156.8 | 8 / 56 / 16 / 237,977 / 65,468 | 0/1 groups / 0/1 groups; neither response includes the `checked_reference` witness. |
| Markdown evidence instrument | 18.6 | 27.1 | 27.1 | 1 / 8 / 8 / 267,184 / 9,899 | 1/1 group / 1/1 group; the measured evidence instrument is present in both. |

The Rust p50 range is 116.6–156.8 ms adaptive versus 21.4–25.2 ms Core and
29.2–33.8 ms verified discovery-only. The marker probe searches the exact
canonical `render_text()` body and credits a required group only when the
whole checked passage is present at its expected path. It is a small
first-party diagnostic, not a semantic grader or independently labeled
benchmark. Two of three Rust needs have all marker groups in the adaptive body
while the equal-output control misses one group in each. The reference-trust
need still fails in both arms. Engine status remains `Partial` for all Rust
needs because unrelated link/evidence omissions remain; marker coverage
isolates the task observations and does not override that truthful status.
Markdown completes in both arms. Actual first-response canonical output ranged
from 1,952 to 12,720 bytes. A caller-held continuation revalidated its source
and returned only the held reference. Cumulative first-response plus
continuation source bytes were 286,392, 294,109, 302,637 and 358,439
respectively; cumulative evidence requests were 17, 17, 17 and 9.

Across index construction and all dogfood calls, observed process high-water
RSS was 202,072 KiB. Warm per-call RSS boundaries were 155,860–158,720 KiB
(about 152–155 MiB); the pilot did not capture per-call peak RSS or
allocator/native peaks. Warm adaptive process logical reads were about
0.40–0.87 MB per request, with zero physical read bytes in these samples.
Coarse process CPU ticks ranged from 2 to 17 user and 0 to 1 system ticks; tick
frequency was not normalized. Index construction took 1,120 ms and dominated
the observed write volume. These data describe a single-process,
low-concurrency local run and do not define safe host capacity.

Qualified call paths reduced the MCP task from 9 to 5 queries and 53 to 40
candidates, and both MCP and resident tasks met their literal witness probes
under the same evidence cap. The trace still shows generic cues such as
`Parameters`, `FnOnce`, `Some`, `is_none` and `unwrap_or`. Reference trust still
does not surface `checked_reference` at the current cap. The measured gains do
not justify raising a default: the remaining failure is target acquisition,
not insufficient envelope headroom. At this nine-source checkpoint, adaptive
MCP wire delivery, model-visible token accounting and concurrent process-tree
peaks were unmeasured; the later ten-source section records the direct MCP
wire test.

### Prior ten-source diagnostic before the context correction (superseded)

That diagnostic added `crates/zg-engine/src/api/evidence.rs` to the
nine-source snapshot so the reference-trust task covers both per-use scope and
authorization checks and the shared reader's expected whole-source digest
check. The then-current corpus snapshot SHA-256 was
`a7ce696a8e9dbadaa18c057359efda8aa73ee94b2aa9c7d6762f3a65afe00ee7`; all ten
files indexed successfully. This remains a local FTS-only diagnostic with the
embedding stub used only during disposable index construction, three warm
repetitions, and unchanged request limits. The table reports one matched run's
medians, not stable tails.

| Need | Core / discovery-only / adaptive p50 (ms) | Adaptive queries / candidates / evidence requests | Source / intermediate / retained / rendered bytes | Required groups adaptive / discovery-only |
|---|---:|---:|---:|---|
| Rust MCP cancellation and consent | 23.8 / 29.1 / 103.1 | 5 / 40 / 16 | 298,237 / 59,447 / 4,726 / 10,471 | 2/2 / 1/2 |
| Rust resident freshness | 16.6 / 25.4 / 101.9 | 6 / 43 / 16 | 308,740 / 35,592 / 6,431 / 11,483 | 2/2 / 1/2 |
| Rust reference trust | 19.4 / 26.3 / 80.2 | 4 / 32 / 16 | 281,830 / 37,127 / 6,526 / 10,583 | 0/2 / 0/2 |
| Markdown evidence instrument | 16.1 / 22.8 / 22.8 | 1 / 8 / 8 | 267,184 / 9,899 / 1,212 / 1,952 | 1/1 / 1/1 |

The two reference-trust groups are the pipeline's current scope and scan
eligibility checks and the shared reader's comparison of the fresh whole-source
digest with the expected digest. Exact FTS probes find `checked_reference` in
the pipeline and `read_inner`/digest comparison in the shared reader, but those
target passages are absent from the initial pool's useful cues and are not
selected into the adaptive body. This isolates a candidate acquisition miss;
the source text exists in the indexed corpus. The marker check still requires
the complete checked passage at its expected path in canonical first-response
text. It is a development probe, not independent semantic grading. Engine
status remains `Partial` for all three broad Rust needs; the reference-trust
task fails the positive-task utility gate.

Across the same run, first response plus continuation read 324,826 / 337,962 /
333,894 / 358,439 source bytes and made 17 / 17 / 17 / 9 evidence requests.
Process high-water RSS was 205,648 KiB including index construction and all
queries; index construction took 1,770 ms. Warm per-call RSS boundaries were
158,152–160,508 KiB. Those are process samples, not per-call peaks or an
operational concurrency envelope. Canonical first-response bodies ranged from
1,952 to 11,483 bytes. A separate RMCP client/server wire test now runs adaptive
Discovery against the same ten-source fixture three times. Every host response
contains both cancellation and consent witness groups; text bodies are 10,471
bytes and serialized `CallToolResponse` values are 10,684 bytes on all three
calls. Warm transport p50 is 129,984 µs (samples: 129,984, 141,948 and 124,571
µs). Index construction uses a loopback-only mock embedding endpoint; measured
retrieval is FTS-only. This verifies the actual direct MCP protocol boundary.
External host/model truncation, tokenization, retries, failed-call costs and
child work remain unmeasured. The earlier Inspect wire fixture also passes
(495 text bytes, 557 serialized bytes).

One low-cost policy experiment filtered the observed generic `is_empty` cue.
On the same ten-source task, acquisition instead spent its extra query on
`item_gap` and `Some`, still delivered 0/2 reference-trust groups, and went
from four to five queries. That run's reference-trust adaptive p50 moved from
76.6 to 88.8 ms while source bytes rose from 281,830 to 303,691. The small
repeat count is noisy, but it provides no utility gain; the filter was removed
and no production policy change was retained. The existing qualified-call cue
policy remains the production baseline. A second bounded trial allowed all four
already extracted candidate cues instead of two. It retained the same four
queries and 32 candidates for reference trust and delivered the same 0/2
groups; the cue sequence still began with `is_empty`. This parameter change was
also reverted. The failure is not fixed by increasing the per-candidate cue
count under the current scheduler and envelope.

### Current trace and fixed-pool context replay (2026-12-29)

The receipt separates Core initial coverage from five candidate/output stages:
checked acquired pool, context-selector input after compact-form generation and
contained-candidate merging, adaptive selection, role-only selection, and
canonical delivery. For reference trust, both literal witness groups survive
checked acquisition and selector input; adaptive selection and canonical
rendering retain both (2/2), while role-only replay on the same pool retains
neither (0/2). This localizes the former loss to selector policy rather than
discovery or evidence verification. It remains a deterministic literal-marker
receipt, not an independent semantic task grade.

The current measurement uses the ten-source corpus snapshot
`fcd0c3e951e3b9327ff55d6dda90cdc0e2aad8e694e50f460fa7da866b68773f`, FTS-only
retrieval, three warm repetitions, a debug test binary and fixed Core →
equal-anchor discovery-only → adaptive ordering. Relative to the prior `8b5a…`
snapshot, only `crates/zg-engine/src/pipelines/retrieval.rs` changed among the
indexed sources; the harness, grader and candidate trace remain outside the
corpus. Measurements across those two corpus hashes are not a paired
before/after performance comparison.

The discovery-only control runs one direct Core query per explicit caller
anchor (one original-need query when anchors are absent), then verifies hits
round-robin across anchors under the same action, evidence, source-file and
source-byte ceilings. It deduplicates exact source intervals request-locally
and performs no source-derived expansion. Pending Core hit queues are held until
all anchor queries complete, so direct-control transient queue memory was not
measured separately. P50 and counters are diagnostics only; the fixed order,
small task family and absence of an independent semantic grader prevent product
or SLA claims.

| Need | Core / equal-anchor direct / adaptive p50 (ms) | Direct → adaptive queries / evidence requests | Adaptive source / retained / rendered bytes | Literal groups direct → adaptive / stop |
|---|---:|---:|---:|---:|
| Rust MCP cancellation and consent | 26.6 / 126.0 / 565.5 | 3/10 → 7/16 | 212,672 / 4,296 / 10,037 | 2/2 → 2/2 · `EvidenceLimit` |
| Rust resident freshness | 19.0 / 96.9 / 1,283.7 | 3/13 → 11/16 | 309,346 / 9,140 / 17,695 | 1/2 → 2/2 · `EvidenceLimit` |
| Rust reference trust | 28.3 / 51.7 / 2,405.3 | 1/8 → 6/16 | 211,896 / 12,213 / 16,854 | 0/2 → 2/2 · `EvidenceLimit` |
| Markdown evidence instrument | 28.1 / 41.4 / 31.7 | 1/8 → 1/1 | 91,255 / 1,212 / 1,951 | 1/1 → 1/1 · `NoUsefulAction` |

Candidate capture records a same-pool selector replay. Adaptive / role-only
results: MCP 2/2 / 2/2 (3 / 5 passages; 4,296 / 4,453 retained; 10,037 /
11,462 rendered bytes); resident 2/2 / 2/2 (6 / 3 passages; 9,140 / 5,447
retained; 17,695 / 12,527 rendered); reference trust 2/2 / 0/2 (5 / 2
passages; 12,213 / 3,656 retained; 16,854 / 8,233 rendered); Markdown 1/1 /
1/1 (1 passage each; 1,212 retained and 1,951 rendered bytes each). Reference
trust is the cleanest acquisition comparison because both arms start with the
same single original-need query. The test-only candidate trace maps its
`EvidenceReader` and `checked_reference` source cues to the two labeled witness
groups. MCP already delivers 2/2 under direct discovery, and resident has both
direct and source-cue candidates for its second group, so those marker grades
do not isolate extra acquisition utility. These remain literal outcomes only.

### Context selector and acquisition frontier

The selector now compares an ordered profile of newly covered live NeedEntry
identities by their declared priority. A higher-priority contribution wins
before any count at a lower priority; equal profiles compare weakest-link
authority, then the retained-source/structural tie-breaks and stable order.
Directly checked unlinked material ranks above same-revision context, which
ranks above a checked-source-cue relationship. This fixes the frozen countercase
where two lower-priority support targets displaced one higher-priority
qualification. A target-aspect probe rejects a cheap object-only lexical hit.

A small exhaustive oracle is test-only. It checks contribution IDs, dependency
closure, retained and serialized costs, authority and stable ties; production
still uses the deterministic bounded selector. The selector currently uses
retained source bytes for its in-loop cost tie-break and enforces the canonical
serialized payload budget after construction. Exact marginal encoded-cost
ranking remains an implementation gap, not a reason to raise the response cap.

Early stopping now carries a separate acquisition-lead set. A checked opaque
intermediate can propose its next cue when its checked-source-cue ancestry
reaches a selected root and the corresponding entry is still open. The lead
cannot close a need or earn delivery credit. The regression covers merged
same-source A→B→C evidence and rejects orphaned or unselected roots. This keeps
opaque expansion bounded by the same action, evidence and cumulative byte
ceilings.

Source words remain acquisition cues, not proof of a qualification. The engine
does not assign the Qualification role from local lexical co-occurrence. A
selected local condition cue can close that branch while leaving an
`AmbiguousTarget` gap explaining that applicability is unresolved, but it
cannot stop before an admissible enclosing-unit read from the selected focal
candidate is offered. The branch closes after that exact extent is checked or
no such read can be proposed. An acquired cue omitted from the selected payload
does not close the branch and is reported as omitted support. Explicit anchor
entries require the checked candidate to contain the anchor terms before it can
close that entry. This prevents a same-role candidate from satisfying an
unrelated subject or target.

Source-cue searches now serve a matched live entry. A direct focal candidate
must match that entry's target/anchor; a checked descendant can continue through
its same-entry provenance even when its opaque name has no lexical overlap.
Unmatched direct cues no longer launch an exploratory query or consume an
unrelated fairness turn. A broad direct parent skips its source cues when a
nested direct hit for the same subject and revision already gives a more
specific extent. Cue relevance/frequency and selected-form analysis are
computed once per proposal/result cycle instead of being rescanned per sort
comparison and stop check.

Two policy experiments were rejected. Appending the full need/target to FTS
cue queries raised request counts and lost a reference marker; a no-progress
threshold removed the checked reference cue from the selected context. The
final policy keeps matched-entry eligibility and checked lineage without that
threshold. The test-only candidate capture records both witness groups in the
acquired and selected pools for reference trust; the fixed-pool role-only
selector misses both under the same output budget.

The marker grader checks source path plus literal markers in the complete
caller-visible passage. It is a deterministic development probe, not semantic
grading. The current dogfood process high-water is 204,184 KiB, RSS after the
measured requests is 158,936 KiB, and process physical reads are 21,700,608
bytes; the disposable index build took 1,430,469 µs. These process-wide samples
include index construction and do not establish per-request/native peaks or
concurrency capacity. Engine source-byte reads, process logical I/O and coarse
CPU ticks are separate counters in the receipt.

The current MCP host-wire run delivers one canonical text block with both
required marker groups in each of three calls: 10,037 text bytes and 28,959
serialized response bytes per call; warm p50 is 708.848 ms (samples 713.903,
699.703, 708.848 ms). The MCP suite passes 64/64, the typed public Rust API
reference-trust test passes 1/1, daemon direct/resident parity passes 2/2, and
the C#/Markdown retrieval regression passes. These are Linux-local development
checks, not runtime deployment acceptance.

See [`receipts/m1-context-stop-20261229/RECEIPT.md`](receipts/m1-context-stop-20261229/RECEIPT.md)
for exact commands and stage receipts.

### M2 envelope and acceptance criteria

Do not copy an earlier absolute MiB, latency or improvement threshold into M2.
Stage 3's warm-query figures and Stage 3.1's cycle-end PSS figures are different
Core operations and cannot set a RAG per-request budget. The first local pilot
provides measured Core/RAG medians, but three repetitions and no isolated
per-request peak-RSS sample do not establish stable latency or memory margins.
Capture matched current-ZG baselines and repeatability for every supported host
and concurrency level `c` before fixing those margins.

Use three workload partitions for M2 preparation. The current pilot is the
four Rust/Markdown tasks in this receipt. Development adds independently sourced
scope and alternative needs, negative and already-sufficient cases, opaque
multi-hop paths, continuation after source changes, and Markdown/config/log
workloads. Holdout uses different source groups and frozen wording; keep its
witness labels outside production and do not tune against it. Pair `rg` plus
source reads, current Core, equal-budget discovery-only, adaptive retrieval,
and fixed-pool selector replay on identical snapshots, permissions and output
envelopes. Grade the first caller-visible payload, including the serialized MCP
body when applicable.

Keep the current enforceable request ceilings as hard work limits: 12 actions,
16 evidence requests, 8 source files, 16 MiB whole-source reads, 64 KiB
intermediate text, 12 KiB retained text, 32 KiB canonical output and 1 MiB
serialized MCP response. The current process high-water and RSS samples are
observations for this debug fixture, not adopted product caps. Do not infer a
concurrency envelope from them. Before setting RAM, latency or token margins,
measure matched current-ZG baselines on the same host and source snapshot at the
intended concurrency, including process-tree peaks and cold/warm states.

The immediate deterministic development gate is outcome-based, without
statistical qualification: every independently specified required witness and
critical qualifier for a positive task must appear in the first caller-visible
payload (100% delivery, zero critical omissions); negative or ambiguous tasks
must report a truthful limitation with zero fabricated supported relationships.
Every request must stay within the exact counter ceilings below. The current
reference-trust marker probe is 2/2, but its grader is not independent semantic
grading and applicability remains unresolved. Keep per-family latency, host
payload and resource ratios as observations until matched baselines, independent
task grades and external host/model telemetry exist. The measured warm p50
ratios in this small debug run are task-dependent; the Technical Specification's
1.10 wall-time ratio remains a candidate only, not an adopted M2 threshold.

For the next engineering gate, keep the existing numerical request ceilings as
hard limits: 12 actions, 16 evidence requests, 8 source files, 16 MiB whole-source
reads, 64 KiB intermediate text, 12 KiB retained text, 32 KiB canonical output
and 1 MiB serialized MCP response. A positive fixed task fails if a required
verified witness or qualifier is missing from its first caller-visible response,
even when the engine returns a truthful `Partial` result. A negative task passes
only when it returns a meaningful, truthful limitation and stops without
fabricated support. An explicit resource gap is not a pass when its required
support set was still affordable within the stated ceiling.

For the later formal M2 comparison, carry the Technical Specification's two
candidate numerical gates into baseline planning, then choose one before the
held-out evaluation: (A) lower paired confidence bound on complete supported
task gain reaches 10 percentage points over both deployable controls, with
upper token and wall-time ratios no greater than 1.10; or (B) upper token ratio
no greater than 0.75, lower success difference at least −3 points, and upper
wall-time ratio no greater than 1.10. Keep the candidate family success-loss
guardrail at 3 points and ordinary-search p95 slowdown at 5% with exact
semantic parity. These are specification candidates, not adopted results or a
formal plan: the current `n=3` pilot has no independent task grading, paired
discordance estimate or observed model token usage. Freeze the workload mix,
headroom, chosen gate and sample size only after matched baseline measurement
shows that the gate is feasible and the data can detect it.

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
