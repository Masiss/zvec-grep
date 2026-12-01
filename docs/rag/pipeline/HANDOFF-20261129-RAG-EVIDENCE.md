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

## 3. The open questions, in the order that makes sense

### 3a. What the packs actually look like (measured over the 240 exposed packs, current policy)

- **19 distinct files per pack** (mean 20.5, max 53), ~40 windows, mean window **613 B**.
- **8 windows on the busiest single file** (p90 14, max 43): a handful of files take 20–35 % of the bytes.
- So the policy is **depth-first by rank with no per-file or per-entity limit**, and the pack is *full*
  (p50 7 B of room at a refusal) of **repeats of a few files**, not of distinct evidence.

### 3b. Three designs share the word "entity"; only one is untested

| design | allocation unit | delivery unit | status |
|---|---|---|---|
| E7 | fragment | entity body (coalesced) | **dead** — body is 10–29 KB; 1,061 groups over cap; 19 changed unions moved 0 assertions |
| E10 | fragment | fragment, per-file cap (start 2) | untested; crude proxy for the same idea |
| **E11** | **entity** | **the best fragment inside it** | **untested and recommended first** |

**E11** — rank entities as units, give each selected entity a small budget (start 2 windows), and inside it
choose the window with the highest aspect/definition density (declaration line, body head) rather than the
window that happened to rank highest globally. Not E2: E2 applied that choice only inside an *anchored*
file, so it never fired for questions that name no file. E11 applies it to every selected entity.

Why it is the best remaining bet: `delivered-but-wrong-span` is measured at 3/11 control cases — right file
in the pack, answering window missing — and it is possible only because entity identity is not a selection
unit today. E11 makes the "which 600 B of this function" decision at a scale where definition/aspect
signals are decisive, which is exactly what E5/E6 could not do at global rank (they cannot lift rank 449
into the head; inside one function they only have to pick between a few windows).

Risks to measure: (a) the answer may sit in a later code path of a long function, so a head-biased choice
can miss it; (b) scoring an entity as "best fragment rank" degenerates E11 into E10.

### 3c. The policy lever that remains after E11

If E11 fails, the only selection lever with a mechanism is **eviction by evidence density (E9b)** — the pack
is full at p50 7 B, so admitting a refused piece requires displacing a selected one, and 125 gold-bearing
pieces (120,214 B, 9 of them in T19) are refused across 240 cases. It must not repeat E9c: the objective
cannot be `score + coverage − overlap − size` (that is the ranker again), it has to be evidence-shaped and
per byte.

## 4. Next actions, in order

1. **E11 — entity allocates, fragment delivers.** Opt-in flag, default off. Preregister: T19 net ≥ +5,
   other 221 lose ≤ 3, `NODRIFT_OK` on the *same binary hash the arms use*, then L2 gate ≥ 124, then open
   the 20-case reserve. Instrument: how often the chosen window differs from the rank-first window, and how
   often the gold window is inside a selected entity but was not chosen (that second number is the direct
   measure of whether local choice works).
2. **E10 — per-file cap** (fallback if E11's entity scoring degenerates): `ZVEC_RAG_PER_FILE_CAP=2`, same
   gates. Read the R4b prereg first — a fair-share/per-file cap was proposed there; if it was measured,
   restate its evidence instead of re-deriving it.
3. **E9b — eviction by evidence density** (see 3c), same gates.
4. **Two-stage delivery contract** (a second slice only when the first pack reports an unresolved question):
   needs the cost harness and an owner decision, since it changes what the agent sees.
5. **P5 — answer-level + token-cost harness.** Until it exists, no claim of "the RAG got better" is
   verifiable beyond assertion coverage.
6. Housekeeping: move `/tmp/e5-anchor.patch`, `/tmp/e6-symbol-anchor.patch` (and the E7/E9a patches in their
   cache dirs) under `~/.cache/zvec-grep/patches/` if `/tmp` is not durable here.

**Budget stays 24 KiB** (ADR 0001) for all of the above, so that a gain cannot be confused with "more room".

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

- Receipts mirrored in-repo: `docs/rag/receipts/` (98 dirs + the five added later: `rebase-2c-20261129`,
  `p22-verify-20261129`, `e7-entity-unit-20261129`, `e9a-fit-by-clip-20261129` (with its `clip-diag.jsonl`),
  and `E5-PREREG.md`), plus `receipts/patches/` (E5, E6, E7, E9a rejected diffs).
- Still cache-only, copy before pruning: `e2-window/runs-e8-{32k,48k}` (results only, packs are large) and
  `e2-window/runs-e9c-utility`.
- The two receipts that the agents never wrote (2c merge, P2 ledger) were written by the parent from
  verified facts and are mirrored; neither claims anything unverified.
- Patches of rejected work: `/tmp/e5-anchor.patch`, `/tmp/e6-symbol-anchor.patch`,
  `~/.cache/zvec-grep/e7-entity-unit-20261129/e7-entity-unit.patch`,
  `~/.cache/zvec-grep/e9a-fit-by-clip-20261129/e9a-fit-by-clip.patch`.
- Holdout: `~/.cache/zvec-grep/holdout-l2-20261128/` (FREEZE.json, EVAL-RESULTS.md; reserve untouched).

---

## Addendum — E11 measured, 2026-11-29 (after §4.1 was executed)

E11 as specified here was **rewritten twice before any run** because the frozen rule was vacuous, then
confounded; only v3 was implemented. Read the prereg's two amendment blocks before trusting any sentence
above about E11:

- `docs/rag/receipts/e11-entity-alloc-20261129/E11-PREREG.md` (v3 `0994eff2…`),
- `docs/rag/receipts/e11-entity-alloc-20261129/RECEIPT.md`,
- `~/.cache/zvec-grep/e10-per-file-cap-20261129/PRIOR-EVIDENCE.md` (the prior-evidence pass that killed v2).

**Verdict NEGATIVE at the dose that was actually legal.** `net(T19) = 0`, loss(221) = 1 (`B64/rust29`
2 → 0), total −2 hits over 240. The local choice is real and cheap (8,147 delivered entities, 1,305
density-eligible replacements, every case has candidates, 84 swaps in 68 packs, item count and bytes
never grow) — but **1,221/1,305 eligible swaps were refused by the "incoming window must not be larger"
invariant**. So this round falsifies *byte-neutral* local choice; it does not falsify local choice when
bytes may trade, and it does not make §3b's entity-budget idea dead — it makes the **exchange rule** the
open problem.

Consequences for §4, in order: (1) E10 next but **only as a constant-bytes arm** — a plain cap evicts
13.0 items / 6,612 B (27.3 %) per pack with ~9 candidates left, which is the under-fill parameter failure,
not a negative; (2) E9b's eviction-by-density must be framed as a byte **exchange** (denser-in for
less-dense-out, budget constant), never as `score + coverage − overlap − size`; (3) the `rust29` 2 → 0
regression is a named case to inspect first; (4) E8's budget run and the 20-case reserve stay untouched.

### Addendum 2 — E10 measured, 2026-11-29

E10 (per-file cap) was run **as a constant-bytes arm** (cap 2 + rank-order refill from the pool), because
the prior-evidence pass showed a plain cap evicts 27.3 % of the bytes with ~9 candidates left — the
under-fill parameter failure, not a negative. Prereg `8145bdae…`, receipt
`docs/rag/receipts/e10-per-file-cap-20261129/RECEIPT.md`, arm `9dee324c`, reverted `e323de2c`.

**Result: hits 770 → 528 (−242, −31 %).** 75 of the other 221 cases lose 1–7 hits (−247), one gains +1,
T19 is **net +4** (two cases 0→2). Cap bound in 240/240 packs, refill restored the bytes (median 24,569 B,
100.28 %), so this is not under-fill and not `DOSE_NULL` — **allocation at fixed width was genuinely
tested and it destroys head quality**. Same sign as R4b's fair-share cap on its own cohort.

Two consequences that override parts of §4:

1. **E9b is now weak.** `eviction by evidence density` moves bytes the same way E10 did (admit pool
   pieces, displace selected ones); E10 admitted 2,805 pool pieces, replaced 3,117 selected ones and lost
   242 hits. If E9b is run at all it must be a **narrow exchange** (density-gated, ≤1–2 per request,
   never in the head), and its prior probability is low. Do not run it as "the last lever with a
   mechanism" without acknowledging this.
2. **The remaining verifiable paths are not selection-side.** `P5` (answer-level + token-cost harness)
   and the two-stage delivery contract are the only ones that can show whether any of this matters to an
   agent; both need an owner decision. Budget stays 24 KiB (ADR 0001).
3. Ledger rule 5 is new: a verdict ladder may not rest on a net alone (`loss <= 3` and
   `gains >= losses` and `total >= 0`). E10 is the case that motivated it.

### Addendum 3 — E9b measured, 2026-11-29: re-allocation inside 24 KiB is exhausted

E9b was run as the narrow version the E10 result forced: **2:1 intra-entity exchange** (two signal-free
windows of one entity out, one declaration-bearing window of the same entity in, byte-non-increasing,
≤2 per request). Prereg `88adce8a…`, receipt `docs/rag/receipts/e9b-entity-exchange-20261129/RECEIPT.md`,
arm `cdb407d5`, reverted `adb91bed`.

**Result: `net(19) = 0`, 5 other cases down by 12 hits, 0 up, total 770 → 758.** 57 exchanges landed in
51/240 cases, which is 21.25 % — just under the frozen 60-case dose floor, so the prereg's class is
`DOSE_NULL`; the direction is nevertheless negative and the parent records it as **NO-GO in practice**.
A threshold miss does not launder a negative.

**The three arms together settle a question the handoff left open.** All three tried to re-allocate the
same 24 KiB: E11 (1:1 density swap) 0 hits, E10 (per-file cap + refill) −242, E9b (2:1 exchange) −12;
`net(19)` 0, +4, 0. Ranking-side and packing-side are both exhausted at this budget. What remains is
**the list the choice is made from** (recall depth — measured today: `--limit 200` changes 17/18 packs,
still ≤ 24,576 B delivered, +82 % CPU) and **the metric the choice is optimised for** (P5). Do not open
another packing-rule arm without a new metric to judge it.
