# Source audit map

- Target: `f20d7b5502716e0d659131e400902e2ac20090a7`
- Target tree: `6d98df0bd98480aaf0ce5fa275553e4c4585a5de`
- Snapshot source: `/tmp/source-audit-zvec-f20d7b5` from `git archive` at target commit.
- Report/probes: `/tmp/source-audit-zvec-f20d7b5-report`.
- Supplied worktree initially: `/home/masis/src/zvec-grep-perf-open-20261220`, HEAD `76285e16e3610c23537c18d3f48100717c92b1a9`, clean, ahead 9 commits. Final check: HEAD `4738ec77e6123aeda64a309232e6cd5d77f67af8`, with status changes/untracked paths; no contents of status-listed audit/research files were opened and this audit wrote only under `/tmp`.
- Mode: `map → drill selected high-risk units → synthesize`; not Stage 3.1, qualification, performance-gate verification or campaign continuation.
- No reviewer audit-result contents were opened. Canonical instructions/specs/source are evidence. A minimal read of `native/README.md` for build setup exposed an old qualification-status paragraph; it was not used as evidence.
- Semantic zvec index setup started for the temp snapshot, then failed with `ZG.ENGINE.STORAGE_FAILURE` / native WAL append failure while processing an eligible project-knowledge path. No search result returned, no retry. Manual source navigation followed; report records this tool limitation.

## Runtime map

```text
CLI / MCP / Rust embedder
  → `zg` dispatch, `zg-cli` normalization, protocol/MCP adapters
  → direct typed `ZvecGrep` call OR resident daemon/runtime/job admission
  → `zg-engine`: root/config/auth, freshness, workspace read/write admission
  → direct lexical path OR indexed query path
      → route resolution, filters, FTS/vector recall
      → candidate/entity materialization, fusion and rule ranking
      → context grouping/selection, optional RAG/model work
  → typed result/status → CLI/MCP/daemon output policy

Index mutation:
  request → workspace writer admission → scan/diff → extraction/outline
  → optional model embedding → bounded commit sink/native store
  → fresh/rebuild staged publication OR incremental in-place mutation
  → close/manifest/sidecar → recovery, reader visibility, retry/convergence

Other owners: daemon watcher/job freshness, model runtime/artifacts, host scanner,
native zvec/FFI, shared observability/redaction, installer/config consent.
```

## Units

- `U01` Surface dispatch and parity: CLI direct/server, MCP direct/server, protocol mapping, result/error/status propagation.
- `U02` Workspace identity, effective config, authorization and engine admission.
- `U03` Index scan/extraction/embedding/commit and coverage reporting.
- `U04` Storage publication, incremental mutation, WAL/recovery, reader sessions and maintenance.
- `U05` Indexed query planning, route recall, candidate materialization, ranking/fusion/filter/limit.
- `U06` Context/RAG, budgets, evidence propagation and model execution.
- `U07` Daemon runtime lifecycle, jobs, cancellation, watchers and cross-process behavior.
- `U08` Artifact/model runtime, host/native boundaries, observability, packaging/install.

## Hypotheses

- `H01`: mutation failures can leave native and manifest/coverage state inconsistent, and later reads/retries may mistake the state for success or skip convergence.
- `H02`: active-writer borrowing can make refresh policies disagree about partial visibility.
- `H03`: query filter/recall/ranking/limit ordering can lose eligible candidates or evidence.
- `H04`: workspace/config/auth identity can diverge at a subsystem boundary, enabling wrong-state reuse or policy bypass.
- `H05`: watcher revisions, cancellation and job completion can compose into a dropped refresh or false freshness status.
- `H06`: same-size/same-mtime edits may be missed; source test explicitly treats that as current snapshot behavior.
