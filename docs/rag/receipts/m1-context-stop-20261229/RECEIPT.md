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
- Non-direct source cues expand only against a matching live entry. An unmatched direct cue remains exploratory with no served entry; it does not consume an unrelated target's fairness turn. A broad direct parent skips cue expansion when the same subject/revision has a nested direct hit.
- A local lexical condition cue does not earn the Qualification role. A selected condition cue can stop further expansion on that branch, but the result keeps an `AmbiguousTarget` gap because source-text proximity does not prove applicability. Comment, quoted and Rust raw-string text is excluded from this operational cue check. An acquired but unselected cue does not close the branch.
- A selected condition cue no longer stops the loop while its selected focal candidate still has an admissible, unseen enclosing-unit read. The stopping check uses the same selected frontier, duplicate-focal policy, exact range key and request construction as structural proposal generation. The branch closes after that enclosing read is checked or no such read can be proposed.
- Purpose and object terms remain separate for behavioral witness accounting. Shared object terms alone do not close a target.
- Acquisition-context refresh reuses the selected candidate forms from result construction instead of repeating selector/origin-form analysis. Cue relevance and per-cue owner frequency are computed once per proposal pass.
- Fixed-pool dogfood replay gives both selectors the same observations, acquisition gaps, verification receipts, acquired candidates and limits, then builds and renders each result. Stage receipts distinguish acquired markers from caller-visible markers.

## Corpus and method

The disposable corpus contains ten first-party Rust/Markdown source files. The test harness, witness labels and trace output are not indexed. The latest source snapshot SHA-256 is `c182121858e28f643b7ea58882bf2d43522b967b02a26c79bb6ae56a1e0c9146`. Retrieval uses FTS only; a local loopback token-hash fixture is used only to build the disposable index. Measurements use the debug test binary, three warm repetitions and the existing request ceilings. The timing sequence is fixed (Core, protected equal-anchor direct discovery, adaptive), so timings are diagnostics rather than stable tails. The direct control runs all caller-anchor queries first, then checks returned hits round-robin under the same action, evidence-request, source-file and source-byte ceilings. It deduplicates exact source intervals and does not run source-derived expansions. Pending Core hit queues are held until all anchor queries complete, so transient queue memory was not measured separately.

Work and visible output from the current run:

| Need | Core / equal-anchor direct / adaptive p50 (ms) | Queries direct → adaptive | Evidence requests direct → adaptive | Candidates direct → adaptive | Adaptive source / retained / rendered bytes | Markers direct → adaptive | Stop direct / adaptive |
|---|---:|---:|---:|---:|---:|---:|---:|
| Rust MCP cancellation and consent | 31.8 / 139.6 / 508.9 | 3 → 8 | 10 → 16 | 24 → 38 | 210,057 / 4,296 / 10,468 | 2/2 → 2/2 | `EvidenceLimit` / `EvidenceLimit` |
| Rust resident freshness | 21.5 / 106.8 / 884.8 | 3 → 10 | 13 → 15 | 24 → 45 | 334,657 / 6,769 / 14,083 | 1/2 → 2/2 | `NoUsefulAction` / `EvidenceLimit` |
| Rust reference trust | 26.8 / 49.5 / 1,394.3 | 1 → 5 | 8 → 16 | 8 → 19 | 209,281 / 12,213 / 17,173 | 0/2 → 2/2 | `NoUsefulAction` / `EvidenceLimit` |
| Markdown evidence instrument | 23.3 / 35.4 / 27.0 | 1 → 1 | 8 → 1 | 8 → 8 | 91,255 / 1,212 / 1,951 | 1/1 → 1/1 | `NoUsefulAction` / `NoUsefulAction` |

With the same caller input and ceilings, adaptive retrieval adds one marker group for resident and both reference-trust groups over direct discovery. MCP already delivers 2/2 markers under direct discovery, so its additional adaptive work adds no marker utility in this diagnostic. The reference-trust case is the cleanest acquisition comparison because both arms start with the same single original-need query. The direct control verifies hits round-robin, while adaptive processes each query’s hits sequentially with protected direct checks; the result is a same-envelope policy comparison, not an isolated source-cue effect. These remain literal marker outcomes, not semantic task grades. The reference-trust result remains `Partial` because checked condition text does not prove applicability; all three Rust adaptive runs remain resource-bound.

## Fixed-pool context replay

This replay was captured on the earlier `dd8cc568` source snapshot, before the structural early-stop follow-up below. The selector implementation did not change in the follow-up. Each selector received the same acquired candidate pool, interpreted entries, observations, acquisition gaps, verification receipts and byte limits. Only the selector arm varied. Both arms went through `build_result`, omission/status construction and canonical rendering before the marker grader ran.

| Need | Adaptive selector: groups / passages / retained / rendered / omitted gaps | Role-only selector: groups / passages / retained / rendered / omitted gaps |
|---|---:|---:|
| MCP cancellation and consent | 2/2 / 8 / 4,296 / 10,468 / 3 | 2/2 / 4 / 4,869 / 11,808 / 3 |
| Resident freshness | 2/2 / 8 / 6,769 / 14,083 / 2 | 2/2 / 3 / 5,447 / 12,758 / 2 |
| Reference trust | 2/2 / 5 / 12,213 / 17,173 / 1 | 0/2 / 2 / 3,656 / 7,568 / 3 |
| Markdown evidence | 1/1 / 1 / 1,212 / 1,951 / 0 | 1/1 / 1 / 1,212 / 1,951 / 0 |

This attributes an additional literal-marker delivery gain to the context policy for reference trust. It does not isolate acquisition contribution because the frozen pool came from the adaptive acquisition run; the equal-anchor direct control above provides that comparison. MCP/resident both pass the marker probe under both selectors, and their extra passages have no independent semantic utility grades.

The grader checks exact source markers at expected paths and confirms their full passage is present in canonical output. It is a development probe, not semantic grading. The MCP/resident dogfood tasks each provide three caller anchors and apply two emphasized roles to all three subjects. Direct control is Partial at its ceiling; adaptive also remains Partial while delivering both marker groups. The capture-enabled receipt is `/home/masis/src/zvec-grep/.tmp/rag-dogfood-equal-anchor-bounded.log`.

The follow-up dogfood capture is `/home/masis/src/zvec-grep-rag/.tmp/rag-context-early-stop-verified.log`. It preserves the same marker outcomes and query/evidence-request counts after the early-stop change. The current run also records cumulative requests including continuation: actions/queries/evidence checks are 9/8/17 for MCP, 11/10/16 for resident freshness, 6/5/17 for reference trust and 2/1/2 for Markdown. One caller-visible reference check is added to each. This replay has different process cache state from the prior capture, so its timings and physical I/O values are not a before/after performance comparison.

## Resource observations and limits

The latest disposable index build took 1,289,282 µs. Process-wide high-water after index construction and all dogfood requests was 203,412 KiB; adaptive-sample RSS boundaries were 156,676–157,232 KiB. These are not isolated per-request peaks. The measured process recorded 1,069,056 physical-read bytes; engine source-byte accounting is separate from process logical I/O. These values include a different OS-cache state from the previous capture and do not establish a stable performance delta or safe concurrency envelope.

The current request ceilings remain the measured development envelope: 12 actions, 16 evidence requests, 8 source files, 16 MiB whole-source reads, 64 KiB intermediate text, 12 KiB retained text, 32 KiB canonical output and 1 MiB serialized MCP response. MCP/resident resource-bound results are retained as diagnostic failures for the later independent workload gate; defaults were not raised.

## Verification

- `git diff --check` — pass.
- `cargo fmt --all --check` and `git diff --check` — pass.
- Current retrieval filter — 25 passed, 0 failed, 1 ignored. Current Context Intelligence filter — 15 passed, 0 failed. The retrieval filter includes the C#/Markdown integrated fixture and the structural early-stop regression.
- Ignored Rust/Markdown dogfood fixture — pass, three warm repetitions on the latest ten-source snapshot in `/home/masis/src/zvec-grep-rag/.tmp/rag-context-early-stop-verified.log`.
- `cargo test -p zg-transport-mcp --lib -- --test-threads=1` — 64 passed, 0 failed on the final early-stop code, including adaptive checked-source host-wire delivery and stateless reference Follow round-trip.
- Daemon direct/resident parity filter — 2 passed on the final code, including `Off`, `Background`, `Wait` indexed-result parity and reference-verification semantics. The first sandbox attempt could not bind its loopback embedding fixture; the authorized local-loopback rerun passed.
- `cargo clippy -p zg-engine -p zg-transport-mcp -p zg-daemon --all-targets --no-deps` — completed successfully. Repository-wide existing warnings remain; the new structural-stop helpers produced no warning. Full output is in `.tmp/rag-clippy-early-stop-final.log`.

Earlier shared cleanup scratch and the copied ONNX Runtime library were kept under `/home/masis/src/zvec-grep/.tmp`; the follow-up build, test scratch and dogfood capture were kept under `/home/masis/src/zvec-grep-rag/.tmp`. The copied ONNX Runtime library used after cleanup has SHA-256 `3c8181b339025dd18899916357e74290029722e1d5a5778b4071a733f813420d`.

## Build cleanup

After confirming no build process was active and verifying the copied ONNX Runtime hash, these stale build outputs were removed:

- RAG `.tmp/rag-target` — 2,462,958,911 bytes.
- RAG `.tmp/mcp-suite-verification/target` — 3,745,337,137 bytes; its sibling test log remains.
- RAG `.tmp/cargo-target` — 20,968,184,522 bytes; the needed ONNX Runtime shared library was copied into workspace `.tmp` first.
- Workspace `.tmp/build/round11-native-source/build-native` — 1,250,820,881 bytes; the source repository and `.git` remain.

Total apparent space freed: 28,427,301,451 bytes (about 26.5 GiB). After that cleanup, `.tmp/cargo-target` was recreated for final clean verification and is now the active 6.4 GiB build target. The isolated native SDK, native SDK cache, source trees, logs, receipts and research assets were preserved. `/tmp` was not used or cleaned.

## Remaining gaps

- The literal marker grader is not an independent semantic judge.
- MCP and resident multi-anchor tasks improve marker coverage over the same-anchor direct control but adaptive runs remain resource-bound at 15–16 evidence requests.
- Rust/Markdown findings do not qualify C# or a generic domain.
- Host/model truncation, model tokens, retries, child work, process-tree peaks and target-concurrency limits are unmeasured.
- Windows safe-source replacement-race parity remains unqualified.
- Formal statistical qualification, deployment, merge and push remain out of scope for this receipt.
