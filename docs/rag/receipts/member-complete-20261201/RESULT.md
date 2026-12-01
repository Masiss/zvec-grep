# Member-boundary completion (`ZVEC_RAG_MEMBER_COMPLETE`) — 2026-12-01

Mechanism: in `context_item_target`, extend a matched fragment's delivered range outward **inside its
own entity**, forward first, by at most 2 048 B, snapping to UTF-8 boundaries. `excerpt_range` keeps the
matched fragment; only `content_range` widens. Default off. Selection, budgets, overlay and writer are
untouched, so the widening competes for the same 24 KiB / 64 items.

## Harness validity

240 cases, both arms, same binary, `--limit 50`, identical env including the three L3 arm flags
(`ZVEC_RAG_TARGETED_EVIDENCE`, `ZVEC_RAG_ANSWERABILITY_RESERVE`, `ZVEC_RAG_DIRECT_FILE_HEADERS`).
Gate-off coverage reproduces the published baseline **exactly**: **161 751 B**. A sha256 comparison of
packs between this build and the frozen baseline binary `65724334` is byte-identical on three cases.
Both arms: 240 cases, **0 errors**.

## Result

| | gate off | gate on |
|---|---:|---:|
| gold covered | 161 751 | **163 249** |
| complete cases | **171** | 169 |
| pack items (240 cases) | 9 756 | 7 412 |
| packs changed | — | 230 / 240 |

`G_new` **7 091**, `G_lost` **5 593**, net **+1 498 B** (+2,9 % of the 50 916 B loss band, +0,7 % of gold).

Cases that reach 100 % only with the gate: **6** — `B64-rust27`, `B64-csharp30`, `B64-csharp31`,
`H3-TC22`, `H3-TC23`, `H1-HR02`. Cases that lose 100 % with the gate: **8** — `B64-rust26`, `H1-HC03`,
`H1-HC18`, `H1-HC23`, `H1-HR10`, `H3-TC21`, `H3-TR18`, `H3-TR19`. Net **−2 complete answers**.

## Reading

The mechanism does what it was built to do — bytes that no window covered now arrive, and six cases
become fully covered. But the delivery is **blind**: every matched fragment is widened, so 230 of 240
packs change, items per case fall by 24 %, and displacement costs 5 593 B in 12 cases, among them
`B64-csharp15` (−1 376 B) — one of the two files that hold 70 % of the slice band. **Byte net positive,
answer-level net negative.**

This matches the structural warning in the second opinion: widening every item is not the same as
admitting the widening when it is useful. The next variants, in order of cost:

1. **Dose**: repeat at 512 B and 1 024 B caps (same harness, ~13 min per run) to find where displacement
   stops dominating.
2. **Admission instead of replacement**: keep the matched slice as its own item and offer the extension
   as a second candidate that must win on score and budget — the widening then loses in cases where it
   is not useful instead of evicting.
3. **Gate on entity size**: widen only when the entity is larger than the declaration cap (8 KiB).
   70 % of the slice band lives in two 34–41 KB classes, so this keeps the blind widening away from the
   small entities where it can only displace.

Not a product candidate in its present form; the flag stays default-off.

## Dose response (added same day)

`ZVEC_RAG_MEMBER_COMPLETE_BYTES` (512 / 1 024 / 2 048) against the same gate-off baseline
(161 751 B, 171/240 complete). Each arm: 240 cases, 0 errors, same binary and env.

| cap | gold covered | net B | complete | items | cases gained | cases lost |
|---:|---:|---:|---:|---:|---:|---:|
| 512 | **163 941** | **+2 190** | **173** | 8 858 | 5 | 3 |
| 1 024 | 164 196 | +2 445 | 169 | 8 149 | 5 | 7 |
| 2 048 | 163 249 | +1 498 | 169 | 7 412 | 6 | 8 |

**512 B is the only dose that improves the answer-level metric**: +2 complete cases (171 → 173) with the
smallest churn (items 9 756 → 8 858). Larger caps buy a few hundred more bytes of coverage while losing
4 and 6 more complete answers respectively — the displacement cost grows faster than the reach.

Regressions at 512: `H3-TR19`, `v31-H3C04`, `v31-H3R13`. Gains: `B64-csharp30`, `B64-csharp31`,
`H1-HR02`, `H3-TC23`, `H3-TR04`. Not a product candidate yet: 3 lost answers for 5 gained is a real
trade, and none of this has been tested outside the exposed 240-case set.
