# Pipeline loss — living state (update in place, do not fork)

**Last updated 2026-12-01.** Read this before re-measuring anything about where gold dies in the
query pipeline. Everything below is measured on the accepted Rev7 `v3` trace (240 cases / 301 spans /
212 667 gold B, manifest `e0ad727c…`, gold `5506e5df…`) unless a row says otherwise. Every number has a
script in `~/.cache/zvec-grep/rev7-waterfall-20261201/`; none of them runs retrieval.

`v3` was produced on `work/recover-rag-evidence-20261126` at `c5051e38`; `main` has a different (older) selection architecture, so read the code anchors by symbol name there. Trace dumps: `~/.cache/zvec-grep/l3-stage-trace-20261130/v3/{dumps,packs}/instrumented-on/`.

## 1. Established — do not re-measure

| quantity | value | source |
|---|---:|---|
| gold total | 212 667 B / 301 spans / 240 cases | `stage-loss-20261130/stage-loss.json` |
| control packs deliver | 161 751 B (76,1 %), 770 hits, 229 full spans | stage-loss + frozen scorer |
| gold inside a loaded entity | 196 255 B (92,3 %) | `loss_attribution.py` |
| gold inside a pool slice | 181 351 B (85,3 %) | `waterfall.py`, `outside_pool_split.py` |
| delivered from the pool | 158 756 B | cross-tab |
| overlay delivers outside the pool | 2 982 B | cross-tab |
| **total lost** | **50 916 B (23,9 %)** | 212 667 − 161 751 |

Loss by stage (mutually exclusive, sums to 50 916):

| stage | B | % gold | % of loss | cases / paths |
|---|---:|---:|---:|---|
| 1 recall — no loaded entity covers the bytes | 13 887 | 6,5 | 27,3 | 37 / 30 (split below) |
| 3→4 slice — entity loaded, its slice never pooled | 14 447 | 6,8 | 28,4 | 10 / 9 |
| 5 selector — pooled, cut by 24 KiB / 64 item | 22 582 | 10,6 | 44,3 | 30 / 28 |

Stage 1 splits into **8 098 B** where a fragment of the file was hit but no retrieved entity covers the
bytes (25 cases / 20 paths), and **5 789 B** where no fragment of the file was hit at all (12 cases /
10 paths). Every file in the second group is loaded in 2–58 other cases of the same corpus ⇒ these are
query-level recall misses, **not file-level index gaps**; byte-level index coverage is settled further
in §7.

Concentration: `B64-csharp15` 7 531 B and `B64-csharp10` 6 809 B carry 28,2 % of all loss and 70 % of the
slice bucket; `B64-rust2` 3 469 B and `v31-H3C11` 2 196 B lose everything to the selector cap.

## 2. Accounting: cross-tab, edge cells, overlay

Exact cross-tab over (in entity, in pool slice, in pack); the seven populated cells sum to 212 667:

| in entity | in pool | in pack | B | share | what it is |
|---|---|---|---:|---:|---|
| yes | yes | yes | 158 756 | 74,7 % | delivered from the pool |
| yes | yes | no | **22 582** | 10,6 % | stage 5 — selector cap |
| yes | no | no | **14 447** | 6,8 % | stage 3→4 — slice never pooled |
| no | no | no | **13 887** | 6,5 % | stage 1 — no entity covers |
| no | no | yes | **2 512** | 1,2 % | direct-file overlay only |
| yes | no | yes | **470** | 0,2 % | overlay header inside a loaded entity |
| no | yes | yes | **13** | 0,0 % | 3-byte BOM tails |

The two odd “yes/no/yes” cells are not selector wins:

| cell | why |
|---|---|
| **470 B** | a direct-file overlay header lands inside a *different* entity's loaded range while no offered slice covers it. `H2-SC22`, `EmpPlanController.cs`: gold span `557–1 130`, entity `460–8 041`, offered fragment slice `5 035–6 838`, pack header `[3, 1 027)`. Source: `H2-SC22.jsonl` + pack. |
| **13 B** | the window extends 3 B past the entity range because of the BOM shift, so the last 1–3 B of a gold span fall on the delivered side. `H1-HC15`, `LocalService.cs`: entity `688–1 094`, window/pack `691–1 097`, gold span `680–1 095`; bytes `1 094` are outside the entity but delivered. `v31-H3C13` and `v31-H3C15` add two 3-byte tails each (`16 804–16 806`, `17 721–17 723`, `854–856`). Source: same dumps. |

**2 512 B overlay-only** is the rest of the overlay's 2 982 B: no loaded entity and no pool slice covers it, only the direct-file header does. So `2 982 = 2 512 + 470`; the overlay is a real delivery path for stage-1 bytes, but only 470 B of it overlaps an entity the pipeline had already loaded.

**Superseded table:** `outside_pool_split.json` (`a39b6aed…`) still reports `14 917 / 8 204 / 8 195`.
It tests windows/entities *before* pack delivery, so it counts the 470 B and 2 512 B overlay bytes as
lost. Do not quote those three numbers; the corrected split is in §1 and §7.

## 3. Mechanism with code anchors

Recall returns **fragments**, not files or entities; fusion keeps every fragment; loading fetches the
**whole entity** and hands on only the fragment's byte slice; selection re-packs those slices three
times; the overlay may add headers from outside the pool; the writer verifies and writes the result.

| step | code anchor (line numbers drift; symbols are authoritative) | behaviour |
|---|---|---|
| recall routes + adaptive depth | `pipeline.rs:526`, constants `:40-46` | FTS and vector routes; initial depth 200, ×2 growth to 2 000, target `5×limit` (min 50); stop on target, no saturation, or max depth |
| Rev7 file-scoped pass (default off) | `pipeline.rs:744` `maybe_collect_file_scoped_recall` | ≤2 shortlisted files × 4 new FTS fragments inserted before fusion; 480 calls in phase 2 |
| fusion — no truncation | `load_fragment_candidates`, `pipeline.rs:747`; `fuse_candidates`, `:817` (traced `:1174`, `:1253`) | every fused fragment is loaded; `limit` only fills the trace field `returned_by_limit` (`:1244`), it does not cut candidates |
| load then slice | `context_item_target` → `slice_text`, `context.rs:1021-1083` | whole entity is loaded (some are 41 KB), but the pool item is only the fragment's byte range |
| selection pass 1 — baseline | `fragment_recovery.rs:162` | coverage/rank walk under 24 KiB / 64 items |
| selection pass 2 — A0 | `fragment_recovery.rs:183` | TES/answerability actions + baseline actions, re-packed under the same caps |
| selection pass 3 — Final | `fragment_recovery.rs:192` | reserves + A0 actions, re-packed; result is the selector output before overlay |
| overlay | `direct_file.rs:69`, called at `context.rs:302` | direct-file headers/windows added after selection |
| writer | `context.rs:1114` `write_verified_pack`, budget `:532` | re-reads and verifies delivered byte ranges; does not expand to the entity (92,3 % of delivered ranges equal the candidate range) |

Waterfall through those passes: offered **181 351** → baseline **127 489** → A0 **141 218** → Final
**159 010** → written **161 751**. The later passes recover **35 079 B** of the baseline's skips but drop
**3 558 B** the baseline had kept, so “Final” is a re-pack, not baseline-plus-additions.

**Worked example (stage 3→4, `H3-TC22`, `EmployeeOptionCommand.cs`):** gold span **3 482–3 954** (472 B); a covering entity was loaded with `entity_range` **284–4 438**, but the returned fragment was `Byte(0, 1800)` → content range **287–2 087**, and the pack delivered **[3, 1 027)** + **[1 027, 1 858)**. The whole entity was in hand, but its offered slice and every delivered item stop before byte 3 482. Source: `H3-TC22.jsonl`, `H3-TC22.pack.json`.

## 4. Not established

- Byte-level index coverage for the residual **913 B / 2 paths** of the stage-1 “no raw hit” bucket (§7): no fragment covering them was loaded in any of the 240 cases. The other 4 876 B are proven index-present by the same probe.
- How stage-1 and 3→4 losses divide between index segmentation and ranking inside a single entity; anything assertion-level for intermediate stages (the frozen scorer only scores written packs).
- Whether any of this transfers: the 240 cases are exposed, and the L2 partition is exhausted (`INCONCLUSIVE_BY_DESIGN`, headroom 1 span). No transfer and no P5/answer-quality claim follows.

## 5. Stage 3→4 attack — no lever yet, and the design that would make one credible

**No lever exists yet.** The band is 14 447 B (70 % in `ApproveCommand.cs` 5 208 B and `SettingController.cs` 4 921 B); the mechanism is deterministic only in the narrow sense that the entity was already loaded and a *sibling* slice is missing. “Deliver the whole entity” is excluded because E7 measured entity bodies under a 4 KiB cap as **NEGATIVE** (`net(T19) = 0`, reverted, 4 096 B cap); a new slice rule must be narrower than the entity.

If this band is attacked, the measurement design must prevent a lucky win:

| requirement | rule |
|---|---|
| gold-blind candidate rule | may look at the query, the loaded entity, its fragments and their geometry; **never** at gold spans, `cov_pack`, or the answer |
| firing rate vs yield | report separately: cases/entities where the rule fires, and `G_new` gold bytes per fired case; a rule that fires in 240/240 cases and adds 0 B is inert, not positive |
| effect size | per-case paired deltas, paired bootstrap 95 % CI (10 000 resamples, seed `20261129`), `σ_diff`, and the 240-case MDE `≈ 43,4·σ_diff` hits; pre-register the gate before seeing the result |
| case-disjoint | pilot to measure headroom, dev to close the rule, test fired **once**; measuring headroom on the test set *is* the shot (L2/A+ lesson) |
| leave-one-file-out | report both with and without `B64-csharp15` + `B64-csharp10`; they carry 70 % of the band, so an aggregate win may be two files |
| guard | `G_lost = 0` on the new arm (the guard phase 2 used), plus 770 hits / 229 full spans must not regress |

## 6. Stage 5 attack — every closed lever, the oracle ceiling, and why budget is not the answer

The band is the largest (22 582 B / 44,3 % of loss), but every deterministic ordering lever is already measured:

| lever / probe | measured result | status | source |
|---|---|---|---|
| BM25 + symbol/definition bonus | **763 vs 770** hits (−7), spans 231 (+2); `|−7|` < MDE 11,2 ⇒ no effect claim; prereg's adoptability rule makes it harmful | closed | `EXPERIMENT-LEDGER.md` P-relevance-branch; `~/.cache/zvec-grep/relevance-branch-20261130/RECEIPT.md` |
| declared windows | ceiling **6 spans** under the loose rule (1 under the frozen rule) vs prereg ≥8 | parked/dead | `docs/rag/receipts/e1-declaration-windows-20261130/NOT-RUN.md` |
| enclosing symbol | usable ≤4 KiB: **0** nearest symbol, **1** ancestor container (2 = whole file) | closed | `~/.cache/zvec-grep/enclosing-symbol-20261130/RESULT.md` |
| depth | d200 gives **800 hits / 240 spans** (+30, net T19 +15) at +82 % CPU; L2 check has only 8 assertions of headroom ⇒ **no transfer demonstrated**, non-transfer reading unverified | closed as default lever | `receipts/e12-recall-depth-20261129/RECEIPT.md`; `receipts/d200-rerun-20261130/RECEIPT.md` |
| writer | 92,3 % of delivered ranges equal the candidate range; engine pack 240 vs rank-order emulation 161 under the old counter | excluded | `receipts/layer0-writer-20261130/RECEIPT.md` |
| 24 → 32 KiB | 770 → **768 (−2)**, T19 **+4/−0**, 32 768 B | not a fix | `docs/rag/pipeline/17-ENTITY-GRANULARITY-AND-BUDGET-PLAN-20261129.md:108-110`; `adr/0001-delivery-budget-24kib.md` |
| 24 → 48 KiB | 770 → **779 (+9)**, T19 **+6/−0**, 49 152 B | token purchase, not engineering | same |
| assertions / MiB | **133,7 → 100,0 → 67,6** at 24/32/48 KiB | diminishing | same |

The oracle ceiling is **27 spans / 22 582 B**: even perfect ordering cannot reach the 28 334 B that never entered the pool, and it converts 18 `outside-slice` + 9 `in-ceiling` spans. The ordering-only byte cost is the **14 541 B lower bound** (the 24 KiB ceiling with perfect order, 8 `in-ceiling` + 8 `outside-slice`). Raising the budget does not reach it: at 32 KiB the total *falls* by 2 while T19 +4/−0, and at 48 KiB the net +9 costs 49 152 B and drops to 67,6 assertions/MiB. The 19-case room-bound class does improve monotonically (+4 at 32 KiB, +6 at 48 KiB, zero losses), but that is a token purchase; the unpatched 48 KiB arm on the later frozen binary is 776 (+6), not 779. Budget is therefore not the lever; ordering is.

## 7. Stage 1 attack — the 5 789 B file-level bucket

| evidence | value | source |
|---|---:|---|
| file-level loss (no fragment of the file returned) | **5 789 B**, 12 cases / 10 paths | `~/.cache/zvec-grep/stage-loss-20261130/RECEIPT.md` (Addendum) |
| every affected file loaded in other cases | 2–58 cases; largest `clap_derive/src/dummies.rs` 1 669 B (38), `escaped-positional.rs` 1 006 B (7), `OrganizationManyTree.cs` 712 B (58) | same |
| phase-2 file-scoped FTS (exposed 240) | `G_new` **1 699**, `G_lost` **0**, `G_new_absent` **1 663**; 770 → 782 hits, 229 → 235 full spans | `receipts/rev7-file-scoped-phase2-20261201/RECEIPT.md` |

**Index-level coverage — partly settled, residual UNKNOWN.** A cheap offline probe (loaded fragment
ranges from all 240 cases; no retrieval, no index read) shows **4 876 B of the 5 789 B (84,2 %) are
covered by a fragment the engine has loaded in another case**, so those fragments exist in the index
and this query simply did not return them. The residual **913 B on 2 paths** — `CbGloneMany.cs` 691 B
and `clap_builder/src/util/any_value.rs` 222 B — is **UNKNOWN**: no covering fragment was ever loaded.
Probe: `~/.cache/zvec-grep/loss-state-20261201/l1_coverage_probe.py` (`f7a44838…`) →
`l1_coverage_probe.json` (`f469e6d9…`).

**Cheapest probe that would settle the residual:** enumerate the index's fragment ranges for those two
file IDs (read-only `load_search_hits`/fragment metadata, no query, no model, no build) and intersect
them with the 913 gold bytes. A covering fragment ⇒ recall/ranking missed an indexed fragment; none ⇒
index segmentation. No such probe script is retained yet, so this line stays UNKNOWN rather than guessed.

**Measured offline from the existing E12 packs (no new run): `--limit 200` recovers 2 298 B of the
5 789 B stage-1 bucket (39,7 %).** Same pack files, same gold table; the limit-200 arm's packs were
already on disk at `~/.cache/zvec-grep/e12-recall-depth-20261129/arm-on/<case>/pack.json`. So the
cheapest stage-1 lever is a request parameter, not a mechanism. Its known cost is recorded in `E12`:
770 → 800 hits, `net(T19) +15`, verdict `GATE_MISSED_ON_LOSS` (missed `loss ≤ 3` by one case), so it
cannot ship alone without addressing that loss criterion.

Cross-tab of the 5 789 B by index presence × whether `--limit 200` brings the byte back:

| index presence | `--limit 200` | B | reading |
|---|---|---:|---|
| fragment exists | recovers it | **2 298** | pure recall depth: the fragment was there, the cut was too early |
| fragment exists | does not recover it | **2 578** | representation/query miss: depth does not help |
| unverified | does not recover it | **913** | may be an index segmentation gap, needs an index read |

So stage 1 is **84 % a recall problem, not an index gap**, and only about half of it is depth-limited.

**File-targeting code is not the answer here.** The phase-2 file-scoped arm put **1 503 of its 1 699 B**
`G_new` into files the direct-file overlay already targets (88,5 %), i.e. it deepens named files instead
of reaching missed ones.

## 8. Answering a question about this file in under a minute

| question | command | runtime / peak RSS | output |
|---|---|---|---|
| what are the five stage totals? | `python3 ~/.cache/zvec-grep/rev7-waterfall-20261201/waterfall.py > /tmp/wf.json` | 3,2 s / 18,8 MB | offered 181 351 → written 161 751 |
| where did each lost byte die? | `python3 …/loss_attribution.py > /tmp/attr.json` | 3,2 s / 54,7 MB | delivered 161 751, L3 14 447, L4 22 582, L1 13 887 |
| is the stage-1 bucket an index gap? | `python3 ~/.cache/zvec-grep/loss-state-20261201/l1_coverage_probe.py` | 5,5 s / 26,4 MB | `l1_coverage_probe.json` (§7) |
| which bytes are overlay-only / edge cells? | `python3 ~/.cache/zvec-grep/loss-state-20261201/cells.py` | 3,9 s / 14,2 MB | the seven cross-tab cells |

Timings are from `~/.cache/zvec-grep/loss-state-20261201/timings.txt` (`4e2fe83b…`).

Invariants to assert on every rerun, because a silent coordinate drift invalidates every number:
`loaded.entity_range` and `context_group_items.range` pair on `fragment_id` with delta `(0, 0)`
(92 200 pairs, 0 unmatched), raw fragment ids map to a path with 0 unmapped, the five buckets sum to
212 667 while the pool reproduces 181 351, and the control stays 770 hits / 229 full spans. The
waterfall script itself asserts the manifest is `status: OK` with 0 trace failures. If any invariant
fails, stop; do not reinterpret the output.

Kept scripts/hashes: `waterfall.py` → `waterfall.json` (`c7b376c9…`), `outside_pool_split.py` → `outside_pool_split.json` (`a39b6aed…`, **superseded totals**, §2), `loss_attribution.py` (`68f02e4c…`); all offline, reading only the frozen v3 trace and gold table.

## 9. Where to attack, ranked (reasoning, not a new commitment)

1. **Prerequisite, not a lever: a new confirmatory set.** Nothing below can be *confirmed* on the
   exposed 240. The owner-level decision to open a pilot/dev/test corpus is the actual blocker.
2. **Stage 3→4** — largest concentrated win (14 447 B, 70 % in two C# files), mechanism is
   deterministic (sibling slices of an entity that was already loaded), and it is not the band the
   already-closed levers addressed. Caveat: E7 (entity bodies under a 4 KiB cap) failed, so the slice
   rule must be narrower than “deliver the whole entity”.
3. **Stage 1 file-level** — 5 789 B, and the only band with a *measured positive* mechanism under a
   prereg (phase 2 file-scoped FTS: `G_new` 1 699, `G_lost` 0). Extending it is cheap but capped.
4. **Stage 5** — largest band (22 582 B) but every deterministic ordering lever is already recorded as
   closed (BM25/symbol bonus, declared windows, enclosing symbol, depth, writer), and the band's
   ceiling is the oracle's 27 spans / 22 582 B, which no method has reached.

## 10. Changelog

- 2026-12-01 — created. Waterfall (`P-stage-waterfall`), per-stage attribution, funnel and
  concentration added; an earlier 14 917 / 8 204 / 8 195 split was withdrawn as mis-attributed (its
  totals were right). `P2-file-scoped` verdict recorded: `SIGNAL_MET`, `G_new` 1 699 / `G_lost` 0.
- 2026-12-01 — enriched in place: code anchors and a traced stage 3→4 worked example; cross-tab edge
  cells (470 B, 13 B) and the 2 512 B overlay-only split explained; stage 3→4, 5 and 1 attack designs;
  the stage-1 index-coverage probe (4 876 B present / 913 B UNKNOWN); a one-minute recompute block.
- 2026-12-01 — added the offline `--limit 200` measurement for the stage-1 bucket (2 298 / 5 789 B recovered, from existing E12 packs) and the overlay-redundancy number (1 503 / 1 699 B).
- 2026-12-01 — added the stage-1 cross-tab (index presence × limit-200 recovery: 2 298 / 2 578 / 913).
- 2026-12-01 — appended §11 “Dogfood and delivery unit”: 8-task pilot (6/8 lenient, 2/8 → 4/8 strict with
the prose cap), 42 % → 18 % prose, 92,3 % in loaded owners vs 76,1 % delivered, and the two named
delivery-unit failures. Section numbers in this file have drifted (two §9s, changelog numbered 10); the new
section is appended as §11 without renumbering history, and sections should be cited by title, and its arithmetic open question about
16 412 / 16 182 / 14 611 B is left open rather than resolved.

## 9. Correction (2026-12-01, later the same day): 86,7 % was the ceiling of the *candidate set*, not the pipeline

The ceiling above was computed as "gold reachable by perfect ordering over what retrieval offered". An
oracle that may load **any whole entity present in the index** — chosen with knowledge of the gold, under
the same 24 KiB — gives a different picture on the same 240 cases:

| selection universe | gold covered | complete cases | mean bytes used |
|---|---:|---:|---:|
| shipped pack | 161 751 (76,1 %) | 171 | ~24 500 |
| owners **already loaded in that case**, whole, perfect choice, 24 KiB | **194 684 (91,5 %)** | **173** | — |
| any owner in the index, whole, perfect choice, 24 KiB | **210 866 (99,2 %)** | **203** | 3 778 |
| any owner in the index, whole, perfect choice, 64 KiB | 211 051 | 228 | 7 834 |

Decomposition: **32 933 B** sit in owners the case already loaded but never delivered (reach 76,1 → 91,5 %,
worth only **+2 complete answers**); **16 182 B** sit in owners the case never loaded but the index holds
(worth **+30 complete answers**, 173 → 203). The 1 801 B outside every entity is the index-gap residue.

**So the bottleneck is which owners get loaded, not the delivery budget and not the granularity.** Delivery
levers were the wrong target: on this data they are worth ~2 answers, while owner reach is worth ~30. This
inverts the ranking used earlier today and supersedes the 86,7 % ceiling as a planning number — that number
remains correct only as "ceiling given the current candidate generation".

Caveat, stated once: the oracle knows the gold and may load owners that some *other* case loaded, so it
establishes reach, not a method. Candidate generation, item-cap feasibility and fragment offering are still
unproven; the 64 KiB row also shows the cap binds for 25 of the 240 cases.

## 11. Dogfood and delivery unit (2026-12-01)

*Numbering note: this file already carries two §9 sections and a `## 10. Changelog`. This section is
appended as the newest §10 rather than renumbering history.*

Gold-byte coverage cannot see whether a delivered pack answers a question. The dogfood pilot replaces it with
a task-level metric on a corpus this pipeline never tuned on (`BurntSushi/ripgrep`, 173 files, 5 453
entities; the `ZVEC_RAG_*` flag profile is the one set in `~/.cache/zvec-grep/dogfood-20261201/pilot.py`,
not the un-flagged product default): 8 real tasks, one query each, packs 24,0–24,6 KiB, four blind readers
who see only pack text and may request one extra read. Source:
`docs/rag/receipts/dogfood-20261201/RESULT.md` (commits `0c8a104c`, `9def5371`), packs in
`~/.cache/zvec-grep/dogfood-20261201/runs-{off,cap15}/`.

| metric | cap off | 15 % prose cap |
|---|---:|---:|
| first-pack success, lenient (cited range is in the pack) | 6/8 | 6/8 |
| **first-pack success, strict (the implementation is in the pack)** | **2/8** | **4/8** |
| prose share of delivered bytes | 42 % (83 046 B) | 18 % (34 366 B) |

The strict column is what moves. The lenient number is flat because the cap converts two prose-backed
answers (D1, D2) into code-backed ones and loses two prose-backed ones (D7, D8) — the aggregate hides both
the gain and the loss. D2's heuristic body in `crates/core/flags/hiargs.rs` goes from 7/29 to 21/29 covered
lines, so the prose-crowding hypothesis held there; n = 8, one repository, one reader per pack, and the
scoring was done by an LLM, so this is a mechanism measurement, not a ship decision.

**Delivery unit.** 92,3 % of gold sits in owners the pipeline already loads (§1) while only 76,1 % is
delivered: 198 owner-complete cases against 171 pack-complete ⇒ **27 cases** where the material is in hand
and the unit boundary loses it. This is consistent with §9, not a contradiction of it: perfect choice of
whole owners *among those already loaded* reaches 194 684 B / 173 complete, so re-selecting the same owners
buys only ~2 of the 27.

Paths are relative to the pilot checkout `~/.cache/zvec-grep/dogfood-20261201/repo`.

| task | delivery unit | what the first pack contained |
|---|---|---|
| D3 `--files` | `impl Flag for Files`, `crates/core/flags/defs.rs:2137` | indirect mentions only; gold lines **0/3** covered, cap-off and cap-on |
| D2 thread count | `default_thread_count`, `crates/core/flags/hiargs.rs:1367` | only the `self.threads` getter; the deciding heuristic body is absent and one follow-up read was needed |

Both are decision bodies: the answer is a branch/`update` body, not a name or a doc sentence. The prose cap
fixed the *contest* for D2 but not the *boundary* for D3.

**Open question — three numbers for the same quantity do not reconcile.** "Gold in owners no case loaded"
is **16 412 B** = 212 667 − 196 255 (`docs/rag/receipts/owner-nomination-20261201/RESULT.md`). §9's
correction instead reports **16 182 B** in owners the case never loaded, plus **1 801 B** outside every
entity, which sums to 17 983 B > 16 412 B; and the same section's all-owner oracle implies 210 866 −
196 255 = **14 611 B**. One of the three premises is mis-stated. Until it is re-derived, treat **16 412 B**
as the measured residual and do not cite 16 182 / 1 801 / 14 611 as a decomposition.

**What this does not establish.** No transfer: the 240 cases are exposed, the pilot's stratum "c" (no loaded
entity from the gold path) is empty in all 93 pilot cases, and the pilot therefore cannot test acquisition
at all (`docs/rag/receipts/declaration-unit-20261201/REVIEW-GPT62SOL-20261201.md`).

