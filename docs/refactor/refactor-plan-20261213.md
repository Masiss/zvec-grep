# Plan: Rust architecture and staged refactor

## Active plan — first refactor slice (2026-12-13)

Baseline: `f2fa677a`. Status update (2026-12-13): the first slice below has
landed — `embedding_control` extraction (`8f9bc4e1`) and `CommitSink`
extraction (`2d13d2f2`, follow-ups `03119b81`, `482fdc8b`). This revision
originally updated the plan and architecture only.

**Refactor closure (2026-12-13, owner decision):** the structural refactor is
closed at the **600-line readability threshold** for existing production files —
not the ~300 aim above, which remains the guideline for new or meaningfully
changed modules. Final measured state (production lines, `tests.rs` excluded):
only **one** file remains above 600 — `pipelines/indexing/pipeline.rs` at 1,017
lines, kept deliberately as the indexing-pass coordinator (entry, prepare,
planning, service, helpers and commit_sink were all extracted; what remains is
plan_pass + RunState + the candidate loop whose ordering semantics splitting
would hide). Next largest files are at ≤600 (`zvec-rust/src/doc.rs` 600,
`zg/src/main.rs` 597, `render/help/topics.rs` 597). 68 production files are
above 400 lines in total (67 of them at ≤600); each is a single-responsibility
module and is left as is
unless it crosses ~1,200 lines or gains a second responsibility. Rationale:
past this point a file forces multiple read passes for an AI agent and context
is lost (the failure mode that motivated the extra rounds); below it, further
splitting is cosmetic. Full detail, phase receipts and deviations:
[`rust/docs/refactor/refactor-audit-plan-20261209.md`](rust/docs/refactor/refactor-audit-plan-20261209.md)
§3.9 and its closing §9. Large inline test suites were moved to named
`tests.rs` modules per the guideline above; the largest files overall are now
test files, which is expected.

**Still open for a follow-up session (not refactor):** W5 residuals after
steps 1-2 landed (crash-reseal path implemented but not yet exercised
end-to-end — needs native fault-injection; lazy-seal failure swallowed with
LOG_ERROR; switch-path MANIFEST flush still per-rollover by design);
prepare-path deeper cost (run23 timers: read_source + extract dominate
cumulative prepare time; lane B took only the evidenced micro-wins — no
deeper single-read/parse-reuse design yet); native per-row insert/FTS-merge
CPU at scale (no symbol-level profile yet); incremental `replace_file`
commit cost (lane C measured only the fresh-bulk path); W6 residual
(RocksDB parameters other than `min_write_buffer_number_to_merge`: the 1→4
candidate was measured on a 69,608-entity workload — wall/SST/index-size
unchanged — and rejected, not landed; other parameters untouched); the
query-30s wait-refresh policy decision (P1/P2 landed — off/background
admission reads the published generation during staging, but wait-refresh
keeps its freshness contract and can still wait out a rebuild; whether to
change that policy is an owner decision, no design chosen); F6 residual discipline (root cause classified from existing
coredumps: SIGBUS/BUS_ADRERR at an instruction fetch inside the cargo
target-dir copy of `libzvec_c_api.so` being recopied by a concurrent
cargo invocation on the shared target dir; `native/build.sh` now installs
the SDK atomically via rename. Remaining risk is operational: do not run
concurrent cargo invocations on one `CARGO_TARGET_DIR`. See
`rust/docs/unpushed-series-audit-20261213.md` §7); the residual F3 branches that cannot be
exercised from Rust (preflight `multi_get`-failure `has()` fallback and the
RocksDB-write-failure FTS truncation path — both need native fault
injection; the FTS mid-term flush itself is now covered, see the fix-session
list below); a full e2e gate run on the current SDK was completed the same evening
(run22 PASS on 0033; run23 PASS on 0034 same scope; run24 PASS on 0035, pass wall 275.0s -> 221.1s at the same 13,912-file / 398,412-entity scope, single runs under differing host load — see bottleneck-design).
W4 was
rechecked on 2026-12-13 evening: 74 GB free (84% used, btrfs metadata 75.7%)
— better than the 96% at run18, still fairly full; operational only.

**Fixed in the 2026-12-13 evening fix session (not refactor):** W2
(`0032-proxima-meta-padding-sparse`: sparse meta padding in
`index_mapping.cc`, `.proxima` writes 1,036 → 8 on the small harness, file
sizes and search results unchanged); `0033-group-by-query-c-api`
(`zvec_collection_group_by_query` / `zvec_group_results_free` wrapping the
pin's existing C++ `Collection::group_by_query`); dist SDK rebuilt and
re-stamped (`810b29da…` / `25766eed…`, 29 tracked patches, `verify.sh` OK,
GLIBC ≤ 2.30, static OpenSSL); F3 direct native-path tests via `zvec-rust`
(duplicate pk in one `upsert_owned` batch, fetch pending/missing/tombstone);
G4 recipe `rust/scripts/check-ipc-parity.py` (measurement refutes byte
parity across independent builds — row order is nondeterministic, see
post-snapshot audit §6); G5 (`planning.rs` imports `IndexingContext` from
`entry` and `read_source`/`throw_if_cancelled` from `pipeline::helpers`
directly); G11 second half (10 direct `commit_sink` tests); `zvec-rust`
standalone tests now link and pass (lazy dlsym resolution for the PQ and
group-by entry points the pinned SDK lacks, `pub(crate)` builder fields for
its unit tests, `tempfile` dev-dep resolves under the crate's own lockfile);
0019–0022 experimental patches moved out of `native/patches/` (preserved
under `~/.cache/zvec-grep/receipts-20261213/`, so `native/build.sh --check`
passes — F9/G9 closed). Later the same evening: P2 (rebuild writers hold
intent exclusively but release the workspace barrier during staging, so
readers keep reading the published generation; publish barrier drains them
before the swap), P1 (bulk-ingest writes coalesced across files into
row/byte-bounded native windows; measured native write calls 4032 → 208 on
the 4,032-file corpus), W5 step 1 (`0034-rollover-publish-flush-coalesce`,
SDK restamped `81330b00…` / `2842e448…`), W5 step 2 (`0035-deferred-scalar-fts-seal`:
rollover dump_forward + builder/lazy seal with pending-seal sentinel and
reseal-from-forward recovery; SDK restamped `04c82f87…` / `718a051b…` after an
isolated-worktree implementation reviewed before integration — crash-reseal path
code-verified but not yet exercised end-to-end, see io-audit §6), lane B
prepare-path clone elimination (fingerprint/utf16 fast paths; targeted timers
only, no wall claim), lane C native commit-cost audit (negative measured result:
directory batching A/B showed no benefit and was reverted; commit path already
coalesced to the native batch quantum), and the F3 mid-term-flush store
test with a drop-batch mutation proof (revert-mutation is semantically
invisible for a memory bound; see unpushed §7). The PQ quantizer-param API remains `NotSupported`
on the pinned SDK by design (its `PqQuantizerParam` has no fast-scan/OPQ
fields to map onto); not implemented in native patch form.

- **Keep** the crate graph and the engine's top-level folder boundaries. Fix
  the navigation map before moving code. See [where to start](rust/ARCHITECTURE.md#where-to-start).
- **Size guideline for new or meaningfully changed production modules:** aim for
  **~300 physical lines**; review cohesion above **400**; explain why a new or
  growing file should stay above **600**. These are review prompts, not CI
  limits or a mandate to split existing files. Move large inline test suites to
  named test modules when helpful; do not create `helpers.rs` or widen visibility
  just to meet a count. Keep a cohesive coordinator intact if splitting it would
  hide lock, cancellation, or failure ordering.
- **First code PR (done, `8f9bc4e1`):** extract retry classification/backoff,
  cancellation-aware waits, scheduler and permit ownership from
  [`indexing/pipeline.rs`](rust/crates/zg-engine/src/pipelines/indexing/pipeline.rs#L3510)
  into a private `embedding_control.rs` under `indexing/`. The existing cluster
  is about 326 lines before imports/tests; do not split its policy just for 300.
  Keep task submission and `FuturesUnordered<JoinHandle<…>>` draining with the
  coordinator; keep commit order, error propagation, concurrency/backpressure
  and storage/native behavior unchanged. Check all related call sites before moving.
- **Acceptance for that PR:** run focused retry/cancel/permit tests and the
  pipeline failure/drain tests, then the indexing suite with the intended native
  SDK. Compare navigation before/after using: *who acquires/releases a permit?*
  *who drains on failure/cancel?* *what happens to other flushes when one fails?*
  Record correctness, files opened and whether the answer connects the entry
  point, failure branch and test. A smaller file count alone is not success.
- **Next only after review (done, `2d13d2f2`):** extracting `CommitSink` with its queue,
  limits, ordered completion and drain together. No new crate, broad rename,
  SDK change, write batching or lock redesign in these code-move slices. Track
  performance work separately in [bottleneck design](rust/docs/bottleneck-design-rust.md).

## Completed work — architecture/source-tree artifact

## Context
The requested scope is the Rust workspace under `rust/`. The owner clarified that the repository does not yet have the detailed architecture they need. The existing `rust/ARCHITECTURE.md` is only a high-level reference; it is not the deliverable and will not be treated as a substitute. Create a new source-grounded architecture that explains how the actual folders, files, crates, and runtime flows fit together, and where the growing codebase's complexity sits.

The current tracked scope is 836 paths under `rust/`, including 348 tracked Rust source files; an initial line-count scan found 43 Rust files at or above 1,000 lines. These counts are navigation/planning evidence, not quality judgments. The HTML should list the full tracked tree, give responsibility notes for each Rust module/file, and inspect responsibility boundaries rather than equating line count with bad design.

## Approach
Create one standalone, detailed HTML architecture document—not just a crate diagram or a rendered copy of the current Markdown—with these linked levels:

1. **Workspace map:** all top-level Rust project folders and tracked files, with cache/build artifacts excluded; explain what `crates/`, `scripts/`, `docs/`, `compat/`, and workspace/config files contain; point to `native/` at the repository root.
2. **Crate map:** every workspace crate, its purpose, main public entry point, direct internal dependencies, and inbound/outbound dependency relationships.
3. **Folder/file catalog:** a searchable/collapsible tree listing all tracked project paths. Describe every source module/file at least at responsibility level; give more detailed breakdowns for key entry points, cross-cutting files, tests, and large files. Link descriptions to source path and line anchors where useful.
4. **Runtime architecture:** trace the main CLI and daemon request paths through transports, engine API/services, indexing/retrieval, model runtime, workspace and native storage. Separate compile-time crate dependencies from runtime calls/data flow; show ownership, persistence, and relevant concurrency/error handoffs.
5. **Complexity/refactor view:** accurately classify large files, explain the responsibility clusters and coupling/seams of the highest-impact implementation files, identify test/contract evidence, then recommend a small staged refactor with explicit behavior, durability/concurrency, performance/resource, and maintainability acceptance criteria. No rewrite mandate or arbitrary line-count limit.

Use Archify's native explainer/architecture/tree facilities. Prefer Rust Code Analysis in offline mode if its helper dependencies are cached; otherwise do not fetch/install dependencies—perform direct source/manifests/tests inspection and state the analysis limitation. Treat old architecture docs and checkpoints only as leads; verify every important claim in the current checkout. Label confirmed facts, inferences, and proposed changes distinctly.

## Files from the original artifact scope
- Planned deliverable: `rust/rust-architecture.html`.
- Planning file: `PLAN.md`.
- No Rust implementation was part of that artifact task.

## Reuse
- `rust/ARCHITECTURE.md`: high-level orientation only; verify and extend from implementation.
- `rust/Cargo.toml`, `rust/crates/*/Cargo.toml`: workspace membership/features/dependencies.
- `rust/crates/*/src/`, crate tests, and repository-root `native/`: actual module tree, entry points, implementation, tests, and native integration.
- Recent source changes to verify include commits `2f00edd7` (native bulk writes outside store lock), `eb13f810` (owned embedding tasks), `f16f742c` (single-writer contract), and `644b78a0` (FFI/storage optimization); inspect current code, not commit summaries alone.
- `rust/docs/arena-native-checkpoint-20261212.md` and `rust/docs/refactor/refactor-checkpoint-20261209-night.md`: historical/current-work leads; verify against current source and Git state.
- Archify Code Analysis/Rust support: optional static symbol/relationship evidence; it does not build or execute the target project.

## Steps
- [x] Inventory tracked files/folders throughout `rust/`; exclude generated/cache/build output and classify documentation, tooling, native, test, and source areas.
- [x] Map every workspace crate and its dependency direction from manifests; identify crate entry points and public surfaces.
- [x] Trace source-backed runtime flows: CLI and daemon startup/request handling, engine API, indexing, retrieval, model/runtime ownership, workspace persistence, and native calls.
- [x] Build a source-file catalog with responsibility notes; inspect high-centrality and large implementation files for internal responsibility clusters, dependencies, tests, and safe seams.
- [x] Select the smallest high-value refactor target and define measurable acceptance criteria plus a behavior-preserving sequence.
- [x] Build the standalone HTML with navigable overview, architecture flows, complete tracked path tree, file/module catalog, and refactor view.
- [x] Verify every diagram edge, label, and file description against source; open the HTML and test navigation/search/rendering.

## Verification
- Cross-check the displayed project tree against `git ls-files rust` and verify role notes against manifests/module declarations/source.
- Back crate-dependency edges with Cargo manifests; back runtime-flow edges with call sites and ownership/state behavior. Label the evidence type and link source locations.
- Recount and classify large files; manually verify all named hotspots and distinguish production code from tests/fixtures before making recommendations.
- Open the standalone page and check search/tree navigation, cross-links/source anchors, responsive rendering, and browser-console errors.
- State any omitted paths, analysis limitations, and inferred relationships. Do not claim runtime behavior beyond source/docs evidence.
