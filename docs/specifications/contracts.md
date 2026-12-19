# Cross-Subsystem Contracts

Status: normative supporting specification under [`ARCHITECTURE.md`](../../ARCHITECTURE.md) and [`ENGINEERING.md`](../../ENGINEERING.md).

This file lists contracts that cross subsystem boundaries. Subsystem specs may refine them but must not contradict them.

## 1. Engine public API

- `ZvecGrep` is the sole public orchestration boundary for indexing, retrieval, context/RAG, status/config/authorization operations. Public methods are typed and return typed results or `EngineError`.
- Public modules export only types/functions required by external crates (`zg-cli`, `zg-daemon`, `zg-daemon-protocol`, `zg-transport-mcp`, supported embedders). Internal modules remain `pub(crate)`.
- Request/result types own documented defaults, optional fields, and serialization behavior. Unknown request fields are rejected where schema validation expects strict input; additive compatible fields follow protocol/schema policy.
- No generic `Core`/command bus/operation envelope/executor layer between in-process callers and engine services. Add a method/service in the owning engine module instead.
- Authorization preflight/workspace grant management is a deliberate engine helper surface usable before `ZvecGrep` construction because CLI/daemon/MCP must inspect/grant/revoke consent before opening storage/models/network. Other operations go through typed engine methods.

## 2. Error and result contract

- Callers must be able to distinguish at least: invalid input/argument; unsupported format/version/config; workspace/state missing or stale; authorization/consent required or denied; model/artifact/runtime unavailable; busy/locked/conflict; resource/capability limit; cancellation; I/O/native failure.
- Boundary layers preserve actionable classification and cause; they may add presentation/exit/tool-error form but must not collapse all failures into generic messages.
- Successful partial operations report per-item failures/gaps/truncation in the result rather than pretending full success. Total failure returns an error without misleading partial side effects.
- Error/log text must be actionable and redact secrets/sensitive request data by default.

## 3. Cancellation and resource lifetime

- Cancellation tokens flow from transport/daemon jobs through engine orchestration into long-running scans/extraction/model/index loops; cooperative checks occur at bounded intervals.
- Dropping/cancelling an operation releases locks/leases, reader snapshots, model leases, streaming bodies, temp files, and child resources according to owner. No background task outlives its owner without explicit daemon residency policy.
- Resource ownership is explicit: index writer lease (per workspace), read snapshots (per query), model runtime leases (manager-owned), daemon runtime/job entries (registry/scheduler-owned), native handles (wrapper-owned).
- Shutdown is bounded and ordered: stop intake → cancel/drain work → flush/release → exit; forced abort is last-resort and reported.

## 4. Persistence contracts

- Workspace state lives under `.zvec-grep`; user-level state/cache/config lives under user locations. Moving a workspace requires moving both.
- Persisted index/manifest/sidecar/auth/config/cache formats carry version/identity sufficient for validation. Writes use temp+atomic rename/lock protocols where partial writes could corrupt readable state.
- Publication order: complete staged data flush → manifest/generation switch → reader visibility. Previous published generation stays readable until replacement is complete.
- Sidecar/auxiliary state is reconciled to published generation; inconsistencies trigger documented recovery/rebuild, never guessed metadata that changes ranking/semantics.
- Secrets are not persisted in workspace index/query/server command records; authorization grant metadata is separated from index content and written under restrictive permissions.

## 5. Daemon protocol and transport compatibility

- `zg-daemon-protocol` owns framing, request/reply/event envelopes, error reply shape, and version/feature negotiation. Protocol versions remain backward-compatible within supported policy or reject with an explicit upgrade/error path.
- MCP tool names/input schemas/output fields/error/progress/elicitation semantics are contract; tool schemas are owned in `zg-transport-mcp`.
- Daemon endpoints bind to loopback; origin/authentication/request-size/timeout validation happens before engine work. CLI/MCP clients do not bypass daemon protections.
- Protocol/wire addition must not duplicate ranking/index/config semantics; it carries typed engine intent and results (or references/stream chunks thereof).

## 6. Workspace/configuration/authorization contracts

- Workspace discovery is nearest ancestor with workspace state; explicit root wins. Config precedence and env overrides are deterministic and same across surfaces.
- Effective scan rules and model/embedding configuration are resolved once per operation and validated for compatibility with persisted index state.
- Remote-capable model/embedding operations require explicit authorization decision (local config/consent/credentials + grant state) before network call. Revocation applies to new work; no surface can override denial.
- Provider credentials are sourced from documented env/config/credential mechanisms, never embedded in model reference URLs or logs.

## 7. Index format and embedding identity

- Index format/version, metadata schema, sidecar schema, and embedding configuration are part of the persisted contract. Unsupported versions/formats fail with actionable error or documented rebuild/migration; never silently read with changed semantics.
- Vector storage uses the project's compact FP16 representation on disk with conversion rules retained from baseline behavior. Embedding dimension/metric/model identity must match index requirements.
- Ranking/fusion/embedding defaults are engine-owned and shared by all surfaces; changes require explicit product/architecture approval and regression evidence.

## 8. Compatibility with legacy/upstream evidence

- Retired TypeScript implementation/fixtures under docs/archive are historical comparison evidence; not runtime dependencies or product behavior authority.
- Upstream `zvec-grep` documentation describes its own upstream product; current ZVEC-GREP behavior is defined by these specs and current tests. Historical research/reports under docs/rag, docs/release, research, and dated docs are evidence only.
- Intentional compatibility differences must be documented in contracts/ADRs; machine-readable compatibility fixtures remain under `compat/` when consumed by tests.

## 9. Observability contract

- `zg-observability` owns shared secret redaction/sanitization primitives; components do not duplicate ad-hoc masking that could diverge.
- Logs/metrics/status use stable component context and actionable fields without dumping secrets or full source content by default.
- Daemon health/status/job state and index freshness are inspectable through public commands/protocol; bootstrap failures report enough detail in stable log locations.
