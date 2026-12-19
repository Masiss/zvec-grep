# Upstream audit checkpoint — 2026-12-01

**State: in progress; qualification incomplete.** This checkpoint records selected source integration on isolated candidate C. No candidate source has been merged to `main`; A/B/C parity, the full relevant test suites, and the final adversarial review are still incomplete.

## Git baseline

| Ref | Full SHA | Evidence |
|---|---|---|
| Maintained working line (`main`) | `6cf0ff60c2279bc542da39f3136ebf964db4b408` | Current branch and A baseline. The commits after audit start add/update RAG documentation only; source baseline remains `5390e0ca`. |
| Audit-start maintained HEAD | `7e2f8a5b57199d9d6618211d240b1f3571fa003c` | Preserved by `rollback/pre-upstream-audit-20261201-main`. |
| A test-attempt source HEAD | `7af88135e62a6221447abe5aa17c8c7642515465` | A preflight ran here; current `main` adds documentation only after it. |
| `origin/main` / origin default | `7a2d1baf04f7cd39c7a49b1638272651e63dcd6d` | `origin/HEAD -> origin/main`; current local `main` is 83 commits ahead. |
| `upstream/main` / upstream default | `587240d377bc00c82fca0a9bf91e9b4352c123e3` | Fetched from upstream on 2026-12-01. |
| Shared base | `e1f93d257800f8626eb877eaf45573518076ab65` | `git merge-base main upstream/main`. |
| Original rollback checkpoint | `rollback/pre-upstream-audit-20261201-main` | Points to audit-start `main` `7e2f8a5`; it does not snapshot dirty files. |
| Previous-base rollback checkpoint | `rollback/pre-upstream-candidate-20261201-main` | Points to prior `main` `7af8813`; it does not snapshot dirty files. |
| Current-base rollback checkpoint | `rollback/pre-upstream-reconcile-20261201-main` | Points to current `main` `6cf0ff60`; it does not snapshot dirty files. |

`main` is the best-supported maintained target in the current state: it is checked out, has the latest local commits, and is origin’s default. There is no `work/zg-recovered` branch ref; the archive tag `archive/zg-recovered-c200a51` points to the historical `c200a51e160dd5c1ea8f21b22443bdbb433d23b9` snapshot and is not the current maintained target. `origin/main` is an older snapshot, not the current working target.

Remote symbolic refs confirm `origin/HEAD -> origin/main` and `upstream/HEAD -> upstream/main`. The local `v0.3.1` tag points to upstream release-preparation commit `40b6005b`; `v0.3.0` points to `e7ab8939`; the locally qualified `rust-v0.3.0-rc.3` tag points to `6cd4bded`. These are release snapshots, not alternate maintained branches. No release tag was moved.

Other local branch refs were preserved and not checked out or changed: `codex/indexing-perf-candidate-20261127` (`7a2d1baf04f7cd39c7a49b1638272651e63dcd6d`), `experiment/rag-single-tokenizer` (`d763b2dd574ad15751d6ca1b0d7fbe9bf74b34ab`), `work/discovery-selection-20261126` (`b05960dc88aff0b13e284e79d05d569e980c2931`), `work/potion-capability-20261126` (`2e932ae7114ee8c010eb5fd46ec7b9b48bafa9fa`), `work/rag-potion-evidence-proposal-20261128` (`088fa233737447502c50ed72fe2f90cfffbc30a1`), and `work/rust-rag-investigation-20261126` (`c20257f9bea5630f16fce371e793c1f9c16cdf6b`). The `work/recover-rag-evidence-20261126` ref and dirty worktree are recorded below. Upstream has other `dev/` and `codex/` refs, but `upstream/HEAD` resolves to `upstream/main`; those non-default lines were not part of this audit.

The branches share no patch-equivalent commits (`git rev-list --left-right --count --cherry-mark main...upstream/main` reports `279 64 0`). Upstream is 64 commits from the common base; local `main` is 279. A merge-base-aware Rust inventory shows 250 local-changed paths, 399 upstream-changed paths, 91 shared paths, 159 local-only paths and 308 upstream-only paths. The upstream range changes 479 paths overall: 261 modified, 215 added, 3 renames and no whole-file deletions. The direct `main` versus upstream tree diff reports 5,841 paths, dominated by local-only research/archive material; those counts are not evidence that a three-way merge deletes those files.

The current main worktree has uncommitted guidance (`AGENTS.md`), RAG documentation/receipts, the audit checkpoint itself, and storage/resource work (`storage/mod.rs`, `storage/zvec.rs`, and untracked `storage/zvec_resources.rs`). The dirty `zvec.rs` change modifies process-global native initialization, the same file changed by upstream #409; it cannot be reconciled without treating the user’s working diff as input and measuring the combined behavior. The experimental worktree, `work/recover-rag-evidence-20261126` at `c5051e3855ad04fc8c9f58e885be0ce4c25f7024`, also has uncommitted indexed-search/RAG changes. The user authorized one additional worktree; candidate branch `work/upstream-audit-candidate-20261201` is now based on current `main` `6cf0ff60c2279bc542da39f3136ebf964db4b408` at `/home/masis/src/zvec-grep-upstream-audit-20261201`. It has only the two test-fixture corrections described below; the other two trees remain untouched. The RAG branch is experimental and is not being promoted: it diverges from current `main` (92 main-only, 37 experiment-only commits from `6b6f29440a9bdd25499abd7ff45052f68ce591d7`) and its own evidence records a NO-GO for expanded relation/evidence mode. The `ZVEC_RAG_MEMBER_COMPLETE` receipt now committed on current `main` still measures +1,498 covered bytes but two fewer complete answers (171 to 169), so it is not qualified for the maintained default.

The earlier upstream handoff used `upstream/main` at `bc9779ec` and 62 commits from the base. The fetched head adds `d7184bed` (pinned ModelScope fallback for PP-S) and `587240d3` (empty records/references, binary skips and deep-tree handling).

## Search and context pipeline comparison

Both current source trees follow the same broad path: normalize query groups and FTS/vector routes, embed vector routes, run adaptive recall, fuse candidates with RRF, load source entities, rank, then construct context items and merge query-group results. This is a real pipeline overlap; the main difference is the behavior after candidate recall.

- Maintained main loads the recalled entity pool up to `ZVEC_RAG_RANK_LIMIT` when set, then applies the local whole-pool rank policy. Its experimental fragment flow is selected by `ZVEC_RAG_FRAGMENT_FLOW`; presence-based checks mean an explicit value such as `0` still enables it. With RAG variables unset, context uses the shared dedupe and query-group priority selection. Other context budget, query coverage and overlap-clipping selectors are opt-in.
- Upstream loads to the request limit, applies an exact-symbol-recall tie-break in fusion, then reranks code hits only in the fusion positions assigned to code. Non-code hits retain their positions. This changes the candidate pool/order exposed to context and requires retrieval and delivered-context comparisons.
- For fragment hits, local returns the fragment text and makes `content_range` describe those bytes. Upstream returns the full entity body and puts the fragment range in `excerpt_range`. That can supply more surrounding code, but also increases delivered bytes. Local explicitly shifts ranges for on-disk BOM bytes; upstream’s new projection uses decoded entity ranges, so raw-file coordinate parity remains unproven.
- Upstream’s `ZG_TRACE_STAGES` trace measures recall, fusion, load and ranking. The separate dirty RAG worktree’s `ZVEC_RAG_STAGE_TRACE`/`ZVEC_DISCOVERY_TRACE_FILE` trace measures later selection, clipping and packing. They cover neighboring stages with different schemas and are not interchangeable.

## Decision ledger and candidate integration

| Area | Local behavior | Upstream change | Interim decision and required evidence |
|---|---|---|---|
| FTS | Explicit OR-term query construction, empty-query rejection, and regression coverage prevent unmatched multi-term searches from returning unrelated documents. | Uses zvec `set_match_string`; upstream’s own rationale notes that this can return documents when a multi-term query has no matches. | **KEEP_LOCAL.** Preserve the tested query semantics. |
| C# indexing and R2/R3 facts | C# tree-sitter extraction, declaration/gap entities, scope-aware FTS and exact-symbol lookup are present in main with integration tests. The separate C#/SQL fact expanders live under `extraction/candidate.rs`, are marked `allow(dead_code)`, and have no production callers. | Upstream removes the C# tree-sitter dependency, has no equivalent C# extraction path, and adds a PHP parser. | **KEEP_LOCAL** for maintained C# behavior. Treat R2/R3 as experimental, not a maintained production capability; do not promote the expander. |
| Index fast path and embedding reuse | Local has a clean-scan/no-op plan, published-generation checks, per-file manifests and content-addressed embedding reuse guarded by model/device identity. Tests cover false no-op after an incomplete publication and reuse behavior. | The upstream indexing pipeline does not carry the local manifest/no-op reuse implementation. | **KEEP_LOCAL.** These protect correctness and indexing cost; preserve their invariants through any pipeline integration. |
| Same-size/same-mtime edits | `file_is_unchanged` uses size/mtime and the local integration test `same_size_same_mtime_edit_keeps_the_documented_fast_skip` explicitly records that contract. A clean-scan seal miss still reaches this metadata diff. | Upstream’s `file_is_unchanged` also compares status, size and mtime, then accepts a stored content hash as present without comparing current bytes on the unchanged path. | **ALREADY_EQUIVALENT risk.** Neither implementation detects a rewrite with restored metadata during an ordinary incremental pass. Keep the documented behavior for this sync; any content-hash diff/reindex policy needs a separate owner decision and performance qualification. |
| Device and model identity | Local persists the selected device as execution identity and fails closed when it changes; cache paths alone are cleared on relocation. | Upstream clears the saved device in `IndexDescriptor::invalidate_runtime_settings`; its model/runtime concurrency refactor is broad. | **KEEP_LOCAL** for device identity. Review runtime resource improvements independently with correctness and end-to-end measurements. |
| Workspace-sensitive model choice | Local resolves the explicit/saved/configured model without changing it based on scanned file mix. | #398 adds an index embedding policy that can select a model from workspace content and freezes that selection into index options. | **OWNER_DECISION_REQUIRED.** This changes default model selection semantics, which the mission explicitly reserves for owner approval. |
| File-format detection and language coverage | Local probes suffixless files for recognized interpreters; an unknown extension stays `Unknown`. C# has a dedicated parser and tests. | #394 falls back to readable text for unknown extensions; #405 recognizes `uv run --script`; #369 adds PHP structure-aware extraction. The upstream tree also removes the C# tree-sitter dependency. | **PORT_IDEA** for bounded unknown-text and `uv` detection after binary/control-byte regression coverage. **DEFER_UNQUALIFIED** for PHP until parser/dependency tests run; **KEEP_LOCAL** for C#. |
| Search route and ranking | Both use configured FTS/vector routes, adaptive recall, RRF fusion and entity loading. Local also has a fragment-flow branch and `ZVEC_RAG_RANK_LIMIT`; current main applies presence-based env switches, so `NAME=0` still enables the flag. Upstream adds an exact-symbol-recall tie-break and reranks code hits only in fusion-assigned positions. | #447 changes which candidates may move and how tied exact-symbol recalls rank. | **DEFER_UNQUALIFIED** for ranking changes; compare exact-symbol precision, Recall@K and delivered context. Separately **PORT_IDEA** for strict boolean parsing of local flags, with tests proving unset/false values preserve the default path. |
| Experimental file-scoped retrieval | The feature exists only in dirty `work/recover-rag-evidence-20261126`; main has no `ZVEC_RAG_FILE_SCOPED_FTS` path. | Local phase 2 reports `SIGNAL_MET` on the exposed 240 cases: +12 hits, +6 full spans, 0 gold-byte loss; packs changed by 73 items in / 85 out and 31,825 rows changed rank order. P5 and transfer were not measured. | **DEFER_UNQUALIFIED.** Preserve the experiment and its prereg/receipt; do not treat the exposed proxy signal as a maintained product result. |
| Retrieval and selector diagnostics | Main has no merged end-to-end stage trace. The dirty RAG worktree has an opt-in JSONL selector/packing trace in `indexed_search/stage_trace.rs`. | #441 adds request-local recall/fusion/load/rank diagnostics in a different `stage_trace.rs` schema. | **DEFER_UNQUALIFIED.** The two traces cover adjacent pipeline stages but collide by path and contract. Reconcile them only after the RAG candidate is qualified; do not keep duplicate trace schemas by accident. |
| Model2Vec tokenization | In `models/backends/model2vec/model.rs`, local enforces `max_input_tokens` after tokenization but loads serialized tokenizer defaults unchanged. | #358 disables tokenizer-internal truncation so the engine sees the full token sequence and reports truncation at the catalog limit; upstream adds boundary tests in `model/tests/tokenization.rs`. | **ADOPT_UPSTREAM.** Small correctness-fix candidate; verify against local catalog fixtures and preserve model/artifact identity. |
| Watcher queue | In `zg-host-native/src/watcher.rs`, local drops access events in `normalize_event`, after they entered the bounded raw queue. | #396 moves filtering to `enqueue_event`, retaining flagged rescans and backend errors; overflow and Linux directory-read regressions cover the failure mode. | **ADOPT_UPSTREAM.** Candidate port is the enqueue guard and focused tests, preserving rescan/error behavior. |
| Manual-index freshness | In daemon `workspace_runtime.rs`, waited manual indexing calls `ensure_watching` and waits for root idle, but does not `flush_watcher` or settle newly admitted watch batches before returning. Refresh paths do flush. | #456 adds the flush and `settle_jobs` after the manual write; its gated watcher regression proves an event buffered during rebuild is applied before the request returns. | **ADOPT_UPSTREAM.** Candidate port must adapt to the local scheduler and prove no lost events, stale-ready status or duplicate work. |
| Concurrent status reads | In daemon `workspace_runtime.rs`, local `info(include_status)` invalidates an epoch then inspects disk, but has no per-workspace inspection mutex. Overlapping requests can invalidate the earlier epoch, causing one ready inspection to return `status=None`. | #451 serializes status inspections in the same runtime and adds a two-request readiness regression. | **ADOPT_UPSTREAM.** Candidate port needs local lock-ordering and writer/status race tests. |
| Empty records, nameless graph refs, binary files and deep syntax trees | Local has no persisted `Skipped` file state; binary/malformed text reaching extraction is recorded as a file failure. The code extractor recursively walks syntax without an observed depth bound. | #465 distinguishes malformed text from binary, stores a `Skipped` status for inspected bytes, removes stale entities, drops empty records/nameless refs and falls back to text for over-deep trees. | **PORT_IDEA / DEFER the full commit.** The deep-tree guard and per-record graph handling are valuable candidates. The new persisted status and skip lifecycle require index compatibility review; do not cherry-pick the 23-file commit over local publication/reuse logic. |
| Graph indexing and relationship search | Main has graph storage contracts/tests, but the maintained extraction path does not populate the graph; caller/callee work is present only in the separate experimental branch. A local indexed-call-links replay found 0 B under its edge-eligible oracle against a 990 B gate. | #273/#291/#309/#365/#404/#435/#440 add extraction, cross-file resolution, SQLite graph storage, bounded relationship queries and CLI/daemon/MCP tools; #399 repairs graph test correctness. `graph_indexing` is opt-in and defaults off; changing the saved setting requires an explicit rebuild. | **DEFER_UNQUALIFIED**; adding the index option/sidecar and public tools is **OWNER_DECISION_REQUIRED**. The local call-link result shows graph reachability alone did not establish relevance; the relation/evidence branch remains experimental. |
| Native storage | Local pins `zvec-rust` 0.8.0 and has generation/sidecar recovery, but no read-only open recovery for an unfinished native WAL. | #409 upgrades to 0.8.1; when read-only collection open reports the explicit WAL-recovery precondition, upstream closes partial readers, takes an exclusive storage lock, opens and flushes only existing collections, then reacquires read-only access. It adds crash/WAL fixtures. | **DEFER_UNQUALIFIED.** The recovery sequence is a credible durability improvement, but compatibility with local v3 manifests, generation publication and sidecars is unmeasured. It also overlaps the dirty local zvec initializer change. |
| Index format and migration | Both branches declare `CURRENT_INDEX_VERSION = 3`; local v3 publishes generation state and an embedding-reuse manifest. | #407 adds v2 workspace recovery checks; upstream v3 adds an optional graph-indexing descriptor and graph SQLite sidecar. | **DEFER_UNQUALIFIED.** Equal version numbers do not prove compatible schema/sidecar contracts. Compare actual manifests and old-index open/rebuild behavior before merging storage changes. |
| MCP output schema | `zg-transport-mcp/src/lib.rs` uses RMCP `schema_for_type` for structured tool outputs. | #360 uses Schemars `for_serialize()` with Draft 2020-12 and adds runtime-free JSON-schema validation tests; `jsonschema` is a dev dependency, not a runtime dependency. | **DEFER_UNQUALIFIED.** Candidate C does not change schema generation. Review pinned RMCP/schema compatibility and the dev-dependency/lockfile impact before a separate port. |
| Context bytes and source ranges | Local indexed hits return fragment text with `content_range` matching those bytes, apply an explicit on-disk BOM shift, and track stale-source status. Its query-coverage/fragment/budget selectors are env-gated; the default keeps the shared dedup/group-priority flow. | #361 first expanded fragment output to complete boundary lines while retaining exact `excerpt_range`; #384 then changed fragment hits to return the complete entity and keep the fragment only as `excerpt_range`. Bounded CLI previews select around that evidence. | **DEFER_UNQUALIFIED.** Measure whether additional text improves useful evidence within existing byte limits, and prove raw on-disk coordinates (especially BOM-marked files) before changing the payload. |
| PP-S mirror and fallback-cache preflight | Local already has Hugging Face/ModelScope sources for catalog models, but has no separate PP-S layout model because PDF extraction is absent. Its downloader fails immediately if a secondary source cache cannot be inspected, even while the primary source could succeed. | #478 adds a pinned PP-S mirror for the PDF layout model and independently defers filesystem errors from a secondary-cache preflight until fallback is actually needed; it also checks cancellation before touching a source cache. | **PORT_IDEA — implemented in candidate C** for the generic secondary-cache preflight/cancellation behavior; three focused regressions pass. **DEFER_UNQUALIFIED** for PP-S model metadata until PDF support is selected. |
| Artifact downloader reliability | `models/artifacts/downloader.rs` verifies pinned artifact metadata and uses the shared cache path, but uses one default reqwest client and retains more transport error detail. | #370 adds a package User-Agent, one bounded IPv4 retry for classified transient failures, proxy-preserving client setup, URL-scrubbed diagnostics, and loopback/proxy/cancellation/integrity tests; per-artifact SHA/size and fenced publication remain. | **DEFER_UNQUALIFIED.** Candidate C does not adopt the broad #370 HTTP-client refactor; generic #478 cache handling and Qwen error redaction are separate narrow ports. |
| Optional embedding backends | Local does not include Bekko INT8 or the Qwen 3.7 Flash catalog entry. | #373 adds a Bekko ONNX backend; #388 adds a Bekko mirror; #383 repairs its configured-source tests; #457 adds an optional Qwen catalog entry. | **DEFER_UNQUALIFIED.** They do not replace the configured default, but add model/runtime surface and need artifact, resource and parity qualification. |
| HTTP embedding models | Local is not remote-free: `catalog/entries.rs` defines fixed Qwen text/multimodal models, with configurable endpoints and workspace consent in `authorization.rs`; it does not define arbitrary HTTP model descriptors. | #413 adds arbitrary `http/*` model descriptors and request formats. Workspace consent gates the configured remote destination; the transport disables redirects and omits response bodies/errors. It permits `http` as well as `https`, so bearer-key confidentiality on a non-loopback HTTP endpoint is not protected by transport encryption. | **OWNER_DECISION_REQUIRED.** Do not add arbitrary remote models without explicit privacy/product authorization and a decision on secure transport policy. |
| Existing Qwen endpoint diagnostics | `authorization.rs` accepts query strings for catalog Qwen endpoints. On transport failure, `models/backends/qwen/model.rs` stored the full endpoint and reqwest error as `ModelError` context/cause, which `models/error.rs` composes into the engine report. | #413's new HTTP transport rejects query strings for custom text-model endpoints, disables redirects, and avoids rendering reqwest URLs or response bodies. It does not change the existing Qwen transport. | **PORT_IDEA — implemented in candidate C.** Qwen errors now expose only URL origin and strip the reqwest URL; one focused report-serialization regression passes. Cross-principal exposure remains unestablished. |
| PDF extraction | No PDFium/LiteParse pipeline is present in local main. | #386 adds page-aware source maps, LiteParse, PDFium, a new layout-model path and package/build work. The public [LiteParse license](https://github.com/run-llama/liteparse/blob/main/LICENSE) is Apache-2.0; the pinned revision’s exact notices and the PDFium transitive notices were not verified. | **DEFER_UNQUALIFIED.** This adds native dependencies and model/runtime behavior; it exceeds safe integration without owner approval, resource qualification and pinned-license review. |
| Runtime/model concurrency | Local has CPU-default and explicit-accelerator guards, stable cache identity and accelerator write restrictions. | #348/#350/#411 reorganize ORT/llama worker pools and shared resource budgets; #424/#427 add CUDA shutdown hardening. Cargo also changes the pinned `llama-cpp-rs` revision from `b55399ac…` to `79305567…`. | **DEFER_UNQUALIFIED.** Review shutdown fixes separately; compare resource use on the same model/device and preserve local identity guards before accepting the runtime or native revision changes. |
| Packaging, CI and releases | Local package scripts and branch version remain local. | Upstream adds standalone installers, PDFium packaging, CI/platform changes and release version bumps. | **NOT_APPLICABLE** for release/version promotion. Review narrowly scoped portability fixes after checking the local release contract; no publish or install action is authorized. |
| Benchmarks | Local RAG/index receipts are frozen to their own corpus, model and code revisions. | Upstream changes benchmark suites and model/corpus configurations, including Bekko and QA/retrieval-stage diagnostics. | **DEFER_UNQUALIFIED** for product claims. Freeze the local A/B/C contract before any candidate results; do not claim quality/performance improvement from upstream’s different benchmark suite. |

### Additional reviewed change groups

| Upstream commits | Source-level comparison | Disposition |
|---|---|---|
| #346 multi-query CLI rendering | Upstream adds sanitized `query i/n` dividers only when multiple nonempty groups are returned, preserves original group positions, handles Unicode terminal widths, and tests empty groups/control characters. Local text rendering does not identify which query produced each group; JSON/tool result shapes are separate. | **PORT_IDEA** for clearer agent evidence, subject to CLI text-output compatibility review and the existing presentation tests. |
| #357 shared read admission and glob filtering | Upstream extracts writer-lease/read-lock admission into `read_access.rs` for indexed context and new extracted/relationship routes. Its glob refactor centralizes validation, safe storage pushdown and native-path fallback; supported predicate semantics are otherwise unchanged. Local has writer-aware indexed context and separate symbol lookup, but no maintained extracted/relationship routes. | **ALREADY_EQUIVALENT** for existing behavior. Reuse the helper only if a qualified new route needs it; no latency or complexity win is measured for the current tree. |
| #380/#381/#402 installer and agent guidance | Local already has a comment-preserving JSONC editor for several clients, but Cursor's `mcp.json` remains strict JSON and is omitted from the JSONC upgrader scan. Upstream adds Cursor JSONC support, preserves comments adjacent to scalar values, skips directory-valued `.env` candidates, and negotiates shorter Claude Code instructions within a 2,048 UTF-16-unit host limit. Its compact text also describes graph tools that local does not expose. | **PORT_IDEA — #380/#381 are in candidate C; installer tests remain pending.** **DEFER_UNQUALIFIED** for client-specific instruction negotiation until adapted to local tools and covered by initialize/discovery/install lifecycle tests. |
| #421 shared Markdown sectioning/source maps | Upstream factors Markdown heading splitting and decoded-text coordinates into reusable modules; snapshot tests preserve entity IDs, metadata, ranges and fragments. Segment maps are generic for future converted formats but are not attached to current entities or storage. | **ALREADY_EQUIVALENT** for current Markdown output; **DEFER_UNQUALIFIED** for the generic segment mapper until a maintained converted-format consumer exists. No index format change is needed for the refactor. |
| #362/#385/#417/#423 benchmark work | Upstream adds inference microbenchmarks, QA pairs, corpus/model changes and stage-level Gold coverage/HTML traces. Those measure different contracts and use different artifact identities from the local frozen RAG/index receipts. | **DEFER_UNQUALIFIED** for product claims. Stage diagnostics are a possible measurement idea after local contract freeze; do not import upstream scores as A/B evidence. |
| #354/#399/#406 test corrections | These stabilize Windows daemon migration fixtures, correct graph-feature test behavior, and synchronize a watcher symlink-retarget test. They are regression evidence for upstream-only paths, not stand-alone production behavior changes. | **NOT_APPLICABLE** to current local behavior until the associated graph or migration feature is selected; preserve as test requirements if those features are later reviewed. |
| #314/#400/#401/#439/#464 documentation | These align README/demo with the Rust CLI, remove private rustdoc links, add Japanese documentation, simplify migration guidance, and add README review guidance. They do not change runtime behavior. | **NOT_APPLICABLE** to source integration. Keep local agent instructions and historical qualification docs authoritative; review end-user docs separately if adopting related features. |
| #352/#353/#355/#356/#364/#377/#378/#419/#437/#449/#466 build, package and release changes | Upstream prepares 0.3.0-rc.3/0.3.0/0.3.1 releases, waits for npm metadata, deduplicates npm native payloads, documents package scripts, adds standalone installers, changes Linux build images, changes ONNX Runtime archive host while keeping the pinned SHA, supports newer Cargo CUDA fallback metadata, and caches PDFium SDK artifacts. | **DEFER_UNQUALIFIED** as a separate packaging integration; release/version promotion is **NOT_APPLICABLE**. Validate local release/installer contracts and artifact hash behavior before adopting; no release action is authorized. |

## Verification state and next work

- Source/history audit and remote fetch are complete. Both the audit-start SHA and current maintained `main` SHA have rollback refs. The upstream first-parent range contains 64 PR-bearing commits, and every PR has a ledger disposition; this establishes audit coverage, not executable qualification.

| Arm | Revision | Verification state |
|---|---|---|
| A — maintained local | `main` `6cf0ff60c2279bc542da39f3136ebf964db4b408`; test attempts used source-equivalent `7af88135e62a6221447abe5aa17c8c7642515465` | Attempt 1 stopped at two stale `ContextItem` fixtures. Attempt 2 passed 6 CLI unit tests, then auth integration passed 2/10 and failed 8 on the symlinked home path. See the baseline receipt below. |
| B — upstream | `upstream/main` `587240d377bc00c82fca0a9bf91e9b4352c123e3` | No build or tests run. |
| C — integrated candidate | `work/upstream-audit-candidate-20261201` at `d389451d4c265975dc8a77441d4455b9585d2f3c`, based on `main` `6cf0ff60` | Nine focused tests passed across engine and watcher changes; daemon build was interrupted before tests at the disk abort threshold. Installer tests and full relevant suites remain pending. |

- Candidate C contains upstream #358, #396, #451, #456, #380 and #381; a generic #478 cache/cancellation port; Qwen endpoint/reqwest-URL redaction; and two test-only fixture corrections. It changes 21 Rust files (+1,143/−37), with no Cargo dependency/lockfile, index schema, default model/device, ranking, public API, runtime configuration, installed binary or live-index change. `cargo fmt --all -- --check` and `git diff --check` pass.
- Candidate C focused coverage: downloader cache preflight/cancellation 3/3; Qwen public error-report redaction 1/1; Model2Vec token-limit regression 1/1; watcher queue unit coverage 3/3; Linux watcher reconciliation integration 1/1. Receipt: `/home/masis/src/zvec-grep-upstream-audit-20261201/.tmp/receipts/C-focused-tests-20261201.md`, SHA-256 `98ad39b29b4a6d2f8b474c240d7562549cc66ead369777fc1a1be8dc89e66e89`. A first candidate compile found an upstream-only test client name; it was corrected to local `reqwest::Client`, then the affected tests passed.
- The A auth failure is consistent with the required scratch location: `TMPDIR` under candidate `.tmp` puts test fixtures beneath `/home/masis`; CLI workspace discovery walks ancestors to `/home/masis/.zvec-grep`, and the existing filesystem guard rejects that symlink. The test was not rerun from another location, and the guard was not weakened.
- The C daemon status build was interrupted before test execution when disk showed 8.1 GB free; subsequent `df -h` snapshots showed 7.0 and 6.9 GB free. `.tmp/target-A` now measures 16 GB. Installer tests were not started. Peak RSS and CPU user/system time were not captured.
- The scoped `cargo clean --target-dir .../.tmp/target-A` was refused earlier with exit 101 because `CACHEDIR.TAG` is missing/invalid; no files were deleted, no marker was created, and the cleanup was not retried. The user is freeing disk space in parallel. Further builds resume only after a new resource check shows sufficient headroom above the 8 GB abort threshold.
- Independent adversarial review, full A/B/C test parity, A/B/C performance or retrieval-quality comparison, and post-merge verification remain **NOT MEASURED**. No paired product or resource improvement claim is supported. The Qwen report test verifies sanitization in the serialized engine message; cross-principal exposure is still not established.
- Search quality, indexing cost, CPU/RAM/disk, agent-call count and delivered-context impact remain unmeasured. The selected changes target token-limit correctness, watcher reliability, status concurrency, installer resilience and error privacy; overall product superiority is not yet demonstrated.
- The dirty `main` worktree and the existing RAG experiment worktree remain untouched. Candidate C is isolated and unpushed. No production daemon, installed binary/native library, runtime setting or live index changed; no release or rollout occurred.
- If a candidate integration is later merged, rollback with `git revert` of its bounded commits; do not reset current `main`, whose pre-existing dirty files are not captured by rollback refs. No candidate commit has been promoted.

### A baseline preflight attempts

- Toolchain: `rustc 1.98.1`, `cargo 1.98.1`. Existing ORT runtime: `/home/masis/.cache/zvec-grep/rag-answerability-20261128/port/lib/libonnxruntime.so.1`, SHA-256 `3c8181b339025dd18899916357e74290029722e1d5a5778b4071a733f813420d`.
- A attempt 1: `cargo test --locked --offline -p zg-engine -p zg-host-native -p zg-daemon -p zg-transport-mcp -p zg-cli -p zg --all-targets`; exit 101 while compiling `zg-cli` tests. Two existing `ContextItem` fixtures omit `file_sha256` and `fragment_id` (`rust/crates/zg-cli/src/path_lookup.rs:438`, `render.rs:985`). Candidate-only test fixtures now initialize both fields as `None`; no production code changed for this repair.
- A attempt 2 omitted `zg-cli` tests but included the `zg` package. The `zg` binary unit suite passed 6/6; `tests/auth.rs` passed 2/10 and failed 8 because workspace discovery climbed from a TempDir under candidate `.tmp` to `/home/masis/.zvec-grep`, a symlink rejected by the filesystem guard. This is consistent with the mandated `TMPDIR` placement; it was not rerun from another location and the guard was not weakened.
- Both attempts used offline Cargo, `ORT_DYLIB_PATH` above, and task scratch in the candidate `.tmp`. At the time, `target-A` measured 14 GB and free disk ranged from 3.4 to 8.9 GB. Receipt: `/home/masis/src/zvec-grep-upstream-audit-20261201/.tmp/receipts/A-baseline-attempts-20261201.md`, SHA-256 `da6a0b6b8a6aa16ca3260ee8c4eee8503d927c6e8b38b50ead0a2378a0911b9f`. The later 16 GB target size and current free-space readings are recorded in the C receipt. Cargo's scoped clean was refused because `CACHEDIR.TAG` is missing/invalid; it deleted nothing and was not retried.

## Provisional A–H deliverable — reopen after qualification

### A. Executive verdict

**BLOCKED.** Candidate C has nine focused passing tests and contains bounded reliability/correctness/security ports. The mission is not complete: A/B/C parity, installer/daemon suites, and independent adversarial review are pending, so no candidate changes have passed the merge gates and no overall product-superiority claim is supported.

### B. Git state

- Original/current maintained SHA: `main` `6cf0ff60c2279bc542da39f3136ebf964db4b408`.
- Upstream SHA: `587240d377bc00c82fca0a9bf91e9b4352c123e3`; merge base `e1f93d257800f8626eb877eaf45573518076ab65`.
- Candidate branch: `work/upstream-audit-candidate-20261201`, HEAD `d389451d4c265975dc8a77441d4455b9585d2f3c`, based on current `main`.
- Rollback refs: `rollback/pre-upstream-audit-20261201-main`, `rollback/pre-upstream-candidate-20261201-main`, and `rollback/pre-upstream-reconcile-20261201-main`.
- Maintained `main` and the separate RAG experiment worktree remain dirty and preserved. Candidate source commits are local and unpushed; no merge commit exists.

### C. Architectural comparison

The detailed local/upstream search pipeline comparison is above. Candidate C does not replace the local scan, extraction, manifest, cache-identity, publication, FTS, ranking, context, storage-schema, or public API architecture. It applies narrow changes to Model2Vec tokenization, watcher event admission, daemon status/manual-index synchronization, installer JSONC handling, artifact cache fallback, and Qwen diagnostics. Upstream graph/PDF/runtime/model architecture remains deferred.

### D. Decision ledger

- Candidate C includes #358, #396, #451, #456, #380 and #381, plus generic cache/cancellation behavior from #478 and Qwen endpoint redaction.
- Local FTS behavior, C# extraction, no-op/publication rules, content-addressed reuse, model/device identity, CPU default and existing index schema remain unchanged.
- #360 schema generation and #370 broad HTTP-client changes are deferred. Graph, PDF, arbitrary HTTP models, default/model/device changes, ranking changes, and persisted `Skipped` state remain deferred or owner-decision items as recorded in the ledger.

### E. Verification evidence

- Candidate C: nine focused tests passed; `cargo fmt --all -- --check` and `git diff --check` passed. Receipt and SHA-256 are recorded above.
- A: first attempt failed at stale CLI test fixtures; second passed 6 binary unit tests and 2/10 auth integration tests, with eight fixture-path symlink failures. B: no tests run. C daemon compilation was interrupted before tests; installer tests were not run.
- No A/B/C benchmark, retrieval-quality, indexing-cost, CPU/RAM/disk, delivered-context, or agent-call comparison was measured. Peak RSS and CPU user/system time are unavailable.
- Residual verification risks: full package coverage, install lifecycle, daemon concurrency/freshness, complete Qwen-to-MCP integration, and an independent review remain open.

### F. Product impact

No measured search-quality, indexing-cost, resource, agent-call, or delivered-context improvement is established. The focused tests support specific behavior in cache fallback, Qwen error redaction, token-limit enforcement, and watcher queue handling. Overall correctness/reliability impact remains provisional until the daemon and installer tests and final adversarial review pass.

### G. Runtime isolation and rollback

No production binary/native library, daemon, runtime setting, or live workspace index changed. No release, rollout, or push occurred. Candidate changes remain on the isolated branch; if later promoted, revert its bounded integration commits with `git revert`. Do not reset `main`, which contains pre-existing uncommitted work not captured by the rollback refs.

### H. Future upstream synchronization

The audit is pinned to upstream `587240d377bc00c82fca0a9bf91e9b4352c123e3`; all 64 upstream PR commits have ledger entries. Future review can start from that SHA and the dispositions above. Reopen deferred groups only when their specific compatibility, privacy, schema, resource, or product decisions are qualified.

## Active audit update — 2026-12-02

This update supersedes the earlier checkpoint's test-status and candidate-HEAD statements; the mission and merge gates remain open. Maintained `main` was observed at `b8c5b6ebab87a3549520aea1d280480afc93819a`; candidate `work/upstream-audit-candidate-20261201` is at `b8397e12e390aae1e6578ea69b08433dd6aa4e74`, and audited upstream is `587240d377bc00c82fca0a9bf91e9b4352c123e3`. The committed Rust source under `rust/crates` has no changes between candidate base `6cf0ff60` and this main HEAD; main's pre-existing uncommitted storage changes are separate and must be preserved and reconciled.

A full A all-target serial run passed with the recorded main dirty-storage overlay and fixture overlays (`A-full-all-targets-current-main-dirty-serial.log`). B upstream relevant packages passed in split runs with test-only workspace fixture overlays, including engine all-targets, daemon/CLI, host/MCP, lifecycle, standalone and upgrade; those overlays are saved as `B-test-fixture-overlays.patch`. C relevant packages passed across a full serial run and focused reruns after fixture corrections; it was not one uninterrupted all-target green invocation. Candidate daemon subsequently passed 140/140 after adding the flush-failure regression. All receipts are under `/home/masis/src/zvec-grep-upstream-audit-20261201/.tmp/receipts/`; their hash manifest is in the parent `.tmp/receipts.sha256` and must be refreshed after further receipts.

Qwen transport redaction has a baseline negative control showing endpoint path/query in A's public engine report and a passing focused C regression. The same-agent differential review and limitations are in `C-qwen-differential-review.md`. The watcher/daemon review and its failure-path follow-up are in `C-watcher-daemon-review.md`; a failed post-index flush leaves runtime unreconciled in the tested case while the completed manual job is returned.

**Revised disposition for upstream #358 Model2Vec tokenizer change: DEFER_UNQUALIFIED for promotion.** Candidate's tokenizer change affects embeddings above the old serialized limit. Backend build identity changes protect content-addressed vector reuse when a fragment is processed, but the clean-scan hit is decided without that identity and unchanged files can stay indexed. Existing long-input vectors could therefore coexist with newly generated vectors under a different preprocessing function. An actual mixed-generation upgrade and its retrieval/resource impact have not been measured. No schema or migration change is authorized by this mission; resolve compatibility and obtain required authorization before promotion. Details: `C-model2vec-cache-review.md`.

No candidate has been merged into main. Full candidate adversarial review, reconciliation with the dirty storage work, qualification of any affected performance or retrieval claims, and post-merge checks remain open. Correctness tests do not establish A/B/C performance or retrieval-quality improvement. Do not treat missing measurements as PASS.

### Independent integration candidate

A separate branch, `work/upstream-independent-20261202` at `007c760a5b161b310260e943c90fe694a91c7660`, starts from maintained main `b8c5b6ebab87a3549520aea1d280480afc93819a`. It ports upstream #396, #451, #456, #380 and #381 and fixture-only test corrections. The earlier candidate and the selective D candidate remain preserved. The independent branch has no committed diff in `src/models`, `build.rs`, Cargo.lock, llama native, indexed-search, indexing or storage paths relative to main, so it does not change the backend build-hash inputs or retrieval/indexing algorithms. Qwen and cache fixes remain on D pending the E2 resource qualification; Model2Vec remains deferred for index-compatibility qualification.

Full all-target serial verification of this branch with a copy of main's uncommitted storage overlay is in progress, receipt `E-independent-with-main-storage-all-targets.log`. The overlay matches the recorded A overlay hashes and exists only in the candidate worktree. It must be removed from the candidate after the run, without modifying main. The current test session is 37681. Installer review is recorded in `D-installer-review.md`. No merge or production action has occurred.

### Independent review and fixture qualification — 2026-12-02

An independent reviewer confirmed that fixture commits `b2a2af9e`, `664d09a5`, and parts of `6e5a2212` create `.zvec-grep/manifest.json` before executing tests and replace assertions that the metadata directory is absent with narrower assertions that the index and authorization file are absent. These fixtures do not establish the original clean-workspace/no-metadata side-effect invariant. They must not be promoted as a substitute for the original coverage. The A/B/E passing results using such fixture overlays are qualified accordingly; they do not prove the omitted invariant. Construct a clean selective candidate without those commits or redesign the test isolation while retaining the original assertions. The five-port candidate at `007c760a` remains a review and test artifact, not a merge-ready tree. Independent review of the installer ports is ongoing. The current E all-target run with the preserved dirty-storage overlay continues in session 37681; do not modify its source until it finishes. No merge has occurred.

Independent installer review found an ownership blocker for #380: the semantic ownership check uses the last duplicate JSON object key (serde), while the range-preserving JSONC editor selects the first. Duplicate `mcpServers` or server keys can therefore make a managed-entry check authorize editing or deleting a different unmanaged entry; parsing the edited output does not prevent this. Upgrade has additional JSONC editing paths that must be checked. Defer #380 until duplicate-key ambiguity is rejected consistently before install, uninstall and upgrade, with focused regression tests. #381 is independently scoped; the reviewer found no comparable issue in its directory skip, subject to qualification and final merge gates. Cursor trailing-comma support is not established.

Independent watcher/daemon review found #456 has an unqualified availability risk: manual-index completion now awaits a watcher flush whose acknowledgement depends on draining the raw queue, followed by settling jobs; continuous actionable events can delay completion indefinitely and no new timeout/cancellation bound was demonstrated. The prior path also waited for root idle, but did not include this raw-queue barrier. A bounded continuous-event/cancellation test and relevant A/B measurements, or a qualified bounded design, are needed before promotion. Reviewer did not identify an additional lost-event issue in #396 or new lock inversion in #451, but their affected resource behavior still needs qualification. No performance conclusion is inferred from correctness tests.

Further independent review notes that #456 holds the watcher mutex during `flush_pending`, while watcher closure needs the same mutex before cancellation. A perpetually nonempty event queue could therefore also delay closure; this is a source-level liveness concern, not a reproduced deadlock. #451 serializes status scans per workspace and could raise burst tail latency; that A/B measurement is not yet available. The tested flush-error path leaves the runtime unreconciled but returns the completed manual job; no downstream public-call guarantee was demonstrated.

For isolated qualification of #381, a source snapshot was exported from `b8c5b6eb` under the main worktree `.tmp/upstream-381-validation`, with only the #381 patch and an exact copy of the existing dirty storage overlay applied. It is not a Git worktree and does not alter the maintained tree. The isolated test is pending; do not infer full candidate qualification from the earlier test of #381 within E.

### First qualified selective integration — 2026-12-02

Upstream #381 alone was integrated into maintained `main` as `a1bc173a` after independent source review. The original current head is preserved by `rollback/pre-upstream-381-20261202` at `b8c5b6ebab87a3549520aea1d280480afc93819a`. The isolated snapshot containing only #381 and the identical uncommitted storage overlay passed `cargo test --locked --offline -p zg --test upgrade_installed -- --test-threads=1` (24/24); receipt `.tmp/upstream-381-upgrade-suite.log`, SHA-256 `12ff5fd7c2f08d1bb25bba75be2b808ceac321b76fd5d8dfc8f12a3f507922a1`. The focused directory test also passed; receipt `.tmp/upstream-381-focused.log`, SHA-256 `fb2d2d1a9b9a43d0ce0c2e132818866cdd7cf64c21e34f3fc1453f71c5057295`. Main's two changed files and three dirty storage files were byte-compared against that snapshot after cherry-pick. A post-merge run on main is in progress, session 79160. No push, release, runtime or live-index action was performed.

E's full all-target run with the copied main storage overlay completed successfully; receipt `E-independent-with-main-storage-all-targets.log` SHA-256 `33ea9a90a5ae0e9e1c1d6e420f820e2c337c8d929d8cdcb720360b09c074b885`. This result does not reinstate the clean-workspace assertions lost to fixture changes. The exact copied overlay was verified and removed from E after the run; main's original dirty storage remains intact. Work continues on branch `work/upstream-jsonc-safe-20261202` from E to reproduce and fix the independent review's duplicate-key issue. Candidate fixture weakenings and the watcher/daemon liveness and resource gaps still prevent treating E as merge-ready.

Post-merge `main` verification for #381 completed: `cargo test --locked --offline -p zg --test upgrade_installed -- --test-threads=1`, 24 passed, 0 failed. Receipt `.tmp/upstream-381-postmerge.log`, SHA-256 `ac7d63a8a6e264a03fe183c5628640824f752cd8a2046dc595fcc345ae611aee`. Maintained HEAD `a1bc173a11d64150678f4894e380a7a1400e243e`; main storage overlay remains byte-identical to the tested copy. Verdict so far is PARTIALLY_MERGED, not mission complete.

JSONC follow-up is in progress on `work/upstream-jsonc-safe-20261202`. The pre-fix regression exited 101 because Cursor install returned success for duplicate `zvec_grep` keys; receipt `.tmp/jsonc-duplicate-before.log`, SHA-256 `a6bb85719c3d16c4aa82b5b3b9eb30e1f480906955456def02bdd857605e8fff`. A separate isolated invocation also observed install overwrite the first unmanaged entry and uninstall remove that first entry. A reviewed trial patch validates decoded duplicate keys recursively after JSON syntax validation before JSONC ownership/no-op decisions and the upgrade JSON path. This fails closed on duplicates anywhere in a parsed configuration, including unrelated nested keys; that compatibility impact requires evaluation. Negative and positive regression tests and install/upgrade suites are running in session 97806. This patch is uncommitted and not merged; candidate E's fixture weaknesses still apply. The main tree remains at `a1bc173a`, except for its preserved pre-existing uncommitted work and this audit report.

## Merge register and measurement log — 2026-12-02

Status values: **MERGED** (in `main`), **VERIFIED_UNMERGED** (branch, evidence recorded),
**PENDING_MEASUREMENT**, **DEFERRED** (reason recorded), **NOT_APPLICABLE** (measured or structurally absent),
**SKIPPED** (fork already covers it). Measurements below were taken on 2026-12-02 after freeing
62 GB of task build cache (receipt `.tmp/receipts/CLEANUP-targets-20261202.md`).

### A. Already in `main`

| Upstream | What the change is | Evidence | Status |
|---|---|---|---|
| #381 | `--install` ignores directory dotenv candidates | `a1bc173a`; `-p zg --test upgrade_installed` 24/24 post-merge (`.tmp/upstream-381-postmerge.log`) | MERGED |

### B. Ported on `work/upstream-jsonc-safe-20261202` (HEAD `ae1a9119`, extended to `481721d2`), not merged

| Upstream | What the change is | Evidence | Status |
|---|---|---|---|
| #396 | filter watcher access events before queueing | 3 unit + 1 integration test (E receipts) | VERIFIED_UNMERGED |
| #451 | serialize workspace status inspections | focused test only | VERIFIED_UNMERGED, burst latency PENDING_MEASUREMENT |
| #456 | drain buffered watcher changes before manual-index return | focused + failure-path test | VERIFIED_UNMERGED, liveness PENDING_MEASUREMENT |
| #380 | accept JSONC in editor MCP configs | `ae1a9119` adds duplicate-key rejection at both parse entry points; `tests/install.rs` 21/21, `tests/upgrade_installed.rs` 26/26, `zg-cli --lib` 182/182 (`.tmp/jsonc-verify-20261202.log`, sha256 `1cdc3d5d369f…`; receipt `.tmp/receipts/F-jsonc-duplicate-keys-verified-20261202.md`) | VERIFIED_UNMERGED |
| local fix (from #465's split) | binary content becomes a `binary` skip instead of a failed, retried file; `MalformedBom` stays a failure | `99be2e18`; fixture 2 failed → 1, retried 2 → 1 (`.tmp/receipts/G-binary-skip-20261202.md`) | superseded by `f4fded2e` |
| local fix (full #465 semantics) | skip is **persisted** with its snapshot: `FileIndexStatus::Skipped { reason }`, file-codec `skipped` row, `mark_file_skipped`, diff keeps a matching skipped path unchanged, `pending_files`/declaration coverage exclude it | `f4fded2e`; second pass 0 added / 0 retried / 2 unchanged / 0 new embeddings, coverage 50% → 100%, text rewrite re-indexes, binary rewrite settles again; engine lib 785, index suites 43, CLI 48, workspace check + fmt clean, malformed BOM stays a retried failure, zg server_lifecycle 36 / config 12 (`.tmp/receipts/I-persisted-skip-20261202.md`) | VERIFIED_UNMERGED |
| local fix (unreadable index) | a stored index that can no longer be opened is rebuilt instead of failing every later pass or falsely succeeding | `ed973f6f`; the four measured cases are in §C5 (`.tmp/receipts/J-corruption-recovery-20261202.md`) | VERIFIED_UNMERGED |
| local fix (table verification) | `verify_storage` reads one row set per table (`files.list()`, `directories.load()`) before fragment verification, so a damaged table is caught before it is used | `481721d2`; with `index/files/*/scalar.0.ipc` truncated, `--status` exits 1 with `ZG.ENGINE.STORAGE_FAILURE … Invalid: File is too small: 0`, `--index` rebuilds (300 added / 420 entities) and returns to 100%; new test `damaged_files_table_is_detected_before_it_is_used`; see §C6 (`.tmp/receipts/J-corruption-recovery-20261202.md`) | VERIFIED_UNMERGED |
| #358 | Model2Vec catalog token limits | affects vectors above the old serialized limit; clean-scan reuse is decided without backend identity | DEFERRED (embedding identity) |
| fixture commits `b2a2af9e`, `664d09a5`, `dd6dcf4f`, `6e5a2212` | create `.zvec-grep/manifest.json` before tests; replace "metadata dir absent" assertions with narrower ones | independent reviewer finding in this audit | NOT promoted as coverage; only 3 files overlap the RAG branch and they are `#[cfg(test)]` fixtures |

### C. Measured today

Artifact paths under `.tmp/` below refer to the candidate worktree
`/home/masis/src/zvec-grep-upstream-audit-20261201/.tmp/` unless stated otherwise; the full method and
raw numbers are also in `.tmp/receipts/MEASUREMENTS-20261202.md`.

#### C1. Format detection — #394 (text fallback for unknown suffixes) + #405 (uv shebangs)

Method: fork `FileFormat::from_path` (real code, temporary in-crate test, reverted afterwards) over four
corpora, then the upstream #394 predicate (readable, non-empty 1 KiB header, no control characters)
applied to every file the fork currently classifies `Unknown`. Artifact
`.tmp/format-coverage-20261202.tsv`, sha256 `8940d542a393…`.

| Corpus | Files | Currently skipped | Newly indexable | Bytes added | Corpus size | Delta |
|---|---|---|---|---|---|---|
| `e18-metadata-lite-20261129/rust-corpus` (clap snapshot) | 633 | 101 | **100** | 121,265 | 36.2 MB | +15.8% files, +0.34% bytes |
| `e18-metadata-lite-20261129/csharp-corpus` | 826 | 4 | **4** | 507,943 | 89.5 MB | +0.48% files, +0.57% bytes |
| `h3r10-index-fix-20261127/corpus-v2` | 633 | 101 | 100 (byte-identical copy of the rust corpus) | — | — | excluded as duplicate |
| `evidence-fresh-pilot-20261202/source` (itsdangerous, 12 gold cases) | 50 | 1 (empty file, 0 B) | **0** | 0 | — | +0% |

Total over the two measured corpora: **104 files (+7.13% of 1,459), +629,208 B (+0.50% of 125.7 MB)**.
Composition: `.stderr` 36, `.roff` 31, `.elvish` 15, `.nu` 10, extensionless 4, `.csproj` 3, `.elv` 2,
`.cff` 1, `.inputrc` 1, `.CS` 1 — i.e. test snapshot fixtures, man pages and project files.
Gold intersection: **0**. In the only corpus with published gold coordinates (fresh pilot) nothing new
becomes indexable; no case file with gold paths was available for the two snapshot corpora, so that
intersection was not computed for them.

Verdict: **DEFERRED, no measured gain.** The mechanism adds 7.1% more files but 0.5% more bytes, all of it
distractor material (`.stderr` snapshots resemble expected output), and covers no gold owner in the one
corpus where gold is published. Take it only behind an opt-in flag, and measure retrieval before enabling.
Separate genuine defect found while measuring: `BaseData.CS` is skipped because catalog extension matching
is case-sensitive while upstream is not — a targeted fix that does not need #394.

#### C2. #465 ("stop failing a file for records that name nothing")

Method: real `zg` binary (direct mode) over purpose-built workspaces, 4 files then an A/B pair.

| Fixture | Observed |
|---|---|
| `a.js` = `const x = require("");` | 1 scanned, 1 added, **0 failed**, 1 entity — no file failure |
| `a.js` + `helper.js` with `require("./helper")` | 2 scanned, 2 added, 0 failed, 2 entities |
| empty `b.md` | skipped `empty` (already handled) |
| extensionless `#!/usr/bin/env -S uv run --script` | skipped `unsupported` (this is the #405 gap, not #465) |

Interpretation: `main` does contain the storage-side validation (`storage/graph/mod.rs:130`,
`"ID or reference name is empty"`) but it has no import-edge extraction that could feed an empty
reference, so the upstream failure mode is **not reachable in the fork** — NOT_APPLICABLE for that half.
The other half of #465 (partial index semantics for skipped content, `pipeline.rs` +552, codec changes)
is PENDING_MEASUREMENT; its measurement harness is upstream's own `tests/index_skipped_content.rs`
(207 lines) plus `tests/index_empty_names.rs` (125 lines), which must be ported as the test, not as the fix.

#### C4. Crash recovery — #409 / #407 (measured, defect reproduced)

Method: 300-file workspace, `setsid` + `kill -9 -$PG` at fixed delays, then `--status` and a plain
`--index`. Receipt `.tmp/receipts/H-crash-recovery-20261202.md`. A first attempt was discarded because
`kill -9 $!` on `cd … && cmd &` kills the subshell and leaves `zg` running (it completed normally).

| Kill point | Index after kill | Status after | Next `--index` |
|---|---|---|---|
| initial build, 1.5/2.5/3.5/4.5 s | absent (`temp/new` staged) | `Unavailable (index not configured)` | clean rebuild, 300/300, 0 failed |
| incremental, 2.0 s | 8.0 MB | 80% `(needs update)` | 60 modified / 240 unchanged — recovers |
| incremental, 3.0 s | 12 MB | 80% `(needs update)` | 60 modified / 240 unchanged — recovers |
| **incremental, 3.8 s (Optimizing)** | 15 MB | 100% `(storage unavailable)`, `Health native storage unavailable` | **`ZG.ENGINE.STORAGE_FAILURE`: `zvec open collection …/fragments_bf8b: Failed to open scalar indexer`** |

Findings: the initial build is staged in `.zvec-grep/temp/new` and published atomically, so a crash
leaves no index and the next run rebuilds — no defect. The incremental path mutates `index/` in place;
a kill during optimize leaves a collection that cannot be reopened, and **every later `--index` fails
until `--rebuild`** (measured: 300 added, 480 entities, status back to 100%). Status reports
`storage unavailable`, so the failure is detectable rather than silent, but it needs a manual rebuild.

Consequence for this merge: #409 is now the second item with a reproduced defect behind it (after the
binary-skip fix), and it is the only one whose fix route carries a dependency bump on a storage layer
the fork rewrote. Routes, with the measured trade-offs, are recorded in §D.

#### C5. Recovery fixed without porting #409 — measured

Route taken: fork-native self-heal, not the dependency bump. Before the fix a truncated collection gave
**exit 0 with `0 scanned` and "No indexable files were found"** (false success; `--status` said
`storage unavailable`), and the crash shape failed every later `--index` until `--rebuild`. After the fix
(`ed973f6f`): `is_unusable_index` classifies native open failures by shape and excludes environmental
causes; `stored_index_unusable` probes an enabled index read-only before the clean-scan decision, then
invalidates the clean-scan cache, rebuilds and warns.

| Case | Result after fix |
|---|---|
| truncated `scalar.*.ipc` (`Invalid: File is too small: 0`) | WARN → rebuild 300 added / 420 entities, exit 0, status 100% |
| truncated SST (`recovery idmap failed`) | rebuild 300 added / 360 entities, status 100% |
| pass after recovery | `0 added, 300 unchanged` — no rebuild loop |
| healthy index | untouched, no warning |

Verified: workspace check + fmt clean, engine lib 785, engine integration suites, `zg` config/server_lifecycle/
implicit_index, plus `tests/index_corruption_recovery.rs`. Cost stated: recovery is a full re-embed.
Still unported: `#409` (WAL) and staged publish for incremental updates — the incremental write remains
non-atomic, it now heals instead of bricking. Receipt `.tmp/receipts/J-corruption-recovery-20261202.md`.

#### C6. Verify every table before trusting a stored index

Method: 300-file index, `index/files/*/scalar.0.ipc` truncated, then `--status` and a plain `--index`.
Receipt `.tmp/receipts/J-corruption-recovery-20261202.md` (addendum).

Finding: opening a collection reads only native metadata, so fragment verification alone accepted a store
whose files table could not be read — `--status` reported a plausible status for it. `481721d2` reads one
row set per table (`files.list()`, `directories.load()`) before the existing fragment verification.

| Case | Result after the change |
|---|---|
| `--status`, `index/files/*/scalar.0.ipc` truncated | **exit 1**, `ZG.ENGINE.STORAGE_FAILURE: zvec open collection …/index/files: … Invalid: File is too small: 0` (previously a plausible status could be reported) |
| `--index`, same state | WARN → rebuild 300 added / 420 entities, status back to 100% |

Residual, recorded not hidden: this is a per-table row-set read, not a payload scan. An entity row that
opens but fails on fetch is still only detected when it is fetched; no full payload scan is attempted.
New test `damaged_files_table_is_detected_before_it_is_used`.

#### C3. Environment trap (found while measuring, cost 20 false test failures)

The invoking shell exports `ZVEC_GREP_OBSERVABILITY_HOME`, `ZVEC_GREP_OBSERVABILITY_MODE=research`,
`ZVEC_GREP_OBSERVABILITY_CAPTURE=metadata`, `ZVEC_PI_OBSERVABILITY=1`. Any `zg` invocation from that shell
fails with `ZG.OBSERVABILITY.CONFIG` (tests) or `ZG.OBSERVABILITY.CONFIG_MISMATCH` (CLI against a running
daemon). Rule: run these suites with `env -u …` for those four variables, and use `--mode direct` for CLI
fixtures. Evidence: `.tmp/jsonc-verify-20261202-envdefect.log`, sha256 `def9d83c01d2…`.

#### C7. Status burst latency — #451 measured (A/B)

Isolated daemon (`--listen 127.0.0.1:799x`, isolated HOME); 300-file warm index; whole-burst wall time.
The first attempt was discarded: `zg --server` defaults to a fixed `127.0.0.1:7999`, which the operator's
daemon already owns, so those numbers measured the wrong process.

| Concurrent status | main (no #451) | branch (#451) |
|---|---|---|
| 1 | 182–226 ms | 206–250 ms |
| 8 | 227–271 ms | 1457–1654 ms |
| 32 | 675–721 ms | 5101–5958 ms |

#451 serializes inspections per workspace: ~10% on the single-request path, **~8× on a 32-request burst**.
Cheap improvement available without giving up the serialization: coalesce in-flight inspections
(single-flight per workspace) so N waiters share one scan.

#### C8. Indexing bottleneck audit — main vs merged ports

Same corpora, cold index, two runs each (branch HEAD `481721d2`, main binary with its dirty storage overlay):

| Corpus | files | entities | main | branch |
|---|---|---|---|---|
| rust (clap) | 496 | 6,560 | 24.25 / 18.11 s | 22.84 / 20.83 s |
| csharp (HRIS) | 822 | 15,045 | 49.25 / 49.98 s | 51.16 / 49.99 s |

No merge regression (inside noise). Stage profile (branch): `index_embedding` dominant (30.7 s rust /
77.4 s csharp, summed across concurrent workers), `index_commit` 27–30% of wall, `index_prepare` 16%,
`index_optimize` 9–12% with a single-threaded fragment tail. Main already had this profile; the merge did
not add a bottleneck. Receipt `.tmp/receipts/K-status-latency-and-index-bottleneck-20261202.md`.

#### C7–C9 and #456 liveness live in `ENGINE-PERF-20261202.md`

Consolidated record (wall time, CPU, peak RSS, stage profile, status burst, liveness matrix, ranked
levers, instrumentation gap): `ENGINE-PERF-20261202.md`. The summaries in C7–C9 below are kept.

#### C9. Resource A/B and optimisation candidates

`/usr/bin/time -v`, csharp corpus, one cold index each (host load 3.0–4.0, 5.7 GB available):

| Binary | wall | user | sys | %CPU | peak RSS |
|---|---|---|---|---|---|
| main | 48.59 s | 90.86 s | 1.73 s | 190% | ≈757 MB |
| branch `481721d2` | 47.93 s | 90.46 s | 1.54 s | 191% | ≈756 MB |

No CPU or memory regression (<0.5%). ~190% CPU on a 15 GB host confirms the pipeline is embedding-bound,
not machine-bound. Ranked levers: embedding concurrency/batch (dominant term); commit batching (27–30% of
wall); the single-threaded fragment optimize tail (2.4–5.0 s); prepare (16%); and single-flight status
coalescing after #451. Instrumentation gap: `Index diagnostics` carries wall timings only — no thread CPU
time, no RSS, and `prepare`/`commit` are single buckets. Receipt §"Resource A/B" in
`.tmp/receipts/K-status-latency-and-index-bottleneck-20261202.md`.

### D. PENDING_MEASUREMENT (design fixed, no numbers yet)

| Item | Measurement design | Why not run yet |
|---|---|---|
| #448 same-file decay for targeted functions, #447 rule-ranking scope | port onto the RAG branch, replay the frozen 240-case set, compare strict first-pack success, case-split and pack bytes; fork's `ranking/query.rs` and upstream's diverge (upstream needs `SymbolType`, `names_function_file_or_scope`, `QueryFeatures::from_queries`) | ranking is owned by the RAG rebuild; measuring in `main` measures code that will be deleted |
| #451 status burst latency | **measured (§C7)**: 32 concurrent → 5.1–6.0 s with #451 vs 0.68–0.72 s without; single request 206–250 ms vs 182–226 ms. Remaining lever: single-flight coalescing per workspace | burst cost confirmed, coalescing not implemented |
| #456 liveness | continuous actionable watcher events during a manual index, assert completion within a bound; then close the watcher with a non-empty queue | requires an event generator and an intentionally hostile fixture |
| #409 zvec 0.8.1 WAL recovery, #407 v2 index preservation | **Measured (§C4): reproduced.** Remaining decision is the fix route: (a) port #409 and re-verify on the fork's storage overlay; (b) fork-native self-heal — on `zvec open collection` failure during finalize, drop and rebuild once; (c) make the incremental update staged like the initial build (`temp/new` + publish). (b) is smallest but destroys index state automatically; (c) is the design fix; (a) is upstream's route and the riskiest for divergence. **Re-scoped 2026-12-02: not done, and no longer urgent.** `zvec-rust` is pinned `=0.8.0` in `rust/Cargo.toml`, and `0.8.1` is already in the local cargo registry (`~/.cargo/registry/src/.../zvec-rust-0.8.1`), so the bump itself is offline-feasible. Upstream #409 (`99237e58`) is 11 files / 303 insertions: on 0.8.0 a collection with an unfinished WAL fails read-only open with `FailedPrecondition` and `Collection requires WAL recovery;`, and the patch adds `recover_collection` (open, flush, close, under the exclusive storage lock) to replay it. That is a **different state** from the class measured in §C4/§C5 (`Failed to open scalar indexer`, `recovery idmap failed`, `Invalid: File is too small`), which is a partially written scalar index, not a pending WAL: #409 is complementary, not a fix for the measured class. The real fix for that class is a staged publish for incremental updates, which remains unported. | touches `storage/zvec.rs` (fork rewrote 321 lines) plus the uncommitted resource overlay; (b)/(c) are fork-native and need an explicit owner decision because both change crash behaviour; (b) has since been taken as `ed973f6f` (§C5) |
| #360 MCP output schema | diff generated schema contracts, run parity tests | needs the public-contract decision first |
| #373/#457/#413/#468/#350/#348/#411 (model catalog, HTTP models, llama 0.1.162, ORT threading) | index-time and query-time A/B on the frozen corpus, including vector-identity check | changes embedding identity and/or runtime; invalidates content-addressed reuse and the current measurement baseline |
| graph family #291/#309/#365/#273/#440/#435/#427/#404/#399 | port `extraction/graph` + storage graph tables, then measure whether evidence selection gains anything | ~5k lines with a new persisted structure; must be an explicit RAG-plan decision, not a merge side effect |
| #386 PDF (143 files, prot=59) | measure PDF extraction quality and index cost on a PDF corpus | new surface, no fork baseline; largest single upstream commit |
| #441 stage diagnostics | upstream opt-in trace vs the RAG branch's own `stage_trace.rs` | redundant: the RAG branch already implements stage tracing, so porting would duplicate |

#### Pending classification — 2026-12-02

State of every row above after the 2026-12-02 measurements. **Not blocked** means only the listed harness
work is missing; **blocked** means a decision or dependency outside this audit must come first.

| Item | Classification | Constraint / what unblocks it |
|---|---|---|
| #451 burst latency | not done, **not blocked** | daemon plus N = 1/8/32 concurrent `zg --status`, recording p50/p95/max |
| #456 liveness | not done, **not blocked** | needs an event generator and a completion bound |
| #448/#447 ranking | not done, **sequencing constraint** | measure on the RAG branch's 240-case harness, never in `main` |
| #360 MCP output schema | not done, **needs a public-contract decision** | schema parity cannot be judged before that decision |
| model family #373/#457/#413/#468/#350/#348/#411 | **blocked** on an explicit re-baseline decision | embedding identity affects content-addressed reuse and the frozen measurement baseline |
| graph family #291/#309/#365/#273/#440/#435/#427/#404/#399 | **blocked** on a product decision plus index-schema work | ~5k lines with a new persisted structure; not a merge side effect |
| #386 PDF | not started | no baseline corpus |
| #441 stage diagnostics | skipped | redundant with the RAG branch's own `stage_trace.rs` |

### E. Indexing pipeline design constraints (why wholesale import is not available)

Module inventory, `main` vs `upstream/main`:

| Capability | `main` | `upstream/main` |
|---|---|---|
| `pipelines/indexing/*` | `clean_scan`, `input_budget`, `pipeline`, `service`, `setup`, `storage`, `model_progress` | adds `graph_assembly`, `resolution`, graph resolution sweep |
| `extraction/*` | `candidate`, `chunking`, `code`, `csharp_facts`, `sql_facts`, `image`, `markdown`, `service`, `spi`, `text` | adds `graph/`, `pdf/`, `preparation`, `sectioning`, `source_map` |
| `storage/*` | entities, files, fragments, graph, store, zvec (+ fork's dirty resource overlay) | shares the same table families but with WAL recovery and codec/cursor changes |
| `domain/source/format` | extension catalog + shebang sniffing for suffixless files | reads unknown suffixes for text, uv-aware shebangs |

Consequences that decide individual items:

1. Upstream's extraction outputs (`preparation`, `sectioning`, `source_map`, graph edges) have no counterpart
   in `main`; importing a consumer (#361 excerpt ranges, #384 full entity previews) without the producer is
   not portable, and importing the producer changes every offset the RAG gold depends on.
2. Because gold is an on-disk byte offset plus a source hash, any change under `extraction/` or
   `domain/source/` must be re-frozen with new coordinates before it can be measured again.
3. Content-addressed reuse is only safe when the embedding backend identity is part of the reuse decision;
   #358 was deferred for exactly this reason and the same rule applies to #373/#457/#413.
4. One writer per structure: `main`'s dirty `storage/*` overlay is the fork's storage workstream; #409/#407
   must be evaluated on top of that overlay, never merged under it.
5. Default-off, flag-gated ports only. Any behaviour change visible without a flag needs its own
   measurement row before merge.

6. RAG depends on this engine's index, so the engine is **upstream of every RAG number**. The
   required order is: (a) freeze the engine base = `main` plus the accepted ports, (b) pass the engine
   index-contract tests, (c) re-freeze gold coordinates on the RAG corpus **once**, (d) run the RAG
   campaign, (e) never port an extraction/index-contract change in the middle of (d). The RAG lab
   (`docs/rag/evidence-unit/RUN.md`) also builds its own index with this storage layer and already
   instructs "rebuild into a new file when the workspace changes", which avoids the in-place update
   path measured in §C4.
   Practical reading of the current state: the RAG line has not re-frozen a post-upstream baseline yet
   (G0), which makes *now* the cheapest moment to decide engine-level ports, and every one of them is
   expensive after that freeze. That is the answer to "the RAG indexing follows zg-engine indexing":
   decide the engine contract first, then freeze, then measure — and treat §C4 as part of the contract,
   because an index that a crash can leave unopenable is a measurement hazard as well as an
   availability defect.

### F. Guard for future ports

Protected paths (a port may touch them only with a test-only hunk or an explicit `allow-port:` note):
`rust/crates/zg-engine/src/{extraction,storage,models,domain}/**`,
`rust/crates/zg-engine/src/pipelines/{indexing,indexed_search}/**`,
`rust/crates/zg-engine/src/{workspace/manifest.rs,api/context.rs,api/index.rs}`,
`rust/crates/zg-cli/src/{render,path_lookup,preview,status,management}.rs`.
Measured context: 229 of upstream's 505 changed files fall in this set; 43 of 67 upstream commits touch it;
the current port set touches **2** such files and both hunks are `#[cfg(test)]` fixture initialisers.
