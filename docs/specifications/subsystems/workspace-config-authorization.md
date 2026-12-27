# Subsystem: Workspace, Configuration, Authorization

Sources of truth: [`PRODUCT.md`](../../../PRODUCT.md), [`ARCHITECTURE.md`](../../../ARCHITECTURE.md), [`ENGINEERING.md`](../../../ENGINEERING.md). Current implementation: `zg-engine` domain/workspace, workspace manifest/lock/credentials, config and authorization modules; workspace/state layout is documented in [`crates/zg-engine/src/workspace/README.md`](../../../crates/zg-engine/src/workspace/README.md).

## Purpose

Define workspace identity/layout, persisted workspace configuration/state, effective configuration resolution, and explicit authorization decisions before indexing, retrieval, model use, or remote-capable work.

## Responsibilities

- Resolve explicit root or discover the nearest ancestor workspace; construct `WorkspaceLayout` paths for `.zvec-grep`; load/validate manifest state and expose settings/index metadata/generation to engine services.
- Own the workspace state layout (below) and user-level config/daemon/authorization/model-cache/log locations; keep workspace metadata separate from shared model caches and from other workspaces.
- Merge defaults, user/workspace config, environment overrides, and request options with deterministic precedence; validate values/ranges and resolve effective scan rules, model/embedding configuration, limits, and interface settings.
- Manage remote-capable authorization decisions: destination/workspace-scoped grants, explicit grant/revoke persistence, credential lookup/fingerprinting, and denial/consent status returned before network/model work.
- Validate relocation/source-root/layout assumptions and surface typed missing/stale/incompatible state; do not perform index recovery/publication (indexing/storage owns those transitions).

## Non-responsibilities

- Does not open/mutate native index storage, acquire writer admission locks, run extraction/retrieval/models, or schedule jobs.
- Does not own daemon runtime/job/MCP session state or CLI/MCP rendering.
- Does not automatically grant remote access, infer permission from a search/index call, or permit a transport to bypass an engine authorization decision.

## Dependencies and ownership

- Depends on filesystem/environment/platform path facilities and domain value types. Interface Crates may use public preflight authorization/config helpers before constructing `ZvecGrep`; policy evaluation lives in engine-owned modules.
- **Workspace identity/layout** is immutable value metadata (paths/settings/generation); it is separate from **writer admission** (workspace/index locks + `WriterSession` in indexing/storage). Loading a `Workspace` does not grant the right to mutate it.
- Configuration/authorization write locks are separate from index writer locks; workspace index mutations never hold the authorization lock across model/network work and vice versa.
- User-level model/runtime caches are separate owners: workspace metadata must not embed artifact caches/credentials into index rows.

## State locations (AS-IS)

Workspace state lives under `<source-root>/.zvec-grep/`:

```text
.zvec-grep/
  manifest.json            saved settings, source root, index/version/generation state
  index/                   active index; optional reconciliation/ and optimize.pending state
  temp/                    staged index/manifest and durable build record during full/rebuild
  locks/                   persistent OS lock files (write intent/workspace/read-cache/auth)
  credentials.key          optional key for saved encrypted API credentials
  authorization.json       optional remote-service consent records
```

User-level state (config, daemon state, authorization/cache/models/logs) is separate and shared per user/configured home, not inside the index. Optional files are created when needed.

## Data flow and algorithms

1. **Discovery:** resolve explicit root or walk ancestors to the nearest workspace marker (manifest or pending build record). A Git repository is not required.
2. **Manifest/identity validation:** read manifest header/fields, validate `sourceRoot` against current root and configured path semantics, schema/index/GC layout compatibility, settings and `storageGeneration`. Missing manifest with index storage or unknown/newer versions yields typed rebuild/upgrade outcomes; explicit rebuild may read valid settings without migrating incompatible index data.
3. **Config resolution:** overlay defaults → user config → workspace manifest settings → env overrides → request options; validate and derive effective scan/model/runtime/logging settings once per operation. Paths are normalized/canonicalized for identity/display where required, preserving workspace-relative evidence.
4. **Authorization decision:** determine required capability for the operation currently exposed (for example, remote embedding/provider access). Check configured credentials/grant records + explicit consent metadata before network/model request; return allow/denied/needs-interaction typed result. Grant/revoke writes authorization state atomically under its own lock and returns fresh decision inputs. This contract does not imply a core answer-generation operation.
5. **Relocation:** moving/copying a workspace requires moving/copying the source directory together with `.zvec-grep`. Manifest root/path validation updates/checks current-root association according to implemented contract; moving only `.zvec-grep` or rearranging its contents is unsupported.

## Invariants

- Configuration precedence/validation is deterministic and identical across CLI/daemon/MCP/direct API.
- Workspace state identity/generation is tied to its source root/layout and manifest; unrelated workspaces do not share index state. Shared model caches are keyed separately by artifact/model identity.
- Source paths/ranges remain workspace-relative in evidence; canonical absolute paths are not persisted as external provenance where relocation would break validity.
- Version/layout checks happen before recovery/mutation. Incompatible/ambiguous state fails closed or follows explicit rebuild/upgrade path; no silently reinterpreted old format.
- Credentials/secrets never appear in logs, errors, URLs, index/query records, or shell command diagnostics; only safe fingerprints/identities may key runtime caches.
- Authorization is explicit, workspace/destination scoped, revocable for subsequent operations, and checked before network use. Local-only lexical/direct operations do not require remote grants.
- Workspace identity/config objects are not mutated by readers; authorization/config writes are atomic and do not corrupt unrelated workspace index data.

## Failure semantics

- Invalid option/config/key → typed invalid argument/configuration error with safe context before storage/model/network work.
- Missing workspace where required → actionable workspace-not-found; missing manifest with index storage → rebuild/recovery outcome where allowed.
- Unsupported index/GC/schema version or malformed manifest → typed rebuild-required/incompatible/upgrade error; do not delete/migrate index storage as a side effect of read/config resolution.
- Permission/IO failure reading config/auth/manifest → preserve cause; never treat unreadable config/auth/state as empty/default authorized.
- Authorization denied/revoked/expired/missing credentials/provider unavailable → typed authorization/capability error before remote call; grant/revoke write failure leaves prior persisted grant state intact.
- Relocation/layout violation (metadata-only move, symlink/unsafe layout) → actionable error; do not guess/rewrite incompatible state.

## Design constraints and preserved behavior

- User/workspace state separation and fixed `.zvec-grep` layout are compatibility contracts (workspace README, manifest tests). Do not relocate index/model cache or normalize metadata layout opportunistically during refactor.
- Preserve manifest/index version/GC checks before recovery/mutation; explicit rebuild is the non-migrating escape hatch, not permission to rewrite unknown versions in place.
- Preserve separate authorization/config locks and credential key handling; do not merge them into workspace writer admission or weaken redaction for convenience.
- Preserve relocation behavior established by workspace move tests rather than assuming absolute path identity or silently copying metadata across workspaces.

## Verification requirements

- Unit tests: config precedence/defaults/overrides/invalid values, path/root discovery, manifest parsing/version/GC outcomes, credential redaction/fingerprinting, authorization grant/revoke decision matrix.
- Integration tests with temporary source+home trees: relocation/move/copied-tree behavior, metadata-only move rejection, workspace isolation across unrelated roots, config/auth persistence and concurrent grant/revoke readers/writers.
- Failure/permission tests: unreadable/malformed manifest/config/auth, missing manifest with index, unknown/newer GC, symlink layout, stale authorization revoke.
- Cross-surface tests ensure CLI/daemon/MCP resolve the same config/workspace/authorization decisions for equivalent requests.
