# Subsystem: Extraction and Code Outline

Sources of truth: [`PRODUCT.md`](../../../PRODUCT.md), [`ARCHITECTURE.md`](../../../ARCHITECTURE.md), [`ENGINEERING.md`](../../../ENGINEERING.md). Current implementation: `zg-engine` extraction service/adapters/models metadata, format catalog/sniffing, and the production `code-outline` crate.

## Purpose

Convert selected workspace files into bounded, source-addressable text/Markdown/code entities and structural metadata suitable for indexing and retrieval, without owning index persistence or model execution.

## Responsibilities

- Determine extraction behavior from file format/category (catalog/extension/filename/sniffing as defined by the format owner) and scan selection.
- Decode supported text/code/Markdown content with encoding rules and produce bounded chunks/fragments with source ranges.
- Integrate the production code-outline frontend for supported languages (C, C++, C#, Go, Java, JavaScript, Python, Rust, TypeScript) to supply declaration metadata: symbol type, name, scope, signature, documentation, visibility, language, and outline text.
- Produce Markdown structural metadata (heading/level/scope) alongside text chunks.
- Emit explicit skip/failure reasons for unsupported, binary, oversized, undecodable, or unparseable inputs; fall back to plain-text extraction where the format contract permits.
- Keep extraction deterministic and independent of storage, CLI rendering, MCP schemas, and embedding runtime.

## Non-responsibilities

- Does not write index rows, commit batches, publish generations, acquire workspace writer leases, or choose ranking.
- Does not download/load/manage embedding models; callers request embeddings after extraction.
- Does not own scan/ignore policy definitions (workspace/config/file-selection owner supplies rules) though it consumes them.
- Does not own experimental parser decomposition or alternative semantic frontends.

## Dependencies and ownership

- Depends on: file-selection/format/domain metadata types, source-range/encoding utilities, production `code-outline` crate.
- Owned by engine extraction modules. Code-outline adapter isolates external crate types from engine/storage/public API.
- Must not depend on CLI, daemon, MCP, storage internals, model runtimes, or indexing orchestration. Indexing calls extraction; extraction never calls back into indexing.

## Data flow and algorithms

1. Receive file path/content/metadata from indexing scan (or equivalent extraction request).
2. Classify via format catalog/category; reject/limit files exceeding configured size or unsupported categories per policy.
3. Decode text with deterministic encoding handling; preserve exact byte/source offsets for evidence mapping.
4. Dispatch:
   - **Markdown:** split into heading/scoped fragments while preserving text and fenced/embedded content boundaries; attach heading metadata.
   - **Supported code:** invoke code-outline for declaration metadata; build bounded outline/declaration fragments and source-backed chunks. Use plain-text chunking if outline parsing is unavailable/fails, while reporting coverage separately as appropriate.
   - **Plain text/other text formats:** bounded text chunks without structural metadata.
5. Normalize ranges/line numbers and deterministic ordering; cap per-file fragments/metadata according to engine limits.
6. Return extracted entities plus per-file status/skip/failure reasons to indexing.

## Invariants

- Every emitted fragment maps to valid source byte/line ranges in the original file; display transformations never lose the source provenance needed for evidence retrieval.
- Extraction order and chunk boundaries are deterministic for identical file bytes/options.
- Parsing failures are contained per file; one malformed/unparseable file must not abort the whole workspace refresh when policy allows partial results.
- Structural metadata is extracted only by the production code-outline integration; no alternate parser silently supplies conflicting metadata.
- Bounded input/output: limits on file size, content length, chunk/outline sizes, and metadata fields prevent unbounded allocation. No unbounded recursion/stack growth on malicious nesting.
- Markdown/code/text dispatch is explicit and testable; format ambiguity resolves via the format catalog contract, not ad hoc extension checks scattered across modules.
- Non-UTF-8 and unsupported content are handled without lossy fabrication; skip/failure reasons are observable.

## Failure semantics

- Undecodable content / unsupported format → typed skip/failure reason; never index garbled text as if faithfully extracted.
- Outline parser failure/unsupported construct → deterministic plain-text fallback where allowed; structural fields omitted rather than invented.
- Oversized/complex file → bounded failure/skip with reason; no partial metadata claiming full coverage.
- Cancellation → stop between files/chunks/declarations, return no partially published state (indexing owns staging rollback).
- Internal extraction invariant violation (e.g., range outside source) is treated as an implementation error and surfaced, not silently clamped into wrong evidence.

## Design constraints and preserved simplifications

- Production structural metadata has one frontend (`code-outline` crate) and one extraction owner; parser decomposition/alternative semantic frontends remain rejected research, not fallback production paths (`docs/refactor/architecture-discovery-20261219.md`, reset report).
- Preserve source-addressable bounded chunks, declaration metadata reuse for symbol retrieval, deterministic plain-text fallback, and per-file failure containment. Do not add per-surface parsers or reparse stored symbols on query.
- Preserve streaming/bounded extraction and token-density detection semantics across UTF-16 windows; avoid materializing duplicate full-file copies or adding unbounded chunk/outline buffers without measured need.
- Markdown/code/plain dispatch and language metadata stay in extraction/format ownership; callers consume extracted entities rather than re-deriving format/outline rules.

## Verification requirements

- Fixture tests for every supported code language and Markdown: declarations, scope/signature/docs/visibility, language mapping, outline rendering, and plain-text fallback cases.
- Encoding/range tests covering UTF-8 multibyte text, invalid encodings, CRLF, empty files, large lines, oversized inputs, and byte/line mapping.
- Adversarial parsing tests (deep nesting, malformed syntax, comments/strings containing pseudo-declarations) proving bounded memory/stack and accurate range invariants.
- Determinism tests across repeated extraction and chunking; category/format dispatch tests (extension/filename/sniffing ambiguity).
- Regression tests when code-outline crate version changes; parser errors never corrupt indexing coverage accounting.
