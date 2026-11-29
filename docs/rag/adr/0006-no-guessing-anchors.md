# ADR 0006 — never anchor an ambiguous file stem or symbol name

**Status:** accepted (2026-11-29).

## Context

Anchoring a file named in the question is the single change that produced a transferable-looking gain
(+19 on the exposed set). Two attempts to extend it failed in the same way: a bare stem that matches
several paths (e.g. `pipeline.rs`) is anchored to an arbitrary path and **replaces** the correct item, and
a symbol name defined in many files (`unwrap`, `fmt`, `main`, `arg`) cannot be resolved at all.

## Decision

- File anchoring requires a unique path, or a stem whose ambiguity is resolved by an explicit directory
  token in the question. Otherwise no anchor is inserted.
- Symbol anchoring requires the declaration to be defined in at most 5 pool files; above that the
  identifier is skipped rather than guessed.
- A skipped anchor must be reported (reason + count), never silently dropped.

## Consequences

- The L2 case that lost 4 assertions (`pipeline.rs`) is fixed, at a cost of 3 assertions on the exposed
  set (773 → 770): net +1 with the loss class removed.
- Symbol anchoring is therefore structurally unable to help the anchorless class; that is an ambiguity
  limit of the question, and the honest conclusion (E6) rather than something to tune.

## Evidence

Commit `8990446` + L2 `120 → 124`; E6 receipt §2–3 (`unwrap`/`fmt` defined in >5 files ⇒ zero anchors
delivered, T19 unchanged).
