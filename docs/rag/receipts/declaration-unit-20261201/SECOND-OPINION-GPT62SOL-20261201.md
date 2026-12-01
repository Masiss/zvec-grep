<!-- Second opinion, openai-codex/gpt-6.2-sol (high), run 09584628, 2026-12-01.
     Source sha256: 87d82a89ae3ba83a3bd5fed68e29b6b7f2a2131a84f80ad024efe74dc11e821a -->

# Code Context

**Prototype D5 offline on dev only; ship nothing today.** A manifest-guided read can reach both offered-but-dropped and loaded-but-unsliced evidence. Its oracle counts **11 strict contiguous completions**, not 13 executable reads; the three that pass the spare-byte screen still need range and item checks. D1's bigger byte band buys zero completions without displacement and eight with oracle swaps that may remove useful context. D2's two no-eviction completions each add only two annotated bytes. The 9/9 identifier matches justify testing an anchor, not assuming a unique declaration or a better answer.

## Architecture

**Falsifier: three hours, one rule.** Use captured dev artifacts only. Reserve one item and up to 2 KiB within the 24 KiB/64-item session cap; debit the first pack, don't add a second budget. From loaded/offered ranges minus delivered bytes, emit bounded path/hash/range handles, not source text. Read one contiguous interval for a uniquely query-grounded missing role; otherwise abstain. Verify source identity, UTF-8 boundaries and actual bytes/items. Use gold only for scoring. Compare with untouched control and an equal-byte/item neutral handle over the same reserved first pack. Have a blinded reader score correct answers with every required fact cited. Stop if matching or judging is infeasible, fewer than two independent source groups gain a grounded completion over both controls, any existing gold or required evidence is lost, or integrity/caps fail. No fallback arm today; test stays sealed, even for headroom.

**Fix case design, not corpus.** Yes: 76/93 complete and no absent-source cases make this pilot weak for distinguishing directions. Keep the easy cases as regression controls. Add natural multi-role questions using existing sources, including genuine cross-file pairs where the second source isn't named. Annotate minimal decisive facts, not entire bodies. Measure headroom on pilot only, covering offered-but-dropped, same-file slice, and absent-file misses. Partition by connected source groups; don't screen test with retrieval.

**Cross-encoder.** At each depth, compare to unreranked and shuffled ordering at the same depth and evidence dose. Credit only incremental grounded completions without losses; don't attribute depth-only gains to the model. Fixed-pool reranking cannot supply D2's unoffered slices or recover candidates absent even at 200. A strong result can outrank D5 for packing misses only if the integrated CPU query passes peak RSS and latency at shipping scale. A decimal 800 MB cap leaves about **229 MiB** above the observed 534 MiB engine peak. Measure actual overlapping engine/model/worker residency; standalone model RSS isn't clearance.

**Earlier review.** Demote D1-first: the prior proposal already allowed a swap, so zero append-only completions do not refute it; the eviction-dependent eight-case ceiling changes the priority. PX10's control had 1,448 B of slice loss plus 1,795 offered-but-undelivered bytes. The earlier all-offered statement holds for the *post-treatment residual*, not every control miss. Zero absent paths exposes a pilot blind spot; it doesn't show recall is solved.

## Files Retrieved

- `docs/rag/REVIEW-BRIEF-2-20261201.md` (11–56); `docs/rag/PIPELINE-LOSS-STATE.md` (16–95, 137–168).
- `docs/rag/receipts/declaration-unit-20261201/REVIEW-GPT62SOL-20261201.md` (9–90); `~/.cache/zvec-grep/direction-headroom-20261201/REPORT.md` (19–195).

## Key Code

No production seam required for the offline prototype.

## Start Here

`REPORT.md` (106–195) for the strict-read ceiling and per-case schema.
