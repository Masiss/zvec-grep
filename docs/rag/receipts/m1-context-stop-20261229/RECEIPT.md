# M1 context and stopping diagnostic receipt

**Date:** 2026-12-29  
**Branch:** `work/rag-intelligence`  
**Starting HEAD:** `adcde4bc73bbf7047429d7c7933d4bf296d24260`  
**Checkpoint commit:** `695cfccc`<br>
**Status:** deterministic engineering evidence; not product or statistical qualification.

This receipt includes a follow-up on top of `74146b1e`. The source changes in
that follow-up are not part of the original checkpoint above; the latest
verification and dogfood snapshot are recorded below.
**Follow-up implementation commit:** `d0bfe92a`.
**Acquisition policy follow-up commit:** `25975dd8`.
**Context/frontier and oracle checkpoint:** `bf482045` (`fix(rag): preserve checked leads and target priority`).

## Changes under test

- Focal-only discovery leaves the selected frontier unrestricted so a clipped focal extent can still propose its enclosing-unit read after context refresh.
- Explicit anchor entries close only on checked evidence containing the anchor terms. A same-role candidate for another anchor cannot close the entry.
- Source-cue searches are attributed to a matching live entry. Direct focal candidates must match that entry's target/anchor; non-direct candidates must match it or carry checked-source lineage from a parent serving it. Unmatched direct cues no longer launch exploratory queries or consume an unrelated entry's fairness turn. A broad direct parent skips cue expansion when the same subject/revision has a nested direct hit.
- A local lexical condition cue does not earn the Qualification role. A selected condition cue can stop further expansion on that branch, but the result keeps an `AmbiguousTarget` gap because source-text proximity does not prove applicability. Comment, quoted and Rust raw-string text is excluded from this operational cue check. An acquired but unselected cue does not close the branch.
- A selected condition cue no longer stops the loop while its selected focal candidate still has an admissible, unseen enclosing-unit read. The stopping check uses the same selected frontier, duplicate-focal policy, exact range key and request construction as structural proposal generation. The branch closes after that enclosing read is checked or no such read can be proposed.
- Purpose and object terms remain separate for behavioral witness accounting. Shared object terms alone do not close a target.
- Acquisition-context refresh reuses the selected candidate forms from result construction instead of repeating selector/origin-form analysis. Cue relevance and per-cue owner frequency are computed once per proposal pass.
- Fixed-pool dogfood replay gives both selectors the same observations, acquisition gaps, verification receipts, acquired candidates and limits, then builds and renders each result. Stage receipts distinguish acquired markers from caller-visible markers. Test-only candidate trace labels literal groups and preserves checked source-cue origins. Per-query receipts additionally distinguish verification-eligible hits, newly retained candidates, role/direct/provenance changes, full cue origin edges and exact candidate-level acquired/deliverable/delivered marker attribution.
- Acquisition completion and caller delivery use separate frontiers. Checked descendants can continue only through verified cue-line ancestry from a selected root to a live entry; the lead itself never earns witness credit. The merged same-source A→B→C fixture exercises real context refresh, and an orphaned chain stays ineligible.
- Each checked-source origin now carries the request-local `NeedEntry` index that admitted its query. Candidate lineage and descendant traversal require that same entry, so a same-role cue cannot authorize another target. The `quota → NextStep` / `audit` counterexample exercises this boundary; the existing opaque `Policy42 → DecisiveGate` chain remains valid. This is an internal contract correction and does not alter the public API.
- Context selection compares distinct live target entries by descending `NeedEntry.priority`, then weakest link authority, existing structural gain and retained-source cost. The test-only exhaustive oracle covers same-role targets, target-aspect distractors and dependency closure; it remains outside production. Exact marginal encoded-cost ranking is not yet implemented.
- Two acquisition experiments were rejected on evidence. Appending the full unresolved need/target to each FTS cue query increased requests and reduced reference-marker delivery; its captures are `.tmp/rag-acquisition-entry-query-policy.log` and `.tmp/rag-acquisition-compact-cue-policy.log`. A no-progress stop threshold reduced the reference query count from six to five but stopped before the `checked_reference` witness; that version was removed. The final policy keeps entry matching and checked lineage without that threshold.

## Corpus and method

The disposable corpus contains ten first-party Rust/Markdown source files. The test harness, witness labels and trace output are not indexed. The source files are read from local Git revision `bf482045`, and the test asserts the resulting snapshot SHA-256 `fcd0c3e951e3b9327ff55d6dda90cdc0e2aad8e694e50f460fa7da866b68773f`. Retrieval uses FTS only; the local loopback token-hash fixture is used only to build the disposable index. Measurements use the debug test binary, three warm repetitions and the existing request ceilings. The timing sequence is fixed (Core, protected equal-anchor direct discovery, adaptive), so timings are diagnostics rather than stable tails. The direct control runs all caller-anchor queries first, then checks returned hits round-robin under the same action, evidence-request, source-file and source-byte ceilings. It deduplicates exact source intervals and does not run source-derived expansions. Pending Core hit queues are held until all anchor queries complete, so transient queue memory was not measured separately. The latest capture also set `ZG_RAG_CAPTURE_CANDIDATES=1`; candidate tracing and per-query receipt collection are test-only and run outside the indexed corpus. Their instrumentation is included in these debug timings, so those timings are not compared with prior non-instrumented captures.

Work and visible output from the current run:

| Need | Core / equal-anchor direct / adaptive p50 (ms) | Queries direct → adaptive | Evidence requests direct → adaptive | Candidates direct → adaptive | Adaptive source / retained / rendered bytes | Markers direct → adaptive | Stop direct / adaptive |
|---|---:|---:|---:|---:|---:|---:|---:|
| Rust MCP cancellation and consent | 26.6 / 126.0 / 565.5 | 3 → 7 | 10 → 16 | 24 → 37 | 212,672 / 4,296 / 10,037 | 2/2 → 2/2 | `EvidenceLimit` / `EvidenceLimit` |
| Rust resident freshness | 19.0 / 96.9 / 1,283.7 | 3 → 11 | 13 → 16 | 24 → 47 | 309,346 / 9,140 / 17,695 | 1/2 → 2/2 | `NoUsefulAction` / `EvidenceLimit` |
| Rust reference trust | 28.3 / 51.7 / 2,405.3 | 1 → 6 | 8 → 16 | 8 → 20 | 211,896 / 12,213 / 16,854 | 0/2 → 2/2 | `NoUsefulAction` / `EvidenceLimit` |
| Markdown evidence instrument | 28.1 / 41.4 / 31.7 | 1 → 1 | 8 → 1 | 8 → 8 | 91,255 / 1,212 / 1,951 | 1/1 → 1/1 | `NoUsefulAction` / `NoUsefulAction` |

With the same caller input and ceilings, adaptive retrieval adds one marker group for resident and both reference-trust groups over direct discovery. MCP already delivers 2/2 markers under direct discovery, so its additional adaptive work adds no marker utility in this diagnostic. The reference-trust case is the cleanest acquisition comparison because both arms start with the same single original-need query. The direct control verifies hits round-robin, while adaptive processes each query’s hits sequentially with protected direct checks; the result is a same-envelope policy comparison, not an isolated source-cue effect. These remain literal marker outcomes, not semantic task grades. The reference-trust result remains `Partial` because checked condition text does not prove applicability; all three Rust adaptive runs remain resource-bound.

## Fixed-pool context replay

Each selector received the same acquired candidate pool, interpreted entries, observations, acquisition gaps, verification receipts and byte limits from the latest captured run. Only the selector arm varied. Both arms went through `build_result`, omission/status construction and canonical rendering before the marker grader ran.

| Need | Adaptive selector: groups / passages / retained / rendered / omitted gaps | Role-only selector: groups / passages / retained / rendered / omitted gaps |
|---|---:|---:|
| MCP cancellation and consent | 2/2 / 3 / 4,296 / 10,037 / 3 | 2/2 / 5 / 4,453 / 11,462 / 3 |
| Resident freshness | 2/2 / 6 / 9,140 / 17,695 / 2 | 2/2 / 3 / 5,447 / 12,527 / 3 |
| Reference trust | 2/2 / 5 / 12,213 / 16,854 / 1 | 0/2 / 2 / 3,656 / 8,233 / 3 |
| Markdown evidence | 1/1 / 1 / 1,212 / 1,951 / 0 | 1/1 / 1 / 1,212 / 1,951 / 0 |

The Core initial pool is recorded separately from the five candidate/output stages: checked acquired pool, context-selector input, adaptive selection, role-only selection and canonical delivery. For reference trust, both literal groups are available at checked acquisition and selector input; adaptive selection and canonical rendering retain both (2/2), while role-only selection retains neither (0/2). This localizes the former loss to selector policy rather than discovery or verification. The test-only candidate trace maps the digest-check group to a checked descendant from `EvidenceReader` and the scope/eligibility group to a checked descendant from `checked_reference`. In MCP both required groups already occur on direct candidates; the resident second group has both direct and source-cue candidates, so literal markers alone do not isolate its acquisition contribution. None of these marker receipts independently grades semantic relevance.

The grader checks exact source markers at expected paths and confirms their full passage is present in canonical output. It is a development probe, not semantic grading. The MCP/resident dogfood tasks each provide three caller anchors and apply two emphasized roles to all three subjects. Direct control is Partial at its ceiling; adaptive also remains Partial while delivering both marker groups.

## Query-dispatch attribution and stopping evidence

The fresh capture is `.tmp/rag-intelligence-query-dispatch-pinned-20261229.log`. The source snapshot is unchanged from the corpus hash above. Query counters sum to the request-level evidence and source-read counters for all four discovery runs; no evidence request or source-byte read fell outside a query dispatch in these runs. A separate caller-held continuation adds one reference check after each discovery run and is outside this per-dispatch accounting. `verification_eligible_hit_keys` means a Core hit passed path and coordinate gates before freshness verification; it is not itself evidence that a candidate was verified or retained. Candidate additions and delivered marker groups are reported at their exact source key. The literal grader still cannot establish relevance, complementarity or false-support rate.

| Need | Query dispatches / evidence requests | Marker-bearing dispatches | No-op dispatch evidence |
|---|---:|---|---|
| MCP cancellation and consent | 7 / 16 | Direct dispatches 1 and 3 include the two delivered groups. None of the four source-cue dispatches adds a required marker group. | No dispatch had zero evidence requests. Additional adaptive work changed no literal marker coverage over the equal-anchor control. |
| Resident freshness | 11 / 16 | Direct dispatches already include the freshness and daemon groups. Later source-cue dispatches include duplicate or overlapping marker-bearing candidates; marker count does not show a new independent group. | No dispatch had zero evidence requests; adaptive added candidates after both groups were already present in the pool. |
| Reference trust | 6 / 16 | `EvidenceReader` (dispatch 2, 6 checks, 92,974 source bytes) added the digest-check group. `checked_reference` (dispatch 6, 1 cached check) added the scope/eligibility group. Both reached canonical delivery. | `validate_reference_extent` (dispatch 5) returned one verification-eligible hit but used 0 evidence requests and added or changed no candidate. The next `checked_reference` dispatch still added the required second group, so a generic stop after one no-progress query would be incorrect. |
| Markdown evidence | 1 / 1 | The direct dispatch contains the single required group. | None. |

Reference trust’s other adaptive dispatches were `RetrievalReference` (3 checks, no required marker group) and `CachedSource` (1 cached check, no required marker group). These are literal-marker outcomes only; a no-marker candidate may still have useful semantic or dependency value. The acquisition path reaches both substantive groups without caller-provided helper anchors, but spends 16 checks and still reports `EvidenceLimit`. The trace therefore argues against both a one-query stall stop and a simple marker-based early stop. The next policy test must preserve the multi-hop route through intermediate candidates while charging repeated/no-change work against opportunity cost.

The entry-bound provenance change was rerun against the same pinned corpus. Adaptive delivery remained 2/2 for all Rust cases and 1/1 for Markdown; Rust requests still reached 16 evidence checks. Reference trust remained 6 queries / 16 checks. MCP used 8 queries / 16 checks versus 7 / 16 in the prior capture, so this correctness fix did not reduce current pilot work. These are debug diagnostic outcomes under test instrumentation, not product qualification.

The resident-freshness dogfood now includes a test-only negative assertion for the Technical Specification's illustrative “selection decision with a real trade-off” passage. The candidate remains in the pool, but the selector must not assign it `Qualification` or deliver it for the freshness need. The pinned three-repetition dogfood passed this assertion; it covers this known counterexample only and does not estimate a general false-support rate. Capture: `.tmp/rag-context-negative-distractor-20261229.log`.

The final source-snapshot capture is `/home/masis/src/zvec-grep-rag/.tmp/rag-intelligence-dogfood-final-20261229.log`; it adds explicit witness stages, checked acquisition-lead capture and reference-trust assertions. Cumulative requests including continuation are actions/queries/evidence checks 8/7/17 for MCP, 12/11/17 for resident freshness, 7/6/17 for reference trust and 2/1/2 for Markdown. Each adds one caller-held reference check. Warm p50s vary across same-snapshot runs, so no latency trend is claimed.

## Resource observations and limits

The latest disposable index build took 1,430,469 µs. Process-wide high-water after index construction and all dogfood requests was 204,184 KiB; process RSS after the measured run was 158,936 KiB and process physical reads were 21,700,608 bytes. These are not isolated per-request peaks, and source-byte accounting is separate from process I/O. The different cache state across same-snapshot repetitions does not establish stable latency or a safe concurrency envelope.

The current request ceilings remain the measured development envelope: 12 actions, 16 evidence requests, 8 source files, 16 MiB whole-source reads, 64 KiB intermediate text, 12 KiB retained text, 32 KiB canonical output and 1 MiB serialized MCP response. MCP/resident resource-bound results are retained as diagnostic failures for the later independent workload gate; defaults were not raised.

## Verification

- `cargo fmt --all --check` and `git diff --check` — pass.
- Retrieval filter — 27 passed, 0 failed, 1 ignored; Context Intelligence filter — 22 passed, 0 failed. Includes same-source merged A→B→C lineage, orphan-root rejection, target-priority oracle and compact dependency closure.
- Public typed Rust retrieval API reference-trust test — 1 passed.
- Full MCP library suite — 64 passed; adaptive host-wire test — 2/2 markers in one text block, 10,037 text bytes, 28,959 serialized bytes, 708.848 ms warm p50.
- Daemon direct/resident parity filter — 2 passed, including `Off`, `Background`, `Wait` and reference-verification semantics.
- Ignored Rust/Markdown dogfood — pass, three warm repetitions with candidate capture on the final ten-source snapshot in `.tmp/rag-intelligence-dogfood-final-20261229.log`.
- Query-dispatch dogfood — pass, one library test with three warm repetitions and candidate capture, source snapshot pinned to `bf482045`; exact-key attribution and per-query resource sums recorded in `.tmp/rag-intelligence-query-dispatch-pinned-20261229.log`.
- Entry-bound provenance regression and multi-hop filters — pass, 58 passed, 0 failed, 1 ignored; both `quota → NextStep` stays with its owning entry and opaque same-entry `Policy42 → DecisiveGate` remains live. Entry-bound pinned dogfood — pass, three warm repetitions; output is `.tmp/rag-entry-bound-dogfood-20261229.log`.
- Entry-bound integration gate — `cargo test -j 1 -p zg-engine --lib -- --test-threads=1`: 987 passed, 0 failed, 34 ignored; 136.30 s test time. Output is `.tmp/rag-engine-lib-entry-bound-20261229.log`.
- Public integration regression — typed Rust reference-trust API: 1 passed; MCP library suite: 64 passed; daemon direct/resident parity and reference-verification filters: 2 passed. Outputs are `.tmp/rag-public-api-entry-bound-20261229.log`, `.tmp/rag-mcp-entry-bound-20261229.log` and `.tmp/rag-daemon-entry-bound-20261229.log`. Public Rust API and MCP schemas were unchanged.
- `cargo clippy -p zg-engine -p zg-transport-mcp -p zg-daemon --all-targets --no-deps` — completed successfully. Existing repository warnings remain; no new warning points to target-priority scoring or checked acquisition-lead helpers. Output is `.tmp/rag-clippy-final-20261229.log`.

Earlier shared cleanup scratch and the copied ONNX Runtime library were kept under `/home/masis/src/zvec-grep/.tmp`; the follow-up build, test scratch and dogfood capture were kept under `/home/masis/src/zvec-grep-rag/.tmp`. The copied ONNX Runtime library used after cleanup has SHA-256 `3c8181b339025dd18899916357e74290029722e1d5a5778b4071a733f813420d`.

## Build cleanup

After confirming no build process was active and verifying the copied ONNX Runtime hash, these stale build outputs were removed:

- RAG `.tmp/rag-target` — 2,462,958,911 bytes.
- RAG `.tmp/mcp-suite-verification/target` — 3,745,337,137 bytes; its sibling test log remains.
- RAG `.tmp/cargo-target` — 20,968,184,522 bytes; the needed ONNX Runtime shared library was copied into workspace `.tmp` first.
- Workspace `.tmp/build/round11-native-source/build-native` — 1,250,820,881 bytes; the source repository and `.git` remain.

Total apparent space freed: 28,427,301,451 bytes (about 26.5 GiB). After that cleanup, `.tmp/cargo-target` was recreated for final clean verification and is now the active 11 GiB build target. The isolated native SDK, native SDK cache, source trees, logs, receipts and research assets were preserved. `/tmp` was not used or cleaned.

## Remaining gaps

- The literal marker grader is not an independent semantic judge.
- MCP and resident multi-anchor tasks improve marker coverage over the same-anchor direct control but adaptive runs remain resource-bound at 15–16 evidence requests.
- Rust/Markdown findings do not qualify C# or a generic domain.
- Host/model truncation, model tokens, retries, child work, process-tree peaks and target-concurrency limits are unmeasured.
- Windows safe-source replacement-race parity remains unqualified.
- Formal statistical qualification, deployment, merge and push remain out of scope for this receipt.
