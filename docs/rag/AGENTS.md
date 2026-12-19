# RAG workspace guidance — contracts, traps, and hard-won lessons

> **Scope note:** this guidance is project knowledge for the RAG research workspace under `docs/rag/`. Operational traps/lessons remain useful for that evidence workspace and related constrained work, but it is not product-wide canonical authority for current ZVEC-GREP implementation; canonical contracts are in [`PRODUCT.md`](../../PRODUCT.md), [`ARCHITECTURE.md`](../../ARCHITECTURE.md), [`ENGINEERING.md`](../../ENGINEERING.md), [`docs/specifications/`](../specifications/README.md), and [`docs/decisions/`](../decisions/README.md). Dated paths refer to the pre-reset layout where applicable.

Scope: everything under `docs/rag/` and any engine measurement done to feed it. This file is not
a plan; it records what is true about the machinery and what has already bitten us.

## 1. Environment traps

| trap | symptom | fix |
|---|---|---|
| building the engine without `ORT_DYLIB_PATH` | `build.rs:112` panics: `preparing ONNX Runtime failed: exit status: 1` — looks like a code error | `ORT_DYLIB_PATH=…/rag-answerability-20261128/port/lib/libonnxruntime.so.1 cargo build --release -p zg` |
| variant binary cannot find the shared lib | loader error at run time | binary rpath is `$ORIGIN/../lib`; copy `libonnxruntime.so.1` into `<target>/lib/` |
| running the engine without `ZVEC_GREP_OBSERVABILITY=1` | `ZG.OBSERVABILITY.CONFIG: ZVEC_GREP_OBSERVABILITY=1 is required when observability variables are set` | the workspace config records observability settings; set the variable or use a fresh `ZVEC_GREP_HOME` |
| `run_pool.py` deletes its own evidence | `dumps/*.jsonl` and `*.pack.json` are unlinked after parsing; only `compact/` remains | rescore from `compact/` (`variants-20261130/score_compact.py`), which rebuilds packs from the recorded offsets |
| `run_pool.py` cache-hit bug | a case with an existing `compact/<key>.json` prints `cached` and `continue`s **without appending a row** — summary reports `N−1 cases, errors: 0` | always pass `--force` or a fresh `--out`; check the case count against the expected N |
| reading `t=` in the per-case log line | `t=68s` looks like per-case wall | it is **cumulative since start** |

## 2. Coordinates — the single most expensive mistake

- Gold `a` / `b` in `span_rows` are **on-disk byte offsets**. Use them directly.
- `delta` is the engine's raw→content shift. It applies **only** to ranked `range` /
  `entity_range`, never to gold. Adding it to gold produced a wrong method description (the count
  happened to be unchanged; `e1-declaration-windows-20261130/NOT-RUN.md` records the correction).
- `context_selected.range` is the **entity** range, not a content range. Fate v2 got this wrong.

## 3. What a number is allowed to mean

- **Harness wall ≠ product latency.** The 240-case harness writes a trace file, a pack file and a
  sandboxed HOME/TMPDIR: 2,28 s/case. The CLI alone is ≈1,0 s/case on the same corpus, of which
  ≈0,45–0,63 s is process start + index open. Never quote the harness figure as latency.
- **Spans ≠ hits.** Measured directly: turning on the default relevance branch gave **+2 spans and
  −7 hits**. Any claim must state which denominator it uses. "Loss" unqualified is meaningless here
  — say gold-span coverage (229/301), gold bytes (161 751/212 667) or assertions (770/927).
- **An oracle proves a ceiling exists, not that a selector reaches it.** 835 hits through the real
  writer means "+65 hits are available", never "+65 hits are achievable".
- **Single runs carry ±15 %** on this host. State repetitions and load average, or say the figure is
  single-run.

## 4. Headroom: the failure mode that has now cost two instruments

| instrument | control | ceiling | consequence |
|---|---|---|---|
| 60-case L2 holdout | 57/60 | 58 | arm scored 57, R 0,0, 6 330/10 000 valid resamples → `INCONCLUSIVE_BY_DESIGN`, set consumed |
| 40-case L2 gate | 124/132 (93,9 %) | 132 | used to reject E12 depth; cannot resolve a 3 % effect |

Rules that follow, and are not optional:

1. Check headroom on a **pilot** partition before freezing a test partition.
2. Measuring headroom *on* the test partition **is** the shot. There is no cheap recovery.
3. Split three ways: pilot (headroom) → dev (close the method) → test (one shot).
4. A prereg must not contain two rules that can disagree. If it does, whoever resolves the
   conflict resolves it **after** seeing the result, and the receipt must say so in that order
   (`docs/rag/receipts/relevance-branch-20261130/RECEIPT.md` does it correctly).
5. Never let an executor choose its own verdict.

## 5. Engine behaviour that bites

- **The pack is not monotone in the byte budget.** Going 24 → 32 KiB at depth 50, the delivered
  **count** usually grows (more items in 174 cases, fewer in 30), but 160/240 cases contain at least
  one item that the 24 KiB pack delivered and the 32 KiB pack does not — 463 such (path, start, end)
  instances, mean 2,9 per affected case, suspiciously equal to the 3-item reserve cap. The claim is
  **set membership**, not size. Budget-dependent sites:
  - `fragment_recovery/answerability.rs` — the reserve displacement gate truncates its trial pack
    at the configured budget, so the gate loosens as the budget grows. Pinning it to a fixed
    reference was tried (**M1**) and **refuted**: 32 KiB 766 and 48 KiB 766, both worse than the
    unpatched 768 and 776.
  - `fragment_recovery.rs:564` — `baseline_select`'s utility normalises the size penalty by the
    budget (`- 0.05 * (len as f64 / byte_budget.max(1) as f64)`), so raising the budget re-solves the
    baseline instead of extending it. The same normalisation appears at `:657` in
    `select_with_companions`, which is off the frozen path. **This is the open hypothesis**, untested.
- **Depth explodes the pool**: 1 268–2 371 fragments per case at depth 200 against ~372 at depth 50,
  7,6 s/case, and **zero extra tokens** (packs stay inside the cap).
- **The RRF_ONLY profile discards BM25 magnitude** and zeroes the symbol/definition bonuses
  (`ranking/mod.rs`). The default branch weights BM25 at 0,25. Every headline number in the ledger is
  an RRF_ONLY number **except** the two that say otherwise: 645 (product default, no env) and 763
  (the relevance arm, `RANK_RRF_ONLY=0`).
- **`ZVEC_RAG_FILE_WINDOW_CAP` is absent from the current tree, but E19 really ran.** On 2026-11-29
  three sequential arms ran with the flag (`cap8@50` **733**, `cap8@200` **773**, wall 1 698 s), the
  patch was kept and the code then reverted in `00ee48cd`. So the lever is **tested and closed**, not
  untested: do not re-implement it, and do not claim it never existed.
- **Latency is single-threaded**: ~1,05 cores on a 20-core host, `futex` at 98 % of syscall time.

## 6. Numbers to start from (2026-12-01, frozen binary `5acec016…`)

| configuration | hits / 927 | full spans / 301 | delivered bytes |
|---|---:|---:|---:|
| product **default** (no `ZVEC_RAG_*`) | 645 | not scored with the frozen scorer | 24 KiB, 3 563 budget gaps |
| fragment profile, depth 50, 24 KiB | **770** | 229 | 24 576 |
| product default is measured on a **different binary** (`67e290f8…`), not the frozen one | | | |
| fragment profile, **depth 200**, 24 KiB | **800** | 240 | 24 576 (0 integrity errors) |
| depth 50, 32 KiB | 768 | 229 | 32 768 |
| **depth 200, 32 KiB** | **814** | **248** | 32 768 |
| depth 50, 48 KiB | 776 | 234 | 49 152 |
| M1 (gate pinned), 32 / 48 KiB | 766 / 766 | 228 / 230 | — |

Oracle ceiling at 24 KiB with gold-first ordering: **835 hits / 256 spans** — that is the
**writer/ordering** ceiling on the depth-50 pool, not "the" oracle ceiling. The depth-200 pool oracle
reaches **908**, and gold-spans-only **926** (`oracle-ceiling-20261129/ORACLE.md`, O1/O2). Always say
which ceiling.

## 7. Process rules that keep the record honest

- Freeze the prereg **and** its sidecar hash before running; write the verdict bands into it. If you
  edit the receipt after recording its hash anywhere, re-record the hash — M1's receipt changed from
  `860acbc9…` to `e1294e02…` exactly this way and the ledger carried the stale value.
- Instruments are the one deliberate exception to "one ledger row per experiment": they are tracked
  in `LOOP-STATE` Layer 0 instead. Everything else, including negative results and NOT-RUN decisions,
  gets a row.
- If a hypothesis is refuted, write the refutation; do not re-narrate it into a near-miss.
- Every slice gets an independent reader that recomputes from artifacts, not from prose.
- Receipts live in `docs/rag/receipts/<slug>-<date>/` with `RECEIPT.md`; the ledger gets one row
  per experiment and the row must carry the verdict, the numbers and the artifact path.
- Do not edit a frozen prereg. Corrections go in a dated addendum or errata.
