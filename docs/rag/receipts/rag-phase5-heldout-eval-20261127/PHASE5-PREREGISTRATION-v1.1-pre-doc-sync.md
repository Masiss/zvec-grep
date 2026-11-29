# Phase 5 held-out evaluation preregistration addendum

Frozen before any held-out candidate result.

## Frozen benchmark

- Root: `/home/masis/.cache/zvec-grep/rag-phase5-heldout-v1.1-20261127`
- `benchmark.json` SHA-256:
  `539bc6ab4df13b73fe14160960204f731fb9bec324a2da2522c27e5c3f143a5f`
- `MANIFEST.sha256` SHA-256:
  `8ab6ba5caebf791c5d5dc9e493ed929fea918c03688caa2e01cfb31772cba1d0`
- `validation-report.json` SHA-256:
  `e5510f45888efef2627030222a93c6bdc4f80d0e1d758ac8ae97b61b2f21cb6a`
- 16 cases: 8 C#/SQL and 8 Rust; no development source-path overlap.
- v1.1 corrects HC02 AppSettings inclusion semantics before evaluation; v1 is preserved.

## Candidate and baselines

Primary candidate: the reviewed `ZVEC_RAG_DIRECT_FILE_HEADERS=1` engine policy,
binary SHA-256
`755123055fa50e6a171df9edc8dea1b80238fe69f141410e860fdfb00977c7cd`.

Baseline: identical binary with the flag off. Index, model, ranker, selector,
24 KiB/64-item cap, source and gold remain fixed. No Phase 4 arm is combined into
this primary comparison. Any separately passing Phase 4 arm requires its own
held-out arm and cannot borrow this result.

Rust uses the existing full clap index at
`/home/masis/.cache/zvec-grep/direct-file-engine-phase1-20261126/phase2/work/rust-corpus`.
C#/SQL uses a separate held-out corpus/index at
`/home/masis/.cache/zvec-grep/rag-phase5-heldout-eval-20261127/work/csharp-corpus`,
containing the full v2 source corpus plus four disjoint local supplemental SQL
files. The development index is never mutated.

## Scoring

- Gold uses each held-out span's `content_start_byte_offset` and
  `content_end_byte_offset`, excluding BOM/indentation/trailing newline where
  recorded, on the same `(path, SHA256)` key.
- Exact coverage is byte-union containment of every gold span.
- Precision is intersected gold bytes divided by delivered union bytes, macro
  averaged per split.
- Tokens use the frozen full tokenizer and pack rendering used in prior phases.
- Integrity requires status ok, zero gaps, valid hash/range/UTF-8/content, and
  24 KiB/64-item caps.

## Quality gates, per split

All required:

1. No C0 all-gold case lost.
2. Candidate exact-span total >= C0.
3. Candidate macro precision >= C0.
4. Candidate mean tokens <= 1.10 * C0.
5. Zero integrity errors.
6. Report every gained/lost case and failure taxonomy; no gold-aware policy
   changes are permitted after results.

A split with no exact/all-gold gain may still be neutral, but cannot be used to
claim improvement. Overall promotion requires both splits to pass every gate.

## Latency protocol and gates

- Run only after the three parallel research children finish, on an otherwise
  quiet host.
- One untimed warm-up per case/arm.
- Ten measured repetitions per case/arm, C0 and candidate interleaved in fixed
  alternating order to reduce drift.
- Use the real binary and the same private corpus/model; report wall, user/sys,
  peak RSS, load average and affinity where available.
- Compute nearest-rank p95 per split from the 80 case-repetition walls.
- Candidate p95 must be <= 1.25 * C0 p95 and <= 3.0 seconds absolute per split.
- Single-run timing uncertainty must be reported; no production p95 claim is
  made from this development host.

## Stop rules

- Any integrity failure, source/index/model mutation outside documented private
  read caches, or gate failure makes the primary candidate NO-GO.
- Do not tune weights, windows, budgets, cases, gold, or latency thresholds after
  viewing results.
- No production deployment unless Phase 1/2, held-out quality/latency, clean
  release packaging, rollback rehearsal and owner authorization all pass.
