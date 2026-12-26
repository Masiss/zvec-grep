# ZVEC-GREP Engineering Specification

Status: **canonical engineering specification**; reviewed on 2026-12-27.
This document defines how changes to ZVEC-GREP must be designed, implemented, verified, and documented. It applies with [`PRODUCT.md`](PRODUCT.md), [`DESIGN.md`](DESIGN.md), [`ARCHITECTURE.md`](ARCHITECTURE.md), [`PERFORMANCE.md`](PERFORMANCE.md), [`docs/specifications/`](docs/specifications/README.md), and repository-scoped `AGENTS.md` guidance. Practical command recipes remain in [`CONTRIBUTING.md`](CONTRIBUTING.md) and `scripts/`.

## 1. Engineering principles

1. **Preserve behavior while simplifying structure.** Refactoring changes ownership and dependencies, not public semantics, persisted formats, ranking, embedding defaults, native behavior, or recovery guarantees unless explicitly authorized.
2. **Prefer deletion and relocation over abstraction.** Before adding a trait, wrapper, DTO, helper module, crate, getter, or adapter, check whether behavior belongs in an existing owner or can be merged/removed. Abstractions must earn their place through multiple real implementations or a real boundary (FFI, wire protocol, CLI/MCP schema).
3. **One fact, one owner.** Configuration defaults, scan policy, ranking rules, path normalization, authorization decisions, and index lifecycle belong in one module and are reused by all callers. Do not duplicate logic in CLI/MCP/daemon "for convenience."
4. **Keep the public surface small.** Export only types/functions with real external consumers. Engine internals stay `pub(crate)`; tests that need internals belong in the owning module. Do not make internals public to bypass dependency cycles.
5. **Boundaries are contracts.** `zg-engine` public API, daemon protocol, CLI/MCP schemas, index format, sidecar schema, config/auth files, and native FFI require compatibility thinking and targeted tests.
6. **Evidence over assumption.** For complex bugs or performance work, reproduce and localize the cause before changing code. State uncertainty explicitly and do not claim verification that was not performed.
7. **No hidden work.** Expensive operations (model download/load, full rebuild, network embedding, remote calls) are explicit or policy-driven and observable/cancellable.

## 2. Change scope and ownership discipline

A change should move logic toward the owner defined in [`ARCHITECTURE.md`](ARCHITECTURE.md):

- Retrieval/ranking/context logic lives in engine pipelines, not in renderers or MCP handlers.
- Index mutation/publication/recovery logic lives in engine indexing/storage services, not in CLI/daemon watchers.
- Daemon handling owns transport/session/job/watch orchestration but delegates workspace mutation and query semantics to the engine.
- CLI owns argument parsing, terminal diagnostics/help/styling and wiring; it reuses engine-owned canonical result presentation and shared query/path rules, and must not open storage or implement index rules.
- MCP owns schema translation/lifecycle and must not depend on CLI commands or shell them out; shared query/path rules and canonical result presentation come from the engine.
- Model catalog/artifact/runtime policy lives in engine model modules; callers choose options, not artifact URLs or native handle details.
- Native coding stays in the owning native crate/FFI module with safe wrappers.

When a dependency cycle appears, identify the policy owner and relocate the concrete logic. Do not break cycles by introducing an interface layer that forwards every call, moving code into a generic `utils` module, or exposing private modules.

## 3. Public contracts and compatibility

Treat these as contracts requiring deliberate change control and regression coverage:

- **Engine API:** `zg-engine` public request/result/option/error types and `ZvecGrep` methods; semantic meaning of fields, defaults, ordering, and errors.
- **CLI behavior:** documented flags/env/config precedence, exit codes, machine-readable output fields, stability of paths/ranges/IDs where consumed by scripts.
- **MCP tools:** tool names, input/output schemas, progress/cancellation/consent behavior, error mapping.
- **Daemon protocol:** framing/version negotiation, message semantics, compatibility policy for running/old clients, authentication/origin checks.
- **Persisted workspace state:** index format/version, manifest/sidecar schema, lock/lease layout, staging/temp conventions, crash-recovery semantics. Incompatible changes require an explicit version bump and migration/rebuild policy; never reinterpret old state silently.
- **User config/authorization/model cache:** file formats, scope/precedence, permission assumptions, secret handling.
- **Native/SDK compatibility:** pinned zvec revision/patches, ABI/library layouts, supported platform/toolchain contract.

A behavioral change must update specifications/tests in the same change set. Intentional differences from historical/upstream behavior are documented in contracts or ADRs, not left implicit.

## 4. Code quality and maintainability

- Follow language/workspace formatting (`rustfmt`), Clippy for new/touched code, and repository lint policies. Do not weaken lint/test gates to hide debt.
- Keep functions and modules cohesive around real responsibilities. Avoid giant parameter lists and boolean-mode flags; use typed options where they already belong to the request/domain. Do not split files solely to satisfy line-count heuristics.
- Preserve deterministic behavior: stable ordering for equal results, deterministic tie-breaks, normalized paths at boundaries, no reliance on hash-map iteration order in output or persisted ordering.
- Avoid blocking calls in async paths; use the project's blocking/worker mechanisms and check cancellation around expensive work.
- Do not hold locks across I/O/await; avoid global locks and unbounded queues/channels.
- Handle partial failure explicitly and clean up partial artifacts/temp files on all error/cancel paths.
- Do not add dead code, placeholder APIs, or commented-out experiments to production. Experimental work stays outside production modules or behind explicitly approved feature boundaries and is recorded as research evidence, not product capability.
- Comments explain contracts, invariants, safety, and non-obvious "why"; avoid narrating obvious code.

## 5. Resource efficiency requirements

Resource efficiency is a correctness concern for a local developer tool:

1. **Measure before optimizing.** Establish the affected metric and a reproducible baseline; identify the actual bottleneck (I/O, CPU, lock contention, allocation, native call pattern, startup, model load) before changing architecture.
2. **Respect host conditions.** Check available memory/disk/CPU and avoid destructive or unbounded work. Put large build targets, caches, indexes, and experiment artifacts outside the repository in a task-specific cache directory; check disk/memory before large builds.
3. **Avoid unnecessary work in code.** Cache verified artifacts, reuse immutable metadata/vectors, stream/batch large inputs, avoid cloning large buffers/strings, avoid duplicate file scans, and avoid per-item FFI where batch APIs exist.
4. **Bound everything.** Candidate counts, batch sizes, queues, worker pools, retries, cache entries, result bytes, and model concurrency need sensible bounds/backpressure. No unbounded `spawn` per file or candidate list of the entire corpus unless an explicit contract requires it and has been measured.
5. **Respect optional capabilities.** New vector collections use Flat by default; unselected HNSW/graph modes, alternative parsers, optional native libraries, and model runtimes must not enter startup or memory footprint when unused.
6. **Verify relevant lifetime/execution changes.** Changes to startup paths, session ownership, caching/eviction, batching, allocations, lock scope, or native calls require targeted runtime checks (peak/retained memory where available, call counts, cold/warm behavior). A unit test PASS is not evidence of resource behavior.

## 6. Verification obligations

Verification is proportional to risk but must cover the real boundary changed. Use the existing infrastructure in `scripts/`, workspace tests, fixtures under `compat/`, and native qualification tools. At minimum:

### 6.1 Ordinary Rust changes

- Formatting/check/build for affected workspace targets.
- Focused unit/integration tests for changed logic and failure paths (invalid input, stale state, cancellation, partial failure, permissions, concurrency where relevant).
- Public contract tests for API/schema/protocol/format changes.
- Run the comprehensive repository check (`bash scripts/check.sh`) before completion for cross-cutting or final changes; do not filter out failing tests. Serialize workspace tests as required by the harness/native lease rules unless tests are proven isolated.
- Keep real-model tests and native qualification in their proper environment; do not silently skip or mock away the boundary when claiming qualification.

### 6.2 Persistence, recovery, and concurrency changes

Test with real temporary workspaces/indexes, not only in-memory doubles where feasible:

- fresh index build and incremental update/delete/rename convergence;
- compatibility rejection/rebuild for wrong/old format/config;
- full-build/rebuild crash or cancellation preserving the previous publication; incremental failure returning an error, recovering WAL before reuse, and converging through a subsequent successful refresh;
- concurrent readers/writers/processes obeying one-writer ownership;
- daemon restart/idle eviction/job cancellation behavior.

### 6.3 Model, authorization, and network changes

- Exercise missing/invalid/expired authorization, revoked grants, and remote-vs-local capability selection.
- Verify model artifact verification/cache/atomic install and failure cleanup; avoid live network dependence in ordinary tests where fixtures/caches suffice.
- Ensure redaction tests cover tokens/credentials in errors/logs/command output.
- Run real-model smoke/GPU validation only through the existing qualified workflow when the change affects those paths or release qualification requires it.

### 6.4 Native SDK and FFI changes

- Use the pinned zvec commit and patch stack; changes to patches must record pin/patch provenance and be qualified through `native/verify.sh` / documented Docker or environment prerequisites.
- Run relevant native C API/unit tests, Rust native tests/storage recovery tests, and linkage/ABI checks. Separate build success from semantic qualification; do not claim GPU/runtime validation without the required hardware/library evidence.
- Keep generated/build artifacts and raw receipts under the task cache; record exact commands, environment/toolchain, and failures.

### 6.5 Performance verification

- Use a frozen dataset/input and record host/toolchain/build identity, process state, and metric definition.
- Minimize runs to what answers the question; note uncertainty and do not cherry-pick noisy deltas. Measure both baseline and candidate under comparable conditions and preserve raw logs/receipts.
- Report wall time plus resource metrics where relevant (CPU, peak/retained memory, I/O, native calls, allocation counts) and distinguish measured facts from estimates.
- Do not rerun an expensive qualified benchmark solely to obtain a nicer metric if the evidence already records the measurement.
- Separate component spans, complete-operation latency and whole-workload/resource cost. Profile parent/child spans as nested unless the instrumentation proves otherwise; state whether each number is wall time, thread CPU, process CPU, queue wait, or a sum across operations.
- A target such as “remove 80% of avoidable work” applies only to the measured avoidable portion. Do not turn it into 80% of total operation time or claim a global cost floor without evidence for the remainder.
- Verify the exact executable, native SDK, loaded shared-library path/hash, model, configuration and workload manifest. A compile success or stale `LD_LIBRARY_PATH` does not identify what the process measured.
- Host load and CPU/I/O/memory PSI are telemetry. They are not an execution gate unless the owner explicitly authorizes a preregistered gate; do not replace an unavailable clean window with a new watcher or passively wait. Preserve contaminated runs and state which causal claims they cannot support.
- Record memory and storage separately: RSS/PSS, retained memory, bytes/files, segments, WAL and maintenance debt are different outcomes. A short lifecycle does not qualify long-running behavior.
- The canonical interpretation and current native-write evidence live in [`PERFORMANCE.md`](PERFORMANCE.md); receipts preserve the raw measurements and failed attempts.

### 6.6 Documentation and static-analysis changes

- Verify links, commands, and described behavior against the current source/build setup.
- Run documentation/link checks available in the repo. For architecture changes, update the affected specification, ADR/decision record when durable, and current status/alignment document.
- Rerun `deslop-please` when requested or after structural module moves, and classify remaining findings rather than suppressing or gaming them.

## 7. Native and packaging engineering

- Native runtime selection, library packaging, and platform repair scripts stay in `native/` and `scripts/`; production code consumes typed options from owning crates.
- Do not assume host compiler/runtime matches release compatibility. Release packaging uses the documented baseline toolchain/image and validates dynamic dependencies/ABI as required.
- Model/artifact downloads verify integrity and version identity before use; failures leave no half-valid cache entry. Cache/model lifecycle must work offline once verified.
- Package/install flows must not mutate user files destructively or silently change agent configuration beyond documented migration behavior; provide opt-outs and idempotent behavior.

## 8. Documentation and decision hygiene

- **Three knowledge groups:** Keep the five canonical overviews (`PRODUCT.md`, `DESIGN.md`, `ARCHITECTURE.md`, `ENGINEERING.md`, `PERFORMANCE.md`), detailed `docs/specifications/`, and `docs/decisions/`, our project knowledge (`docs/rag/`, `docs/refactor/`, `docs/release/`, dated reports, `docs/archive/v1`/`workspace-history`, `research/`, project benchmark suites/evidence, native rationale), and upstream documentation (original TypeScript archive, upstream benchmark suites/docs, dependency docs, inherited portions of mixed docs) distinct in origin/location/authority. `docs/README.md` is the map.
- **Preserve depth:** Canonical specs inherit and cite relevant project knowledge for rationale, algorithm constraints, benchmark evidence, rejected approaches, and implementation invariants; they must not replace or flatten accumulated technical depth. Do not mark old ZVEC-GREP docs obsolete/historical by default—judge validity by content, source/tests, and established decisions, and mark specific superseded claims/statuses when needed.
- **Mixed documents:** Preserve provenance. For documents combining upstream and project edits (e.g. root README, benchmarks tree, compatibility material), identify which parts are inherited upstream context versus current project instructions; upstream material does not set product architecture.
- **AS-IS vs TO-BE:** Do not describe a planned refactor as implemented. Structural debt/known deviations belong in `docs/specifications/alignment-plan.md` with concrete scope/rationale; remove resolved items when verified. Path-specific persistence/recovery promises must match the actual execution path.
- **Decisions:** Record durable non-obvious architectural choices (boundaries, dependency interpretation, resource ownership, persistence/recovery, ranking, model lifecycle, native SDK strategy, knowledge provenance) as concise product-wide ADRs. Keep superseded records/links; do not erase evidence or create parallel copies.
- **Status truthfulness:** Reports must match the working tree and verification actually performed; distinguish DONE, PARTIAL, BLOCKED, and unverified claims.

## 9. Completion standard

A change is complete when:

1. The behavior and ownership match the authoritative specifications or those specifications + decision records are updated intentionally.
2. Affected contracts and failure paths have focused tests; integration/native/resource behavior is verified at the appropriate real boundary.
3. The comprehensive check and any required qualification pass, or remaining gaps are explicitly reported with evidence.
4. Related specs/docs/receipts are updated, and temporary artifacts/processes/resources are cleaned up without deleting required evidence.
5. The final report states what changed, what was verified, what remains incomplete/unverified, and any needed owner decision.
