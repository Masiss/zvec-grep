# E10 — per-file cap at constant bytes (RECEIPT)

Run 2026-11-29. Prereg (frozen before code): `E10-PREREG.md`, **sha256
`8145bdaed9fa9e4c9f880c65aa1477b9b66208df48385a739c24e5561bf57cec`** (verified before implementing;
no prereg text was edited).

## Verdict

**NEGATIVE / NO-GO on the composite gate** (the frozen gate-6 ladder alone would say INCONCLUSIVE — see the parent note) (`net(19) = +4`, losses in the other 221 cases = **75** (sum −247; one other case gained +1)). It
does not advance: gate 1 (POSITIVE) failed on **both** of its criteria (`net19 >= +5` → 4;
`loss <= 3` → 75), and the only reason it is not classed `NEGATIVE` is the prereg's `+1..+4` band.
Read it as a negative for the idea: the byte-neutral reallocation did **not** shrink the pack
(24,569 B vs 24,500 B median, 100.28 %), the cap bound in **240/240** cases, and it still moved as
many cases down as up — 75 other cases lost 1–7 hits (−247), one other case gained +1, and 2 T19 cases gained 2 each.

Not `ARM_INVALID` and not `DOSE_NULL`, and not `INERT`: the parameter-failure guards all passed, so
this arm *did* test allocation.


> **Parent verification (2026-11-29), authoritative where it differs:** the worker reported "78 losses";
> recounted from `arm-{off,on}/RESULTS.json` the split is **75 cases down (sum −247), 1 up (+1), 2 T19
> up (+4), 144 unchanged**; 78 is the number of *cases whose hits changed*, not losses. The composite
> gate therefore fails on **both** criteria (`net19 +4 < +5`, `loss 75 > 3`) and the parent verdict is
> **NEGATIVE / NO-GO**, not INCONCLUSIVE: a `+1..+4` band that labels a −31 % hit collapse
> (770 → 528) as "inconclusive" is a **defect in the prereg's verdict ladder**, recorded as a ledger rule
> (require `loss <= 3` **and** `gains >= losses` in case count **and** `total >= 0`, not `net19` alone).

## Mechanism as measured

`ZVEC_RAG_PER_FILE_CAP=<N>` (integer; unset / `0` / unparsable = off, with a warning for the latter
two; read once in `SelectionPolicy::from_lookup`, `per_file_cap: Option<usize>`). Seam identical to
E11 v3: after every selector/overlay (including the direct-file overlay) and before the single
request-budget choke point, and only when the transport renders `items`
(`rendered_surface_is_items`, now shared with `apply_request_budget`).

1. **Cap.** Each `relative_path` keeps its lowest-`N`-rank windows in their existing order; the rest
   are dropped and counted.
2. **Refill.** The flattened `group_items` pool is walked in **global rank order**
   (`rank`, then path, then window start), skipping `(relative_path, content_range)` already
   delivered, admitting only candidates whose file still has `< N` delivered windows and whose bytes
   fit the remaining budget. Items are then re-sorted by rank.
3. **Budget.** `request.budget`, or `policy.byte_budget`/`policy.item_budget` when the request sets
   none (the CLI path; 24,576 B / 64 items in both arms). `debug_assert` that the result never
   exceeds either bound.
4. The candidate pool keeps every candidate the pre-selection ranking produced — recall depth,
   ranking, density choice (E11), coalescing (E7) and eviction scoring (E9b) are untouched.

## Arm provenance

| | |
|---|---|
| Binary | `/home/masis/.cache/zvec-grep/rust-target-recovered-20261105/release/zg`, `sha256 b1e3dd5a1b8a3c593d2620be644d577a31abfaaba53d59cf05b210becf99b446` |
| Flag proof | `strings <bin> \| grep -c ZVEC_RAG_PER_FILE_CAP` = **2** (switch + diag sink) |
| Built from | worktree `/home/masis/src/zvec-grep-rust-rag-20261126`, branch `work/recover-rag-evidence-20261126` @ `893832e3` + the arm commit `9dee324c`; no `crates/**/*.rs` newer than the binary (`find -newer` returned nothing) |
| Build | `cargo build --release -p zg`, ORT from `rag-answerability-20261128/port/lib`; 2m11s |
| Arms | **one binary**, `off` = no flag, `on` = `ZVEC_RAG_PER_FILE_CAP=2` + `ZVEC_RAG_PER_FILE_CAP_DIAG_FILE` |
| Env | frozen `PREFLIGHT-v3.1` base environment + TES + answerability + `DIRECT_FILE_HEADERS=1`, `--limit 50 --mode direct --refresh off` |
| Harness | `rag-arch-20261128/e2-window/run_arm.py`, 240 cases, **0 errors** per arm |

### Baseline reproduction (must be read before the table)

The brief and the E11 receipt table expect the off arm at **768 hits / 927 assertions**. This binary
produced **770 / 927**, and it is **per-case identical to E11's own stored off arm**
(`e11-entity-alloc-20261129/arm-off/RESULTS.json`, also 770/927 — that receipt's table quote of 768
does not match its own results file). The 768 comes from `runs-e8-32k`, a **different binary**
(`83acf243…`). So: the harness is consistent and the off arm reproduces the immediately preceding
arm baseline exactly; the 768 quote is a stale number from an older binary, not a harness fault.
Because off and on are the same binary, the Δ below is internally valid; because 770 ≠ 768, nothing
here is compared against the historical receipt's absolute counts.

## Results (240 exposed cases; hits = `semantic_hit_vector` sum)

| | off | on | Δ |
|---|---|---|---|
| total hits | 770 | 528 | **−242** |
| assertions | 927 | 927 | 0 |
| T19 (19) | 9 | 13 | **net +4** (2 gains, 0 losses) |
| other 221 | — | — | **75 losses (−247)**, 1 gain (+1) |
| median delivered bytes | 24,500 | 24,569 | +69 (**100.28 %**) |
| median under-fill | 76 B | 7 B | 0.028 % of 24,576 B |

T19 detail: `B64/rust14 0→2`, `B64/rust22 0→2`; every other T19 case flat (`B64/rust31` 1→1,
`H1/HC22` 4→4, `H2/SC24` 4→4, 16 cases at 0/0). Per-case packs changed in 232/240, hits changed in
78/240 (75 down, 3 up), byte-identical packs 0/240.

## Instrumentation aggregates (`diag-on.jsonl`, 240 rows, mapped to cases by pack directory 240/240)

| counter | value |
|---|---|
| distinct files delivered (after) | 6,969 total, median 27 per pack |
| max windows in one file | **2** in every pack (max 2, median 2) |
| pieces dropped by the cap | **3,117** (240/240 cases) |
| dropped bytes | 1,589,538 |
| refill candidates examined | 92,200 |
| pieces admitted by refill | **2,805** (240/240 cases) |
| items | 9,756 before → 9,444 after (−312, item budget not reached) |
| bytes | 5,833,342 before → 5,893,363 after (**+60,021**, +1.03 %) |
| `cap_bound` | **240/240** (100 %) |

So the cap bound almost everywhere and refill put back 90.0 % of the dropped pieces
(2,805 / 3,117) and slightly *more* bytes than it removed — the reallocation did happen. What it
bought: 2 T19 gains (+4) and 75 losses (−247). The extra 60 KB is the reason it is not byte-exact:
refill admits smaller-than-budget windows greedily (no per-case byte matching), which the prereg
allows (`total bytes <= budget`) but which makes the "constant bytes" label approximate (+1.03 %).

## Gates (prereg wording, applied in order)

1. `net(19) >= +5` **and** `loss(other 221) <= 3` → **FAILED** (net +4; 78 losses).
2. `NODRIFT_OK` on the exact binary hash, then L2 ≥ 124 → **not run, not applicable**: conditional on
   gate 1, which failed.
3. `INERT` if on-packs are byte-identical → **not inert** (0/240 identical; 232/240 byte-changed).
4. `ARM_INVALID` if median bytes `< 99 %` of off, or median under-fill `> 1 %` of 24,576 B →
   **not invalid** (100.28 %; under-fill 7 B = 0.028 %).
5. `DOSE_NULL` if the cap binds in `< 25 %` of cases → **not null** (240/240 = 100 %).
6. Otherwise `NEGATIVE` if `net(19) <= 0`, `INCONCLUSIVE` for `+1..+4` → **INCONCLUSIVE** (+4).
7. Reserve (20 cases) — **still closed, not read**; no default change; nothing pushed.

Explicit: the `+1..+4` band calls this INCONCLUSIVE, but the gain gate's loss criterion failed by a
factor of 26, so this mechanism is **not a candidate for the next round** and the branch is reverted.

## Verification run for this receipt

- `cargo fmt --all --check` → clean.
- `cargo test -p zg-engine --lib per_file_cap` → **5 passed**, 0 failed: off-inert, cap-binds-and-
  refill-restores-bytes (synthetic), refill-never-exceeds-budget, skips-already-delivered, and the
  strict opt-in parse (`2`, ` 3 `, `0`, `two`). The full suite was **not** re-run (time budget); the
  lib compiled and the 902 other tests were filtered out.
- Off-inertness on real data: E10 off and E11 off are per-case identical over 240 cases.

## Not computed

- NODRIFT parity and the L2 partition (conditional on a positive; gate 1 failed).
- The reserve cohort (closed).
- Per-case reason for the 75 losses (which gold file each lost); not attempted inside the time
  budget, and the arm is being withdrawn, so it is recorded as a gap rather than guessed.

## Cost and housekeeping

- One release build (2m11s), two arm runs (off ≈ 8.5 min, on ≈ 8.5 min), peak RSS comparable to E11.
- Branch `work/recover-rag-evidence-20261126`: arm commit **`9dee324c`** → revert **`e323de2c`**
  (`git revert --no-edit`, 4 files, −430 lines); working tree back to `893832e3` plus the pre-existing
  doc modification. Diff preserved as `e10-per-file-cap.patch` in this directory
  (`sha256 3727bba50540e1acf7a3025e43c821f2ffd10281fd7d6879dabfdc4f74ac73d3`). Not pushed, no tag.

## What this round adds

1. Spread is achievable for free at this budget: cap 2 on 240/240 packs, median 27 distinct files,
   refill restoring 90 % of dropped pieces and +1 % bytes — so the earlier "a plain cap evicts 27 %"
   objection is a parameter choice, not a property of the population. **Allocation was tested.**
2. Allocation at a fixed width does not help: −242 hits, 75 losses, +4 on T19. Fair-share packing
   moves the *file* surface, but assertion hits live inside the already-selected windows.
3. Any later per-file/spread policy must be judged with the loss gate first: this arm would have
   looked "promising" (+4) on T19 alone.
