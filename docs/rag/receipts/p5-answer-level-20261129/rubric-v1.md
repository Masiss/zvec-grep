# P5 rubric v1 — extractive answer-unit rule (deterministic, 0 model calls)

Implements `docs/rag/P5-ANSWER-LEVEL-DESIGN.md` §3 option **A**. Input: the case question and one
delivered pack. Gold (`source_refs`, `answer_key`, assertions) is **never** read by this module; the
driver computes assertion hits separately with the frozen scorer for the cross-tab only.

## Unit

One case's delivered pack. Level **2** = answered (a complete answer is quotable from the pack),
**1** = partial, **0** = not answered. Primary metric `A = #{level == 2}`.

## Parse (question only)

* `FILES` — `[A-Za-z0-9_.\-]+\.(rs|cs|sql)`.
* `IDENTS` — tokens form (after stripping backticks and `A::B` / `A.B` chains):
  `snake_case` (`[a-z][a-z0-9]*(?:_[a-z0-9]+)+`), `CamelCase` (≥2 humps, `[A-Z][a-z0-9]+[A-Z]...`),
  or a bare lowercase token that is backticked. ALL-CAPS tokens (`GET`, `SQL`, `ID(s)`) are dropped.
  A token that is a `FILE` is not an ident. Duplicates collapse, question order kept.
* `SHAPE` — first match wins:
  * `SURROUNDING` — `how does the surrounding code`
  * `USE` — `how is <Y> used`
  * `OPERATIONS` — `key operations` / `each implement` / `implementation`
  * `DO` — `what does <X> do with its inputs` / `handle its inputs`
  * `OPEN` — anything else (all 32 `v31` cases and a few holdouts are phrased as free multi-clause prose)

## Bind (pack only, no gold)

An ident is a **declarable entity** iff some delivered item declares it. Otherwise it is a **term**
(a type or relation the question names, e.g. `OsString`, `Vec`, `Range`).

* `FILES` non-empty ⇒ only items whose `relative_path` basename equals one of the named files are
  searchable ("in `os_str.rs`" is a claim about that file).
* Entity requirements, each satisfied **inside one single item** (design §2(b): every supporting
  statement quotable verbatim from *one* delivered item):
  * `DECL` — a declaration line of the entity: `fn|def|struct|enum|trait|impl|type|mod|static|const`
    + name (Rust/Python), `class|interface|struct|enum|record` + name or a modifier/return-type
    signature line ending `Name(` (C#), `PROCEDURE|PROC|FUNCTION|VIEW|TABLE` + name (SQL).
  * `SITE` — a call site of the entity: a line containing `Name(`/`.Name`/`Name.` that is not a
    declaration of it (used by `USE`).
  * `BODY(k)` — at least `k` statement lines after the declaration line. Statement line = non-empty,
    not a lone brace/paren, not a comment, not `using`/`namespace`/attribute/bracket-only.
  * `TERMS` — every term must appear somewhere in the same item.
* Shape → requirement per entity:
  * `DO` → `DECL ∧ BODY(1) ∧ TERMS`
  * `OPERATIONS` → `DECL ∧ BODY(2) ∧ TERMS` (the question explicitly asks for plural key operations)
  * `USE` → `SITE ∧ BODY(1)` (the answer to "how is Y used" is the call site)
  * `SURROUNDING` → one item in the named file with `DECL ∧ BODY(2)`; entity unbound by construction
  * `OPEN` → `DECL ∧ BODY(1) ∧ TERMS`

## Verdict

* **2** iff ≥1 entity and *every* entity satisfied; **1** iff ≥1 entity satisfied or a declaration
  present but not all clauses; **0** otherwise.
* `gradable = false` (excluded from the primary rate, counted and reported) when the question yields
  no entity at all: no ident, or `OPEN` with no ident declarable anywhere in the pack. This is the
  design's §3 gap: "how are template tags split" has no symbol to bind, and v1 does not grade prose.

## Constants chosen here (the design does not fix them — stated, not silent)

1. `k` is template-driven (`2` only when the question itself demands plural operations). A flat
   `k=2` fails complete one-statement bodies (gold `as_os_str` in `H3R01` has exactly one), so it
   would measure the rubric, not the pack. The flat-`k=2` variant is reported as a sensitivity row.
2. File mention restricts the search to that basename. Without it `new`/`from`/`main` cannot be bound.
3. `TERMS` are satisfied by occurrence anywhere in the item, including the declaration line: the
   signature is where a named input (`OsString`) is bound.
4. Quote verification: every satisfied entity records the declaration/call line as a verbatim quote
   and its item index (`first_support_item` = index of the first verified quote). The driver asserts
   `quote in item.content`.
