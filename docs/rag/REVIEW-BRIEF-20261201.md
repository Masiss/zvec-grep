# Review brief — RAG evidence pipeline, upgrade plan wanted

**Audience:** a senior reviewer/architect model with no prior context on this repository.
**Ask:** a concrete upgrade plan for the evidence-selection pipeline, ranked by expected value per
unit of risk, with the measurement that would settle each step. Not a rewrite, not a wish list.

## 1. What the product is

`zvec-grep` is a local-first code search engine (fork of an upstream project). A query returns ranked
**fragments** of source files, and a *context pack* — a byte-budgeted set of source slices handed to a
coding agent as evidence. Upstream has no RAG layer at all; everything below is our addition, behind
`ZVEC_RAG_*` flags, default off.

Profile under test (all numbers below are for this profile): fragment flow on, RRF-only ranking,
fragment-keep ranking, `--limit 50`, **byte budget 24 576**, **item budget 64**, CPU embeddings
(`potion-code-16m-v2`, 256-d), index format 3.

Corpora in use: a private C# product tree (600 sampled files, indexed locally) and the open-source
`zed` Rust repo (316 sampled files). A third corpus of 240 frozen cases over an older corpus pair
(clap Rust + an HRIS C# subset) is **exposed** — every mechanism so far was tuned on it, so it can
diagnose but cannot confirm.

## 2. What the owner actually wants

- Ship a release-grade improvement to the evidence pack, not a mechanism demo.
- Compute cost is not a constraint; the constraint is **time (one day)** and **honesty of the result**.
- No regression on the default path, no silent behaviour change for a plain query.
- If the honest answer is "nothing here is confirmable today", say that and say what would make it
  confirmable.

## 3. Measured facts (all offline, reproducible)

Gold-byte accounting on the 240 exposed cases (212 667 B of gold over 301 spans):

| stage that drops the byte | bytes | share of gold |
|---|---:|---:|
| recall: no loaded entity covers the bytes | 13 887 | 6,5 % |
| entity loaded, its fragment slice never entered the pool | 14 447 | 6,8 % |
| in the pool, cut by the 24 KiB / 64 item caps | 22 582 | 10,6 % |
| delivered | 161 751 | 76,1 % |

Hard ceilings on the same set: everything the candidate pool reaches is **181 351 B (85,3 %)**;
plus the direct-file overlay, the *gold-first oracle under the same 24 KiB* reaches **184 333 B
(86,7 %)**. So 90 % coverage is unreachable by any delivery-side change on this set.

Structure that matters: the engine loads a whole entity (some are 41 KB), then hands on only the
**fragment's byte slice** (≈1,5–2 KB). Packs average 40,6 items, median item 382 B, p99 ≈2 KB, 63 % of
items below 512 B. So the pack is shredded, and a 5–8 KB declaration is never delivered whole.

Stage-1 detail: of the 5 789 B file-level recall misses, **4 876 B are proven to exist in the index**
(a fragment covering them was loaded in another case), split as **2 298 B recovered by `--limit 200`**,
**2 578 B not recovered at any depth** (representation/lexical miss), **913 B unknown** (needs an index
read). A file-scoped extra FTS route was measured: +1 699 B, but **1 503 B of it landed in files the
direct-file overlay already targets**, i.e. it deepens named files rather than reaching missed ones.

## 4. What is already implemented and what it bought

A gated mechanism (`ZVEC_RAG_DECLARATION_UNIT`, default off) delivers the **whole enclosing declaration**
(≤8 192 B) instead of the fragment slice. Measured on a frozen pilot batch (target declaration 4–8 KB),
three arms on one binary, with a **placebo arm that spends the same bytes on the wrong file window**:

| corpus | cases | control | declaration | placebo | D − C | D − P |
|---|---:|---:|---:|---:|---:|---:|
| C# product | 40 | 200 911 | 207 260 | 198 619 | +6 349 | **+8 641** |
| zed Rust | 20 | 107 818 | 114 105 | 94 379 | +6 287 | **+19 726** |

But a third batch whose answers **need two or three declarations** (gold = union of spans) kills the
product claim:

| corpus | cases | control | declaration | placebo | D − C | D − P |
|---|---:|---:|---:|---:|---:|---:|
| C# product | 13 | 50 662 | 52 110 | 51 835 | +1 448 | **+275** |
| zed Rust | 20 | 96 852 | 96 852 | 71 541 | **0** | +25 311 |

Reading: the mechanism fixes a **unit-aligned read** (the answer is inside the declaration that was
retrieved). It does nothing when the answer needs a second declaration, because those bytes were never
retrieved — a *collection* problem, not a *delivery size* problem.

## 5. Constraints any proposal must respect

- The 240 cases are exposed: any run on them is `EXPLORATORY`. Confirmation needs the new corpora's
  `dev` and `test` splits (file-disjoint, unused: C# 106/249 files, zed 53/136 files).
- A mechanism must be **gold-blind** (may read query, entity, fragments — never the answer key) and
  must ship behind a flag, default off.
- Every arm needs a **same-budget placebo**, per-case paired deltas with bootstrap CI, and `G_lost = 0`
  as a guard. A result below its own MDE is "no detectable effect", never "negative".
- No change to recall/ranking semantics without stating the default-path risk (§R1/R3 in the handoff:
  FTS query became OR-of-terms, `.cs` became declaration + gap entities — both ungated already).

## 6. What I want from the review

1. **A ranked list of upgrade directions** for the evidence pipeline, each with: the mechanism in one
   paragraph, the band it attacks (recall / slice / selector / unit granularity), expected effect on
   gold bytes and on *reader usefulness*, and the cheapest decisive experiment.
2. For each direction: **what would make it fail**, and the measurement that would show that early —
   including which pilot stratum to use, given the unit-alignment trap described in §4.
3. **One-day plan:** what to implement, in what order, with what stop rules, assuming one engineer and
   local CPU only.
4. A blunt verdict on the current mechanism: keep, keep-behind-flag, or drop — and what evidence would
   change it.
5. Anything in §3 that suggests the whole approach (byte-budgeted slices) is the wrong abstraction for
   an agent's evidence needs, and what the alternative would be.

Ground truth for every number and caveat: `docs/rag/pipeline/PIPELINE-LOSS-STATE.md`,
`docs/rag/receipts/declaration-unit-20261201/{PREREG.md,PILOT-LOG.md}`,
`docs/rag/receipts/rev7-stage-waterfall-20261201/RECEIPT.md`,
`docs/rag/pipeline/UPSTREAM-SYNC-HANDOFF-20261201.md` (default-path risks R1–R9).

## 7. Hard resource constraint (added after the first draft)

Compute is free, **memory is not**. Target for the shipped pipeline: **≤ 800 MB peak RSS, CPU only, no
GPU**. Measured today on the C# product corpus (600 files, 11 614 entities) with the exact profile in
§1, using `/usr/bin/time -v`:

| operation | wall | peak RSS |
|---|---:|---:|
| one `--hybrid` query, 24 KiB pack | **0,87 s** | **534 MiB** |
| full index build (`--index`, 600 files) | 9,93 s | 643 MiB — **out of scope**, being fixed separately |
| index build, zed corpus (316 files) | 9,86 s | 555 MiB — **out of scope** |

**Only the query path is in scope for this review.** Indexing memory is already under investigation and
the fix is pending in the main worktree; do not propose indexing changes and do not count index-build
RSS against the budget.

For the query path the budget is already about three-quarters spent by model loading and the index
reader before any new mechanism runs, and the measured 534 MiB is for a 600-file corpus — how query RSS
scales with a production-size index (3 626 files available) is **UNKNOWN** and worth measuring first. Any direction that adds a second model, a reranker, a query-time LLM pass, per-item
extra embedding calls, or parallel workers is **out** unless it stays inside ~200 MB of headroom and
still runs on CPU. State the memory cost of every proposal explicitly, and mark any that cannot fit as
rejected for that reason rather than for quality reasons.
