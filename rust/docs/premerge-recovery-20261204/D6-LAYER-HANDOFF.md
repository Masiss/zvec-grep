# D6 — Future layer-session handoff

Each remaining item is classified as **RESTORE** (implementation already exists in
history and only needs forward-port/qualification), **FIX** (small, well-understood
change with no design question), or **RESEARCH** (needs a new design or
measurement before code). Nothing here re-opens the RAG research line.

## 1. Scanner & diff

| Item | Class | Evidence / next step |
|---|---|---|
| No-op preflight is active and cheap (5.38–5.85 s on 16,848 files, of which `index_scan` 5.4 s, `index_diff` 0.036 s, optimize ≤ 9 µs) | — | D3 §2 |
| The scan itself is the no-op floor: 5.4 s to stat/hash 16,848 files | RESEARCH | the 2026-11-10 no-op work already concluded the fixed cost is scan + process start; a scoped scan or mtime-first prefilter is the only lever, and it needs its own experiment |
| `verify_storage` reads `files`, `directories` and opens fragments on every pass; measured +226 MB RSS and +0.7 s no-op (D3 §5b) | FIX | see §5b — keep the protection, remove the per-pass native open |
| Uppercase language suffixes are unsupported (`Upper.CS` → `Unsupported`; 73 `.CS` files in the Ricons copy, at least 3 selected and skipped) | FIX | catalog case rules are deliberate; adding `.CS` is a one-line alias if the owner accepts the semantics |
| Clean-scan cache exists (Unix, bounded) but was not exercised in these runs | — | covered by `clean_scan` tests; no action |

## 2. Extraction & fragmentation

| Item | Class | Evidence / next step |
|---|---|---|
| C# depth (641,709 entities on Ricons; 561 on one 27 KB file) | — | retained; it is the main reason local cold indexing is heavier than upstream (D4 §5) |
| Graph tables open but extractors produce no graph | RESEARCH (product) | structural representation is parked by owner decision |
| Fragments are ~43/file; fragment count drives optimize and embedding cost | RESEARCH | changing fragmentation is a retrieval-quality decision, not a perf tweak |
| Uppercase suffix coverage | FIX | see above |

## 3. Embedding engine

| Item | Class | Evidence / next step |
|---|---|---|
| Cross-pass reuse is alive and correct (566/567 reused on a line shift) | — | D3 §4 |
| Backend build hash invalidates every manifest when `src/models` or `Cargo.lock` changes | RESEARCH/FIX | correct but costly after upgrades (full re-embed). Decide: keep strict identity, or version reuse per artifact instead of per source tree |
| ASCII WordPiece / `encode_batch` optimization exists only as uncommitted files in `zvec-grep-pipeline-profile-20261204` | RESTORE | preserve as a patch, then qualify on a clean index; measured tokenizer wall −75…−80 %, process CPU −12 %, zero vector changes (see §5a); it does not touch maintenance |
| Model2Vec tokenizer truncation experiment | RESEARCH | deliberately deferred (`abdbb1d4`); needs identity + index qualification |
| Vulkan/Metal/CUDA writes are rebuild-only | — | documented contract; query-only acceleration works |
| cgroup-aware native pool sizing (`zvec_resources.rs`, `2e7d0f90`) | RESTORE | commit exists off `main`; directly addresses peak RSS |

## 4. Storage & commit

| Item | Class | Evidence / next step |
|---|---|---|
| Per-file commit cost: native write 284 s, readback 97 s, manifest readback 97 s, publish 101 s on the Ricons cold build | RESEARCH | readback is the durability contract; a sampling or checksum-based verification policy is a design decision |
| G1 copy removal, G2 typed projections, G3 narrow fetch, G4 manifest hash index | RESTORE (low priority) | archived on `work/foundation-opt-20261110`; microbench wins are 0.03–0.35 µs per call, below the current profile's noise |
| G5 streaming fingerprints | do not restore | measured slower |
| Staged publish for incremental updates | RESEARCH | the durability fix for partially written scalar indexes; cost is a full index copy, so it needs a design (reflink/checkpoint) |
| Selective dirty masks | — | `DIRTY_ALL` is accurate for a file replace; not a lever |

## 5. Native maintenance (the mission's symptom)

| Item | Class | Evidence / next step |
|---|---|---|
| Bounded/deferred maintenance with durable debt | **RESTORE (done in candidate)** | `recovery/e1-bounded-20261204`; 39.99 s → 9.87 s, 1.95 GB → 0.56 GB, 5.95 M → 92 k FS blocks; 55 tests green; full builds forced immediate and clean-scan debt blocked (D3 §3b) |
| CLI settle-without-a-write (`--maintain`) | FIX | required so a quiet workspace with debt can be compacted; no entry point exists yet |
| Age/time trigger so debt cannot stay deferred indefinitely | RESEARCH (small) | E1 left this out; a scheduler hook or "debt older than N hours" check is needed |
| Native segment statistics | RESEARCH | `stats` exposes only completeness; a segment-count metric is needed to bound deferral by segments rather than writes |
| HNSW construction parameters / FP32 trial | closed | owner decision (2026-12-03); do not reopen |

## 6. Pipeline orchestration

| Item | Class | Evidence / next step |
|---|---|---|
| Optimize runs at the end of every writing pass | RESTORE via E1 | policy decision belongs to the owner |
| `#451` status burst (5.5 s at 32 concurrent requests) | FIX | single-flight coalescing per workspace; design recorded in `ENGINE-PERF-20261202.md` §4 |
| Watcher liveness above ~200 events/s | RESEARCH | measure under real editing before changing |
| Concurrent search + indexing while deferred | — | verified: reads served, unit tests assert FTS results |

## 7. Integration & qualification

| Item | Class | Next step |
|---|---|---|
| Merge integrity | done | formatting-only resolution; full suite passed at merge (`HANDOFF-20261202-ENGINE-MERGE.md` §8) |
| Candidate qualification | do next | full workspace suite + release-profile Ricons one-file/4-edit + retrieval parity with labels |
| Receipts | do next | the numbers in D3 are debug-profile and shared-host; a release-profile receipt is needed before any default change |
| Local main vs upstream 0.3.1 gap | RESEARCH (product) | upstream is cheaper and, diagnostically, recalls better; local has deeper C# and exact-symbol. Decide separately from recovery |
| Preservation | done | 118 unreachable commits + 3 stashes referenced; 98 MB bundle with hash; 8 dirty worktrees archived |

## 8. Session ordering

1. Owner decision on the E1 policy (default vs opt-in) — blocks 2–4.
2. `--maintain` entry point + age trigger.
3. Port `2e7d0f90` cgroup config.
4. Release-profile qualification receipt on Ricons + medium corpus.
5. Optional: G1–G4 re-qualification, only if a new profile shows the target paths
   above noise.
6. Separate track: staged publish for incremental updates; upstream 0.3.1 gap.

## Appendix A — ASCII WordPiece rescue

The optimization is a **tokenizer fast path**, not a query-layer change: for
text that is pure printable ASCII with no added-token whitespace, `AsciiWordPiece`
reproduces BERT WordPiece greedy longest-match directly from the vocab
(`##` continuation table + 128-entry literal table), and `encode_batch` encodes
the whole batch in one model call. Both indexing and query use the same
tokenizer, but query latency is dominated by model load, so the measured benefit
is on the indexing side.

Measured in `zvec-grep-upstream-audit-20261201/.tmp/receipts/tokenizer-ascii-range-rescue-20261202.md`

| Metric | Before | After |
|---|---|---|
| Tokenizer wall (C# corpus) | 0.616 / 0.610 s | **0.120 / 0.113 s** (−80 %) |
| Tokenizer wall (Rust corpus) | 1.528 s | **0.380 s** (−75 %) |
| Process CPU (C# / Rust) | 9.64 / 23.62 s | **8.47 / 20.76 s** (−12 %) |
| Fresh index wall (Rust corpus) | 18.030 s | **16.455 s** (−8.7 %) |
| Peak RSS | — | −15.9 MiB (C#) / −15.4 MiB (Rust) |
| Query output | — | byte-identical (36 independent runs, same ordered ID digest) |
| Incremental | — | 70 C# / 41 Rust vectors reused, 0 computed |

Qualification evidence in that receipt: staged edge suite 6,105 cases (every
ASCII byte, retained/removed controls, 99/100/101-byte words, added-token
whitespace and case, a 512-ID cutoff inside a multi-piece word, failed greedy
segmentation, both fragment endpoints inside one word); full suite 1,549 passed,
1 failed only because Cargo linked the stock native lib instead of the COW lib
(passes with the correct linkage). Fresh-index wall on the C# corpus was +11 %
median, flagged as noise (CPU improved); do not quote it as a regression.

Status: still uncommitted/staged in `zvec-grep-pipeline-profile-20261204`. The
archive `preserve/worktrees/20261204-213152-zvec-grep-pipeline-profile-20261204.diff`
contains the full diff. Restore as its own branch; do not mix it with storage
work.

## Appendix B — `verify_storage`: why it exists and what to do

`verify_storage` is **local**, not upstream: `ed973f6f` (2026-12-02) and
`481721d2`, both from the audit branch, merged on 2026-12-03. Upstream `main`
(0.3.1) has no `verify_storage`/`stored_index_unusable`.

What it protects (from the commit's own measurements):

- `zvec error InternalError: Failed to open scalar indexer` — one native
  maintenance crash or damaged `scalar.*.ipc` made **every later `--index` fail
  forever** until a manual `--rebuild`.
- A damaged fragment collection plus a clean-scan hit returned exit 0 with
  `0 scanned` and "No indexable files were found" while `--status` said
  `storage unavailable` — a **false success over an unreadable index**.
- `481721d2` added `files`/`directories` reads because a damaged table still
  produced a plausible status and could be skipped by the same cache.

So the intent is correct: never trust a stored index you cannot open, and never
report success over one. The cost is the implementation: the probe runs
**before every pass**, and opening fragment collections forces native index
load (≈209 MB of the +226 MB RSS; D3 §5b), even when the pass is a no-op.

Fix options, in increasing cost:

1. **Marker-gated probe (cheap, recommended).** Keep a small `storage.health`
   record written after a successful full open (manifest generation + engine
   version + last clean shutdown). Probe deeply only when the record is absent,
   the generation moved, or the previous shutdown was unclean (crash/WAL
   recovery). A clean-shutdown no-op skips the native open entirely.
   This preserves both protected failure modes: a damaged collection cannot
   have a matching clean-shutdown generation record, because the record is only
   written after `verify_storage` passed.
2. **Stream the probe.** Fold the checksum/first-row read into the pass's first
   use of each collection instead of a separate preflight; a failure then
   triggers the same invalidation + forced rebuild (the classification code is
   already isolated in `is_unusable_index`).
3. **Cheap preflight only.** Read the table rows (357 MB, −0.5 s) and skip the
   native open; catch native open failures on first use. Does **not** catch a
   damaged HNSW/FTS segment before the clean-scan decision, so pair with (1) or
   (2) for the no-op path.

Do not simply delete it: the two failure modes are real and were measured.
