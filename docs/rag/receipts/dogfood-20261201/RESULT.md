# Dogfood pilot + identifier lane — 2026-12-01

## Pilot (a metric that replaces gold-byte coverage)

Fresh repository (`BurntSushi/ripgrep`, 173 files, 5 453 entities, shipped RAG profile), 8 real tasks, one
query each, packs **24,0–24,6 KiB**. Four **blind readers** saw only the pack text and could not read the
repository; each could request **one** additional read.

| task | result | where the answer came from |
|---|---|---|
| D1 memory maps | ANSWERED | code (`core/flags/hiargs.rs`, `paths.len() <= 10`), but the heuristic body was missing |
| D2 thread count | **INSUFFICIENT** (asked for one read) | pack had only the `self.threads` getter |
| D3 `--files` | **INSUFFICIENT** (asked for one read) | pack had only indirect mentions |
| D4 exit code | ANSWERED | **CHANGELOG.md** — documentation, not code |
| D5 gitignore loading | ANSWERED | code (`ignore/src/dir.rs`) |
| D6 JSON match object | ANSWERED | code (`printer/src/json.rs`) |
| D7 binary detection | ANSWERED | **GUIDE.md** — documentation, not code |
| D8 colour choice | ANSWERED | code (`flags/lowargs.rs`, `cli/src/wtr.rs`) |

- **First-pack success, lenient (cited range inside the pack): 6/8 = 75 %.**
- **First-pack success, strict (the implementation itself must be in the pack): 4/8 = 50 %.**
- The gap is documentation: two "successful" answers came from `GUIDE.md` and `CHANGELOG.md`, one from a
  partial code excerpt. For a coding agent that is the wrong material, and byte coverage cannot see it.

## Index defect the pilot found, and a fix that was falsified

`--fts "MemoryMap"` returns **0 results** although the type exists throughout the repository, while
`--fts "MmapChoice"` returns 16 and `--fts "memory map"` returns 16. The zvec FTS tokenizer splits some
identifiers in the **document** (`MemoryMap` → `memory` + `map`) and keeps others whole, while the
**query** is not split the same way — so `MemoryMap` becomes one token that matches nothing.

An **identifier lane** was implemented behind `ZVEC_RAG_IDENTIFIER_LANE` (off by default): one extra FTS
route carrying the sub-token spelling of every identifier in the query, the original route untouched.

Measured, then removed:

| test | lane off | lane on |
|---|---|---|
| 4 identifier-typed tasks (definition site in pack, machine-checked) | **4/4** | **4/4**, only item churn (41→35, 21→24) |
| 8 behavioural tasks (blind readers) | 6/8 lenient | identical packs for 7 of 8 |

The vector route already finds definitions when the question names a symbol, so the broken FTS path costs
the hybrid pipeline nothing. **The lane is reverted; the code is not kept.** The defect stays real for the
`--fts`-only mode, where a query naming a type returns nothing; a narrow query-side expansion there would
fix it without touching the index, and is not done.

## What the pilot says to do next

1. **Prefer implementation over documentation** when the question asks how something works — the only
   measured, general defect the pilot found.
2. The two insufficiencies (D2, D3) are both *decision bodies*: a flag's `update`, a heuristic's body —
   the delivery-unit problem, now visible in a task-level metric.
3. Do **not** pursue tokenizer surgery or an embedding-model swap: the 0,6B model measured +12/60
   owner-recall cases at r@20 but costs 1,28 GB RSS and ~30 min index builds.

## Prose cap (measured)

`ZVEC_RAG_DOC_CAP_PCT` limits the share of the byte budget that prose files (`.md`, `.txt`, `.rst`, …)
may take in the baseline selection pass. Eight packs, same tasks: documentation fell from **42 %**
(83 046 B) to **18 %** (34 366 B) at a 15 % cap.

Machine check on the two tasks that had failed: the thread heuristic's ground-truth lines in
`core/flags/hiargs.rs` went from **7/29 covered to 21/29** — the prose-crowding hypothesis held for D2.
`impl Flag for Files` stayed at **0/3**; that is a delivery-unit problem, not a prose/code contest.

Blind readers scored every pack with an explicit `IMPLEMENTATION_IN_PACK` column, so "answered" and
"answered from the code that decides" are no longer the same number:

| task | off | 15 % cap |
|---|---|---|
| D1 memory maps | answered, implementation absent | **answered, implementation present** |
| D2 thread count | INSUFFICIENT | **answered, implementation present** |
| D3 `--files` | INSUFFICIENT | INSUFFICIENT |
| D4 exit code | answered from CHANGELOG | answered from CHANGELOG |
| D5 gitignore | answered, implementation present | answered, implementation present |
| D6 JSON match | answered, implementation present | answered, implementation present |
| D7 binary detection | answered from GUIDE | INSUFFICIENT |
| D8 colour choice | answered from flag enum only | INSUFFICIENT |

**Strict first-pack success (the deciding code is in the pack): 2/8 → 4/8.** Lenient success moves
6/8 → 6/8; the prose cap converts two prose-backed answers into two code-backed ones and loses two
prose-backed ones, so the lenient number hides the real change.

Caveat that keeps this from being a ship decision: n = 8, one repository, one reader per pack, and the
reader scoring was done by an LLM. D7/D8 regressing means the cap can also evict the item that carried
the answer when that item happened to be prose-adjacent. The mechanism is a single constant and fully
reversible; the next step is the same 8 tasks plus a second repository, with the strict column, and
either a question-type condition or a smaller cap (25–30 %).
