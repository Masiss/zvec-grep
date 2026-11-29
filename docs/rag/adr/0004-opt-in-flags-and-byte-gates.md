# ADR 0004 — research changes ship as opt-in flags, gated on pack bytes

**Status:** accepted (2026-11-29).

## Context

Binary hashes are not reproducible on this host for the same commit, so a "same binary" or "same hash"
argument cannot prove that a change is behaviour-neutral. At the same time, several defects were found
precisely by gates that compare rendered output.

## Decision

1. Every research change is behind an environment flag, default off.
2. The default path must render **byte-identical packs** to the base (`NODRIFT_OK`: 128/128 flag-off,
   240/240 flag-on). A pack diff is a failure, not a tolerance.
3. Experiments are preregistered (gates written before the run) and their verdicts are recorded in the
   same file afterwards, even when inconclusive.
4. Provenance claims rest on pack bytes, never on `sha256(zg)`.

## Consequences

- A flag that is off must cost nothing: no extra reads, no format change, no new output line.
- Gates must run on the same corpus and env as the baseline; a gate on a different tree (e.g. before a
  merge) is not comparable and must be re-run.
- Rejected experiments keep their patch (`/tmp/e5-anchor.patch`, `/tmp/e6-symbol-anchor.patch`) so the
  work is reusable without re-deriving it.

## Evidence

`~/.cache/zvec-grep/rag-arch-20261128/nodrift/SUMMARY.json` (`NODRIFT_OK`), and the E5/E6 receipts where
the flag-on arm changes 240-case results while the flag-off arm reproduces the baseline exactly.
