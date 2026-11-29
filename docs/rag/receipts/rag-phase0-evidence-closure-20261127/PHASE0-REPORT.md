# Phase 0 — evidence closure report

Date: 2026-11-27  
Base HEAD: `3178c8fcba40697054ed564c31a6c1be200dda3c`  
Result: both audit uncertainties closed; no production behavior changed.

## Provider recovery

The original audit-closure subagent was interrupted three times by provider
`429 rate_limit_error`. The persisted child session was resumed twice per the
recovery rule. After a third 429, the parent completed the bounded Phase 0 work
from the preserved child diagnostics. No replacement subagent was launched.

## Task A — H3R10 index coverage

Method: read-only `IndexStore::open(ReadOnly)` with uncapped
`IndexStore::list_files()`/`list_file_paths()`, then
`Entities::list_ids_for_file()` and `Entities::fetch()` through a `#[cfg(test)]`
`#[ignore]` diagnostic. The store reported zero writes; `close()` succeeded.

Results:

- Frozen Rust index catalog: **335 file records**.
- `clap_complete/src/env/mod.rs`: `absent_from_index`.
- `clap_complete/src/env/shells.rs`: `absent_from_index`.
- No entity or fragment records exist for either path.

This converts the seven H3R10 `likely absent_from_index` rows in the audit from
likely to **proven**. The source files exist in the corpus and in managed file
discovery (337 Rust source files), but they are not in the published index.

Root cause of the 335/337 omission was not established in Phase 0. Index/extraction
repair remains a separate authorized workstream; no reindex was performed.

Artifact: `INDEX-ENUMERATION.json`.

## Task B — H3C05 rejection sequence

Method: deterministic replay over the frozen `H3C05/TES.trace.jsonl`, plus
source-byte verification and a read-only high-limit CLI detail diagnostic for
candidate metadata.

Observed sequence:

1. Rank 40, `content_range [3308,3762)`, symbol `CreateContractLabor`.
   - Selected as `targeted:tier5:filename`.
   - Source includes a commented-out `UpdatePreviousContractAllowance(...)`
     call, so it is not the requested prior-allowance update implementation.
2. Rank 134, `content_range [3772,4373)`, symbol
   `UpdatePreviousContractAllowance`.
   - Contains all three missing assertions.
   - Present in `context_group_items`, never selected as a target.
   - Lower sort priority than the rank-40 same-file target.
   - Its content/metadata add no new baseline source terms/facets and its symbol
     is already represented in the baseline pool, so the novelty gate at
     `targeted.rs:248-251` skips it.

This closes the audit's H3C05 uncertainty at the trace/source-code level. Exact
novelty counters are not emitted by the baseline trace, so the final gate is
code-supported rather than counter-by-counter proven.

Artifact: `H3C05-REPLAY.json`.

## Code references

- `pipelines/indexed_search/pipeline.rs:231-236`
- `pipelines/indexed_search/fragment_recovery.rs:349-388`
- `pipelines/indexed_search/fragment_recovery/targeted.rs:230-247`
- `pipelines/indexed_search/fragment_recovery/targeted.rs:248-251`
- `pipelines/indexed_search/fragment_recovery/targeted.rs:271-345`
- `storage/store/mod.rs:444-448`
- `storage/entities/mod.rs:98,201`

## Integrity

- No production behavior was changed.
- Diagnostic code was test-only (`#[cfg(test)]`, `#[ignore]`).
- `targeted.rs` hash remained unchanged from the frozen baseline.
- The temporary diagnostic patch is preserved in `diagnostic.patch`; repository
  diagnostic edits are restored by the parent after receipts are written.
- Frozen benchmark, source corpus, model cache, index manifest and runtime
  daemon were not modified.
- The read-only detail diagnostic used `--refresh off`; only known operational
  Proxima read-cache behavior may have changed.

## Implications for the fix plan

- Arm 5 (index coverage repair) is now justified for H3R10 only if the owner
  authorizes index work; Phase 0 does not authorize reindex.
- Arm 1 remains first: eight recall losses are proven and require no index work.
- Arm 3/4 must address same-file rank/novelty selection, not raise caps.
- Do not tune against held-out-v3 after qualification results are known.

## Artifacts

- `PHASE0-REPORT.md`
- `INDEX-ENUMERATION.json`
- `H3C05-REPLAY.json`
- `DIAGNOSTIC-RECEIPTS.json`
- `diagnostic.patch`
- `raw/` including child logs, parent logs and the H3C05 detail diagnostic.
