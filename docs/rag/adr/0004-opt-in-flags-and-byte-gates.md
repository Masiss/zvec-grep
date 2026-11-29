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

## Amendment 2026-11-29 — the gate must bind to the binary that measures

Twice in one round an agent built the binary, measured, then edited code and re-measured with a stale
artifact: E7 caught it by re-gating, E9a **did not** (its first gate and first arm pair ran against
`f57a309c…` while the clip code was absent, producing a byte-identical pair that would have been recorded as
a NEGATIVE result).

Rule: a gate is valid only for the exact `sha256` of the binary used by the arms. Any rebuild after the gate
invalidates it, and the receipt must state the hash used by each arm. A byte-identical pair of arms is a
**red flag for an inert flag**, not a negative result — check `diff -rq arm-off arm-on` before scoring.
Related trap: `cargo build -p zg-cli` does not rebuild the `zg` binary package, so "I built it" can be false.

## Consequences

- A flag that is off must cost nothing: no extra reads, no format change, no new output line.
- Gates must run on the same corpus and env as the baseline; a gate on a different tree (e.g. before a
  merge) is not comparable and must be re-run.
- Rejected experiments keep their patch (`/tmp/e5-anchor.patch`, `/tmp/e6-symbol-anchor.patch`) so the
  work is reusable without re-deriving it.

## Evidence

`~/.cache/zvec-grep/rag-arch-20261128/nodrift/SUMMARY.json` (`NODRIFT_OK`), and the E5/E6 receipts where
the flag-on arm changes 240-case results while the flag-off arm reproduces the baseline exactly.
