# E18 — metadata-lite embedding: NEGATIVE (receipt written by the parent after a worker timeout)

Prereg `E18-PREREG.md` (`c7d4f96e…`) + errata (T19-only mechanism gate). Binary `sha256` and HEAD at build:
`f5a895f3` (the E18 code was written, built, measured and then discarded; nothing was committed, so there is no
E18 commit and no revert commit — the tree is behaviourally at `f5a895f3`).

## What was run

Two arms on 240 frozen cases, `--limit 50`: `arm-full` (frozen corpora, today's settings) and `arm-metaoff`
**copies** of both corpora with indexes rebuilt under `ZVEC_RAG_EMBED_METADATA=off`. Index identity proves the
rebuild: rust `storageGeneration 6f7d5aa8…` vs frozen `2b987f56…`; C# `0812172c…` vs `19dfffa4…`; index bytes
32.6 MB vs 32.6 MB and 82 MB vs 84 MB — i.e. the same shape, different content, as expected when only the embedded
string changes.

## Result

| metric | full | metaoff | gate |
|---|---|---|---|
| assertion hits | **770** | **748** | needs net ≥ +5 |
| `net_t19` | — | **0** | ≥ +5 |
| cases losing / gaining | — | **10 / 5** | losses ≤ 3 |
| total net | — | **−22** | ≥ 0 |
| full-span cases (scorer-free) | **171** | **170** | ≥ 171 |
| gold-file presence | 228/240 | 226/240 | ≥ 226 |
| median delivered bytes | 24 500 | 24 501 | ±1 % |

Per cohort: B64 −4 · H1 −8 · H2 −1 · H3 −4 · v31 −5. Losses of −4 in `H1/HC15`, `H1/HC21`, `H2/SR15`, `H3/TR04`,
`v31/H3R10`; the largest gains are `H2/SR14` +3 and `v31/H3C11` +3.

**Verdict: NEGATIVE** (three independent gates fail: hits, losses, full-span). The metadata prefix is not
dilution that removal buys back — it carries signal, and for C# — where the instrument showed the prefix is
**68.7 %** of the embedded string for a median fragment — removing it costs more than it gains.

## Why the mechanism gate is not reported

The prereg's mechanism metric was the **T19** gold-window rank median (441 → ≤ 349). Producing it needs a fresh
depth-200 dump pass for the on-arm (~17 min), and the arm already fails every decision gate by a margin that no
rank movement can rescue; a rank number could only decorate a negative result. It is listed as **not computed**
rather than guessed, and the T19-only correction stays in the prereg errata.

## What this closes

- Variant A of the chunking-parameter analysis is closed: **metadata-lite embedding is not a win**.
- E20 (contextual-lite: per-fragment *unique* short context) is **not** justified by this result — the failure is
  not "metadata too long", it is "metadata is useful"; a per-fragment variant would have to be motivated by a
  different measurement, not by this one.
- The measured 4 881 Rust / 9 497 C# entities and the 68.7 % C# metadata share stay on record as the reason the
  arm was worth running.
