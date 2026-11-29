# Arm 2B preregistration — conservative implicit entity/action trigger

Base HEAD: `3178c8fcba40697054ed564c31a6c1be200dda3c`  
Flag: `ZVEC_RAG_IMPLICIT_ENTITY_TRIGGER=1` (default-off)

## Evidence

`H3R09` ("doc comments normalized") and `H3C09` ("create a candidate comment")
have zero TES activation because `query_anchors()` recognizes only identifiers
and the fixed facet vocabulary. Their answer evidence is in the candidate pool
but lost to byte/budget selection.

## Scope

Add, only when the flag is on, a conservative implicit entity trigger formed
from adjacent content-word pairs in the original query, normalized to
snake_case, with stopword/verb exclusions. Use it only as a `strong` anchor for
TES candidate scoring. Do not change boundary/eligibility/tier/stop/cap rules.

No case-specific synonyms, gold, answer literals or case IDs.

## Gates

C0/TES identity; no semantic-complete regression; semantic coverage and macro
precision not lower; tokens <=1.10x; zero integrity/budget/surface errors and
protected mutation. v2.1 first, v3 only if v2.1 passes. Stop on regression.

Upper bound: four assertions in `H3R09`/`H3C09`, up to two complete cases.
