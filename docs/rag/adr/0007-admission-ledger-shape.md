# ADR 0007 — the admission ledger is a deterministic sorted prefix

**Status:** accepted (2026-11-29), after `p22-verify-20261129` exercised it end to end.

## Context

P2-2 required that a skipped path never be indistinguishable from an absent one. The ledger is bounded
(`MAX_ADMISSION_ENTRIES = 5_000`). The original task text asked for "newest kept" on overflow, but
"newest" depends on a per-build `generation` UUID that is deliberately random, so a newest-first window
would make two workspaces of the same corpus differ — and the gate requires byte-identical reindexing.

## Decision

On overflow the ledger keeps the **lexicographically first** `5_000` paths after sorting, sets
`truncated: true`, and keeps `counts` per reason **exact** for the whole corpus. A no-op reindex is
byte-identical; two independent builds differ only in the generation UUID.

## Consequences

- Two workspaces of the same corpus produce identical ledgers, so a diff means a real scan change.
- Truncation is biased toward early paths; the per-reason `counts` are the authoritative totals, and the
  `truncated` flag says the entry list is partial.
- Natively skipped files (VCS dirs, `.zvec-grep`, default ignores) enumerate up to 20 samples while counts
  stay exact — sampled, not capped, by design.

## Evidence

`~/.cache/zvec-grep/p22-verify-20261129/RECEIPT.md`: old index (built 2026-11-27, 337 records with no
`format`/`language`) opens as `compatible v3` and reproduces its stored pack byte-identically (`sha256
e8eb9cbd…`); a fresh index writes both new fields; 5,002 enumerated paths give `entries: 5002`,
`truncated: true`, 5,000 lines kept; **no format break**.
