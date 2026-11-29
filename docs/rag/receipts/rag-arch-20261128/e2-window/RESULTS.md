# E2 — anchored window selection: NEGATIVE (inert)

**Prereg:** `PREREG.md` (frozen before measuring). **Arms:** D = declaration window (binary `332826d0`),
W = densest identifier window (binary `b914462a`). Same env, budgets and corpora.

| | D | W |
|---|---|---|
| Assertion hits (240 cases) | 773 | 773 |
| Gold-file delivered | 230 | 230 |
| Changed hit vectors | — | **0 / 240** |

**Verdict:** NEGATIVE per the frozen gate (net 0 <= +1). The rule never fired: in this population the
question names a single identifier (the file/class), `wanted` therefore holds at most one entry, and the
rule requires at least two. Where it could fire, the declaration region already covers the only identifier,
so there is no strict improvement to select.

**Consequence:** the 6 "gold file delivered, zero asserted lines" cases cannot be fixed by *where* the
window starts when guidance comes from the question text. The lever is *how much of the anchored file* is
delivered (entity/class span or multiple windows) and what it displaces — a different experiment with a
real cost, not a free rerank.

**Action:** the densest-window code and its test were reverted (`/tmp/e2-window.patch` keeps the rejected
diff); the E1b anchor fix stays. No default, index, model or cap change.
