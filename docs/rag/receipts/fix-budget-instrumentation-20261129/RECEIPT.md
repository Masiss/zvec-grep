# Fix lane — delivery-size ownership, fit semantics, diagnostics, harness (RECEIPT)

2026-11-29. Scope: repair the defects found by the pipeline diagram review and the E12 arm, without
changing the delivered surface. Commit **`46870624`** on `work/recover-rag-evidence-20261126` (not pushed).
Binary `1318198e47e46b08…` (built 15:02 from that tree, no source newer).

## Verdict

**KEEPERS.** Every fix is verified twice: the delivered packs are unchanged on the recorded path, and the
behaviour change each fix makes is covered by a unit test rather than an arm.

| proof | result |
|---|---|
| `cargo fmt --all --check` | clean |
| `cargo test -p zg-engine --lib` | **882 passed**, 0 failed, 28 ignored (874 before + 8 new) |
| delivered packs vs the frozen 24 KiB arm (240 cases) | **240/240 byte-identical** |
| no-drift gate (`nodrift_gate.py`, 368 packs) | **`NODRIFT_OK`** — off 128/128, on 240/240 |
| harness reproduction of the E12 rescore | **800 hits, net(T19) +15, 5 T19 gains / 0 losses, 9 gains / 4 losses, total +30** — exact match |
| `items_cap_bound` now observable | 7/240 on the default arm, 8/240 on the depth-200 packs |

`cargo test -p zg-cli` and `-p zg-transport-mcp` report 0 tests in this environment (their targets are
integration files that self-skip); that is pre-existing and was **not** investigated here.

## Fixes

**FIX-1 — one delivery-size owner.** Defect: `write_verified_pack` re-read `ZVEC_RAG_BYTE_BUDGET` /
`ZVEC_RAG_ITEM_BUDGET` from the environment (`context.rs` before this commit) instead of the resolved
`SelectionPolicy`, and its `unwrap_or(10)` disagreed with `DEFAULT_ITEM_BUDGET = 64`. Fix: the writer and
`rag_budget_select` take `&SelectionPolicy`; the writer's bound is derived in `pack_verification_budget`
(`no_prune` for fragment/direct delivery, policy caps for the legacy selector); the request-scoped budget
is documented in `api/context.rs` as an **opt-in tightening contract**, and `apply_request_budget` says so
too. Test: the diagnostics test asserts the resolved values reach the surface (12 items / 24 KiB from the
lookup), which would fail if the environment were re-read.

**FIX-2 — one item cap.** `rag_budget_select`'s `unwrap_or(10)` and the writer's `unwrap_or(10)` are gone;
`SelectionPolicy::item_budget` is the only source. The legacy selector's effective cap therefore rises from
10 to 64 when the policy says so — recorded as intentional, and with no effect on the recorded path
(`no_prune`, proven by the 240/240 byte identity).

**FIX-3 — fit semantics.** `BudgetCursor::take` broke on the first item that did not fit, silently dropping
every smaller item ranked behind it, while the selectors that build the surface skip and continue. Now a
byte overflow **skips**, and only the item cap ends the walk (it cannot free up again). Tests:
`item_cap_binding_before_the_byte_cap_is_reported_per_request` and the existing budget tests; the path is
not exercised by the 240-case harness today because transports pass `budget: None` — stated in the code
comment so a future reader does not "verify" it by arm.

**FIX-4 — diagnostics, not behaviour.** `SelectionDiagnostics` gained `delivered_items`, `delivered_bytes`,
`distinct_files`, `items_cap_bound` (true when the item cap bound while the byte cap had room). Measured
effect: `items_cap_bound` fires in 7/240 default requests and 8/240 depth-200 requests — the HR04 waste is
common enough to matter, and it is now visible without rescoring packs. CLI footer prints
`delivered=…B/…i`, `files=…`, `cap_bound=…`.

**FIX-5 — durable harness.** `rust/scripts/rag-arm.py`: runs one arm over the five frozen cohorts, always
scores with the imported `run_quality.score` (never reimplemented), records wall/bytes/items/files and the
`selection:` diagnostics, supports `--rescore` (repair a harness defect without re-running the binary) and
`--baseline` (gate numbers: net(T19), gains/losses, total). Two parent-side repairs were needed to accept
historical baselines: `compare()` now reads either `cases` (this harness) or `rows` (the frozen pre-fix
runners), and the pack-difference check tolerates rows without an `items` field.

## What was deliberately not changed

- **Wiring transports to pass a budget** — that changes the delivered surface and needs its own prereg.
- **The item-cap-before-byte-cap waste** — now measured, not fixed; the policy decision (raise the cap,
  or prefer smaller items when bytes remain) is an arm, not a fix.
- **Anything from E7/E10/E11/E9b** — those stay reverted; this lane touched no selection rule.
- **`verify_delivered_ranges` / BOM / sha separation** — they are correct; only their description was
  wrong, and the diagram README now says so.

## Files

`~/.cache/zvec-grep/fix-budget-instrumentation-20261129/`: `arm-default-1318198e/` (240 packs + RESULTS:
770 hits / 927 assertions / 240 byte-identical to the frozen arm), `nodrift/` + `nodrift.log`
(`NODRIFT_OK`), `nodrift_gate.py` (BIN repointed), `rescore-e12/` (harness reproduction), `tests.log`.
Code: commit `46870624`; harness at `rust/scripts/rag-arm.py`.
