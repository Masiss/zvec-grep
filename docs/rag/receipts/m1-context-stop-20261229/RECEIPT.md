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

## Changes under test

- Focal-only discovery leaves the selected frontier unrestricted so a clipped focal extent can still propose its enclosing-unit read after context refresh.
- Explicit anchor entries close only on checked evidence containing the anchor terms. A same-role candidate for another anchor cannot close the entry.
- Source-cue searches are attributed to a matching live entry. Direct focal candidates must match that entry's target/anchor; non-direct candidates must match it or carry checked-source lineage from a parent serving it. Unmatched direct cues no longer launch exploratory queries or consume an unrelated entry's fairness turn. A broad direct parent skips cue expansion when the same subject/revision has a nested direct hit.
- A local lexical condition cue does not earn the Qualification role. A selected condition cue can stop further expansion on that branch, but the result keeps an `AmbiguousTarget` gap because source-text proximity does not prove applicability. Comment, quoted and Rust raw-string text is excluded from this operational cue check. An acquired but unselected cue does not close the branch.
- A selected condition cue no longer stops the loop while its selected focal candidate still has an admissible, unseen enclosing-unit read. The stopping check uses the same selected frontier, duplicate-focal policy, exact range key and request construction as structural proposal generation. The branch closes after that enclosing read is checked or no such read can be proposed.
- Purpose and object terms remain separate for behavioral witness accounting. Shared object terms alone do not close a target.
- Acquisition-context refresh reuses the selected candidate forms from result construction instead of repeating selector/origin-form analysis. Cue relevance and per-cue owner frequency are computed once per proposal pass.
- Fixed-pool dogfood replay gives both selectors the same observations, acquisition gaps, verification receipts, acquired candidates and limits, then builds and renders each result. Stage receipts distinguish acquired markers from caller-visible markers.
- Two acquisition experiments were rejected on evidence. Appending the full unresolved need/target to each FTS cue query increased requests and reduced reference-marker delivery; its captures are `.tmp/rag-acquisition-entry-query-policy.log` and `.tmp/rag-acquisition-compact-cue-policy.log`. A no-progress stop threshold reduced the reference query count from six to five but stopped before the `checked_reference` witness; that version was removed. The final policy keeps entry matching and checked lineage without that threshold.

## Corpus and method

The disposable corpus contains ten first-party Rust/Markdown source files. The test harness, witness labels and trace output are not indexed. The latest source snapshot SHA-256 is `8b5a9d93db2ef21492b4737af4f5384e1cb0993065ec9f57a3389d29b6e6f1f8`. Retrieval uses FTS only; a local loopback token-hash fixture is used only to build the disposable index. Measurements use the debug test binary, three warm repetitions and the existing request ceilings. The timing sequence is fixed (Core, protected equal-anchor direct discovery, adaptive), so timings are diagnostics rather than stable tails. The direct control runs all caller-anchor queries first, then checks returned hits round-robin under the same action, evidence-request, source-file and source-byte ceilings. It deduplicates exact source intervals and does not run source-derived expansions. Pending Core hit queues are held until all anchor queries complete, so transient queue memory was not measured separately. The latest capture also set `ZG_RAG_CAPTURE_CANDIDATES=1`; this diagnostic hook is test-only and the resulting candidate trace was emitted after acquisition, outside the indexed corpus.

Work and visible output from the current run:

| Need | Core / equal-anchor direct / adaptive p50 (ms) | Queries direct → adaptive | Evidence requests direct → adaptive | Candidates direct → adaptive | Adaptive source / retained / rendered bytes | Markers direct → adaptive | Stop direct / adaptive |
|---|---:|---:|---:|---:|---:|---:|---:|
| Rust MCP cancellation and consent | 62.1 / 247.7 / 888.5 | 3 → 8 | 10 → 16 | 24 → 38 | 212,427 / 4,296 / 10,468 | 2/2 → 2/2 | `EvidenceLimit` / `EvidenceLimit` |
| Rust resident freshness | 48.8 / 209.8 / 1,918.8 | 3 → 11 | 13 → 16 | 24 → 47 | 309,101 / 9,140 / 17,695 | 1/2 → 2/2 | `NoUsefulAction` / `EvidenceLimit` |
| Rust reference trust | 59.4 / 97.4 / 2,553.7 | 1 → 6 | 8 → 16 | 8 → 20 | 211,651 / 12,213 / 16,854 | 0/2 → 2/2 | `NoUsefulAction` / `EvidenceLimit` |
| Markdown evidence instrument | 49.4 / 66.7 / 57.5 | 1 → 1 | 8 → 1 | 8 → 8 | 91,255 / 1,212 / 1,951 | 1/1 → 1/1 | `NoUsefulAction` / `NoUsefulAction` |

With the same caller input and ceilings, adaptive retrieval adds one marker group for resident and both reference-trust groups over direct discovery. MCP already delivers 2/2 markers under direct discovery, so its additional adaptive work adds no marker utility in this diagnostic. The reference-trust case is the cleanest acquisition comparison because both arms start with the same single original-need query. The direct control verifies hits round-robin, while adaptive processes each query’s hits sequentially with protected direct checks; the result is a same-envelope policy comparison, not an isolated source-cue effect. These remain literal marker outcomes, not semantic task grades. The reference-trust result remains `Partial` because checked condition text does not prove applicability; all three Rust adaptive runs remain resource-bound.

## Fixed-pool context replay

Each selector received the same acquired candidate pool, interpreted entries, observations, acquisition gaps, verification receipts and byte limits from the latest captured run. Only the selector arm varied. Both arms went through `build_result`, omission/status construction and canonical rendering before the marker grader ran.

| Need | Adaptive selector: groups / passages / retained / rendered / omitted gaps | Role-only selector: groups / passages / retained / rendered / omitted gaps |
|---|---:|---:|
| MCP cancellation and consent | 2/2 / 3 / 4,296 / 10,468 / 3 | 2/2 / 5 / 4,869 / 11,808 / 3 |
| Resident freshness | 2/2 / 6 / 9,140 / 17,695 / 2 | 2/2 / 3 / 5,447 / 12,527 / 3 |
| Reference trust | 2/2 / 5 / 12,213 / 16,854 / 1 | 0/2 / 2 / 3,656 / 8,233 / 3 |
| Markdown evidence | 1/1 / 1 / 1,212 / 1,951 / 0 | 1/1 / 1 / 1,212 / 1,951 / 0 |

The trace confirms both reference-trust witness groups were acquired and made deliverable. From that exact pool, the adaptive selector returns 2/2 and the role-only selector 0/2. This is a deterministic selector contribution on a fixed pool, not an independent semantic task grade. MCP/resident markers pass under both selectors; their extra passages have no separate semantic utility grades.

The grader checks exact source markers at expected paths and confirms their full passage is present in canonical output. It is a development probe, not semantic grading. The MCP/resident dogfood tasks each provide three caller anchors and apply two emphasized roles to all three subjects. Direct control is Partial at its ceiling; adaptive also remains Partial while delivering both marker groups.

The latest candidate and context capture is `/home/masis/src/zvec-grep-rag/.tmp/rag-acquisition-final-receipt.log`. Cumulative requests including continuation are actions/queries/evidence checks 9/8/17 for MCP, 12/11/17 for resident freshness, 7/6/17 for reference trust and 2/1/2 for Markdown. Each adds one caller-visible reference check. The timing/process differences across repetitions reflect cache state and are not before/after performance claims.

## Resource observations and limits

The latest disposable index build took 3,178,672 µs. Process-wide high-water after index construction and all dogfood requests was 201,912 KiB; adaptive-sample RSS boundaries were 119,040–120,048 KiB. These are not isolated per-request peaks. The measured process recorded 95,748,096 physical-read bytes; engine source-byte accounting is separate from process logical I/O. These values include a different OS-cache state from the previous capture and do not establish a stable performance delta or safe concurrency envelope.

The current request ceilings remain the measured development envelope: 12 actions, 16 evidence requests, 8 source files, 16 MiB whole-source reads, 64 KiB intermediate text, 12 KiB retained text, 32 KiB canonical output and 1 MiB serialized MCP response. MCP/resident resource-bound results are retained as diagnostic failures for the later independent workload gate; defaults were not raised.

## Verification

- `git diff --check` — pass.
- `cargo fmt --all --check` and `git diff --check` — pass.
- Current retrieval filter — 27 passed, 0 failed, 1 ignored. Current Context Intelligence filter — 15 passed, 0 failed. The retrieval filter includes C#/Markdown integration, pending enclosing-read and opaque checked-lineage regressions.
- Ignored Rust/Markdown dogfood fixture — pass, three warm repetitions with candidate-pool capture on the latest ten-source snapshot in `.tmp/rag-acquisition-final-receipt.log`.
- `cargo test -p zg-transport-mcp --lib -- --test-threads=1` — 64 passed, 0 failed on the current acquisition policy, including adaptive checked-source host-wire delivery and stateless reference Follow round-trip.
- Daemon direct/resident parity filter — 2 passed on the current policy, including `Off`, `Background`, `Wait` indexed-result parity and reference-verification semantics.
- `cargo clippy -p zg-engine -p zg-transport-mcp -p zg-daemon --all-targets --no-deps` — completed successfully. Repository-wide warnings remain; no warning points to the matched-entry or checked-lineage helper. Full output is in `.tmp/rag-clippy-acquisition-final.log`.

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
