# E18 — metadata-lite embedding (PREREG, frozen before code)

Frozen 2026-11-29. Owner approved variant **A** of the chunking-parameter analysis. Cost measured the same day:
rebuilding both corpora' indexes takes ~28 s wall (rust 6,1 MB → 37 MB index in ~10 s; C# 7,2 MB → 82 MB in
17,9 s) and one 240-case arm takes ~4,7 min, so the arm is ~6 min and ~120 MB of scratch disk.

## Hypothesis

Every fragment of one symbol is embedded with the **same** metadata prefix
(`symbol: …`, `scope: …`, `signature: …`, `doc: …`, budget `max_chunk_chars/4` = 473 chars), and Model2Vec
vectors are a **mean of token vectors** (`models/backends/model2vec/model.rs:443-470`). For a fragment whose
content is a median 73 tokens, a shared prefix pulls all of that symbol's fragments toward one point, so the
gold fragment does not separate from its siblings: gold *file* rank median is **2** while gold *fragment* fused
rank median is **449**. Dropping the prefix from the **embedded text** (keeping it in the stored metadata for
display and for the lexical route) should sharpen fragment-level separation.

## Change under test

`ZVEC_RAG_EMBED_METADATA` — **index-time**, values `full` (default, today) and `off`:

- `off`: the embedded text is the fragment content only (`vector_content_for_fragment` does not prepend the
  metadata lines). Stored metadata, lexical FTS, symbols, ranges, dedup, selection and the pack are unchanged.
- The flag **must** enter the embedding fingerprint (`EMBEDDING_FINGERPRINT_VERSION` + content + flag), so an
  index built with `full` can never be silently reused for an `off` request: either it re-embeds or it refuses.
  A test must prove that (build with `full`, ask with `off`, and show re-embed or an explicit error).

## Arms (same binary, both `sha256` recorded)

- `off-arm`: the **frozen corpus index** in place (`h3r10…/corpus-v2`, `rag-phase5…/work/csharp-corpus`),
  unchanged settings ⇒ must reproduce **770 / 927**, full-span **171**, gold-fragment rank median **449**.
- `on-arm`: **copies** of both corpora at `/home/masis/.cache/zvec-grep/e18-metadata-lite-20261129/{rust,csharp}-corpus`,
  indexes rebuilt with `ZVEC_RAG_EMBED_METADATA=off`. The frozen corpora are never touched.

Same 240 cases, `--limit 50`, `--mode direct`, `--refresh off`. The harness gets a `--corpus-root`/`--preflight`
override so arms can point at the copies; record `indexVersion`, `storageGeneration`, index bytes and file
coverage per arm.

## Metrics

Assertion hits; **scorer-free full-span coverage**; **gold-fragment fused rank median** (the mechanism metric,
from stage dumps or `--trace`); **gold-file presence** (the `b`-class proxy, today 226–228/240); fragments with
`truncated` > 0 must be **0**; per-cohort hits; median wall.

## Frozen gates

1. **POSITIVE** iff `net(T19) ≥ +5`, `loss(221) ≤ 3`, `total ≥ 0`, **full-span ≥ 171**, **gold-file presence
   ≥ 226/240**, and **gold-fragment rank median ≤ 349** (a ≥100-place improvement — the mechanism must move,
   not just the summary).
2. **NEGATIVE** if hits do not improve or the file-presence floor breaks (i.e. metadata was carrying routing
   signal, the `b` class grows, and the fragment gain is not real).
3. **INVALID** if any fragment is reported `truncated`, if the on-arm's index generation equals the frozen
   one (no rebuild happened), or if the off-arm fails to reproduce 770/927.
4. No default change, no push; promotion is a separate owner decision.

## Limits

One run per arm; exposed cohorts (L2 partition not run unless gate 1 passes); assertions proxy answerability;
CPU cost of the rebuild is measured but not optimised.

## Errata (2026-11-29, before the arm's results were read) — the 449 number is a subset number

The mechanism gate above says "gold-fragment rank median ≤ 349 (from 449)". That baseline is **T19-only**, and the
prereg did not say so. Re-derived from `loss-analysis-20261129/classes.json` (best gold-window pool rank per case):

| population | median | p75 | p90 | p95 | share ≤ 40 |
|---|---|---|---|---|---|
| all 235 cases with gold in the pool | **2** | 19 | 168 | 449 | 188/235 (80 %) |
| the 19 T19 cases (the deliberately hard subset) | **441** | — | — | — | — |

So "gold file rank 2 but gold fragment rank 449" is a **subset artifact**: overall the gold window already sits at
median rank 2, and the tail (35 cases above rank 100) is where the number comes from. Consequences, fixed here
rather than after seeing the arm:

1. **The mechanism gate applies to the T19 subset only**: T19 median must fall from ~441 to **≤ 349**. The global
   median (2) has no headroom and is reported for information, not gated.
2. The claim "fragment-level vectors are weak" is **limited to the hard tail**; for most cases the fragment is
   already ranked 1–2, which means any gain from metadata-lite must show up in the tail or it is noise.
3. Gates on hits, full-span (≥171), file presence (≥226) and `truncated == 0` are unchanged.
