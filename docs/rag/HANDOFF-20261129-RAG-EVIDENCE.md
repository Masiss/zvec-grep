# HANDOFF — RAG evidence quality, 2026-11-29

State of the work after the E1→E9 round. Read this first, then
`docs/rag/16-ROOT-CAUSE-AUDIT-AND-NEXT-20261128.md` (why), `docs/rag/EXPERIMENT-LEDGER.md` (what was run,
with receipts) and `docs/rag/adr/` (decisions).

## 1. Where the code is

| | |
|---|---|
| Worktree | `/home/masis/src/zvec-grep-rust-rag-20261126` |
| Branch | `work/recover-rag-evidence-20261126` @ **`a11a28d6`** |
| Pushed? | **No.** 12 local commits, not pushed, no tag. |
| Merged | `experiment/rag-single-tokenizer` (2c) is merged (`d763b2dd`); the branch is kept, do not delete. |
| Tree | clean except one pre-existing doc (`rust/docs/rag-fragment-flow-status-20261126.md`). E7 and E9a were both **reverted**; only their patches and receipts remain. |
| Docs worktree | `/home/masis/src/zvec-grep` on `main`, docs commits `5405a83`, `4ca7ebf`, `43494d6`, `1d6962b`, `b20d0e5`, `4555ce5`. |
| Tests | engine lib **874**/0/28, CLI 183+6, MCP 63, `cargo fmt --all --check` clean. |
| Disk | ~8.5 GB free; `target/debug/incremental` regrows after every agent build — delete it when < 8 GB. |

Local commits, oldest → newest: `30c96d7` (P1+2a) · `52dff88` (anchor `X.cs`) · `3e63622` (flag fix) ·
`f2d157e` (window knob) · `e8ae221` (selection diagnostics) · `5958f9d` (pack path) · `060192c` (verify
delivered bytes) · `8990446` (ambiguous stem) · `fcb9d6f` (freshness split) · `8529570` (P2-2/P2-3) ·
`d763b2dd` (2c tokeniser) · `a11a28d6` (fmt).

## 2. What the round established

**Root cause (two confirmed, two eliminated).** The pack is bound by (a) **rank position** — gold sits at
pool rank 38–1266, median 449, while a 24 KiB pack holds 23–64 fragments — and (b) **delivery unit /
precision** (2.7 % of delivered bytes are gold). Eliminated by measurement: acquisition (18/19 wrong-file
cases have gold in the pool) and selector policy (seven variants).

**Everything selection-side is exhausted.** E1b/fix +19 but does not transfer; E2 inert; E3/E4 window gains
do not transfer; E5 definition rank bonus **0** on the 19 targets; E6 symbol anchoring **0** (the identifiers
that matter are defined in >5 files, so the ambiguity rule — correctly — refuses); E7 entity-granularity
770 = 770 (the index "entity" is the whole impl/file, 10–29 KB); E9a fit-by-clip delivers 63 % of refused
bytes and recovers **0/267** gold pieces; E9c the existing utility selector 769 vs 770.

**Budget.** Live three-arm run: 24 KiB 770, 32 KiB 768 (T19 +4/−0), 48 KiB 779 (T19 +6/−0); assertions per
MiB 133.7 → 100.0 → 67.6. The budget is room-bound for the hard class but the marginal bytes are
inefficient, so 24 KiB stays (ADR 0001) and the productive version of the finding is a **conditional
second slice**, not a bigger default.

**Holdout.** On the fresh L2 corpus (60 cases, 40 gate + 20 reserve) the whole research stack is **neutral**
(124 = 124 after the ambiguous-stem fix). The 20-case reserve is **still unopened** — that is the only clean
promotion instrument left.

**Feature work.** P2-2/P2-3 (excluded ≠ absent; `FileRecord.format/language`) is committed and **verified
end to end**: an index built before the change opens as `compatible v3` and reproduces its stored pack
byte-identically; no format break. Ledger semantics are ADR 0007.

## 3. The single open question

Only one lever is left with a mechanism behind it: **who gets in**, i.e. eviction by evidence density
(E9b). The numbers that justify it: the pack is full at p50 7 B of room when a piece is refused; 125
gold-bearing pieces (120,214 B) are refused across 240 cases and 9 of them are in the 19 targets; the
current policy never compares an item's value against what it displaces.

E9b must not repeat E9c: the objective cannot be `score + coverage − overlap − size` (that is the ranker
again). It has to be **evidence-shaped and per byte** (question-term coverage of the *entity body*,
definition/aspect signal applied at selection time), with the ability to displace a weaker selected item.

## 4. Next actions, in order

1. **E9b — eviction by evidence density.** Opt-in flag, default off. Preregister: T19 net ≥ +5, other 221
   lose ≤ 3, then L2 gate ≥ 124, then open the 20-case reserve. If it fails, the delivery-unit/selection
   line is closed and the answer is product-level (budget or two-stage), not engine tuning.
2. **Two-stage delivery contract** (optional second slice only when the first pack reports an unresolved
   question). Needs the cost harness first, and an owner decision: it changes what the agent sees.
3. **P5 — answer-level + token-cost harness.** Until it exists, no claim of "the RAG got better" is
   verifiable beyond assertion coverage.
4. Housekeeping: move `/tmp/e5-anchor.patch`, `/tmp/e6-symbol-anchor.patch` (and the E7/E9a patches in their
   cache dirs) under `~/.cache/zvec-grep/patches/` if `/tmp` is not durable here.

## 5. Traps this round paid for — do not re-learn them

- A subagent that builds, measures, then edits code and re-measures will report numbers from a **stale
  binary**. A gate is valid only for the exact `sha256` used by the arms (ADR 0004 amendment). Two
  byte-identical arms mean the flag is **inert**, not that the idea failed.
- `cargo build -p zg-cli` does **not** rebuild the `zg` package; "I built it" can be false.
- Long jobs (the 368-pack no-drift gate) must run **synchronously** in one call. A job launched from inside
  a tool call dies with that call; two agents were killed mid-gate this way.
- Never wait with `until ! pgrep -f <script>`: the pattern matches the waiting shell's own command line.
- Binary `sha256(zg)` is **not reproducible** on this host; provenance rests on pack bytes only.
- The exposed 240 cases are regression evidence only. Any gain must reproduce on L2 before it counts.

## 6. Artifacts

- Receipts mirrored in-repo: `docs/rag/receipts/` (98 dirs, 168 documents, INDEX.md).
- Not yet mirrored (created after the mirror): `e7-entity-unit-20261129/`,
  `e9a-fit-by-clip-20261129/`, `e2-window/runs-e8-*`, `e2-window/runs-e9c-utility`,
  `p22-verify-20261129/`, `holdout-l2-20261128/E5-PREREG.md` (result appended). Copy them before pruning.
- Patches of rejected work: `/tmp/e5-anchor.patch`, `/tmp/e6-symbol-anchor.patch`,
  `~/.cache/zvec-grep/e7-entity-unit-20261129/e7-entity-unit.patch`,
  `~/.cache/zvec-grep/e9a-fit-by-clip-20261129/e9a-fit-by-clip.patch`.
- Holdout: `~/.cache/zvec-grep/holdout-l2-20261128/` (FREEZE.json, EVAL-RESULTS.md; reserve untouched).
