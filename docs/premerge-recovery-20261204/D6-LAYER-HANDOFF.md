# D6 — Future layer-session handoff

> **Historical handoff:** prepared before plan-based GC and daemon idle
> settlement were merged to `main`. Several branch-only items below (notably
> the direct E1 `bounded:4` policy and trust-record verification) remain
> unmerged, but E1's main objective is addressed by the newer plan-based
> maintenance path. Use [current engine bottleneck status](CURRENT-ENGINE-BOTTLENECK-STATUS-20261206.md)
> for present disposition; do not treat this older table as a current-main task list.

Each remaining item is classified as **RESTORE** (implementation already exists in
history and only needs forward-port/qualification), **FIX** (small, well-understood
change with no design question), or **RESEARCH** (needs a new design or
measurement before code). Nothing here re-opens the RAG research line.

## 1. Scanner & diff

| Item | Class | Evidence / next step |
|---|---|---|
| No-op preflight is active and cheap (5.38–5.85 s on 16,848 files, of which `index_scan` 5.4 s, `index_diff` 0.036 s, optimize ≤ 9 µs) | — | D3 §2 |
| The scan itself is the no-op floor: 5.4 s to stat/hash 16,848 files | RESEARCH | the 2026-11-10 no-op work already concluded the fixed cost is scan + process start; a scoped scan or mtime-first prefilter is the only lever, and it needs its own experiment |
| `verify_storage` per-pass native open | **DONE** | branch `fix/verify-trust-20261205` `3e1eb6b9`: trust record + inline close verification; 3.03-4.83 s / 314-318 MB -> 2.62-4.20 s / 115-120 MB (wall host-noisy; probe itself 420-460 ms), truncation still rebuilds (App. B, receipts/verify-trust-checks.txt) |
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
| ASCII WordPiece / `encode_batch` optimization | RESTORE (done) | branch `feat/ascii-wordpiece-20261205` `24234c9c`; 151,982 real lines, 0 mismatches; measured tokenizer wall −75…−80 %, process CPU −12 % (App. A) |
| Model2Vec tokenizer truncation experiment | RESEARCH | deliberately deferred (`abdbb1d4`); needs identity + index qualification |
| Vulkan/Metal/CUDA writes are rebuild-only | — | documented contract; query-only acceleration works |
| cgroup-aware native pool sizing (`zvec_resources.rs`, `2e7d0f90`) | RESTORE | commit exists off `main`; directly addresses peak RSS |

## 4. Storage & commit

| Item | Class | Evidence / next step |
|---|---|---|
| Per-file commit cost: native write 284 s, readback 97 s, manifest readback 97 s, publish 101 s on the Ricons cold build | RESEARCH | readback is the durability contract; a sampling or checksum-based verification policy is a design decision |
| Optimize on every writing pass rewrites the collection | **FIX (measured)** | flush-only: 0.63 s and +1 MB vs optimize 9.5–14.3 s and a full rewrite; rows stay searchable (D3 §3e) — needs a compaction policy instead of `completeness` |
| G1 copy removal, G2 typed projections, G3 narrow fetch, G4 manifest hash index | REQUALIFY selectively | archived on `work/foundation-opt-20261110`; the Dec 4 profile measured 254 s extraction and 97 s readback, so G1/G3 merit candidate-vs-main profiling. The profile did not isolate their end-to-end benefit; keep G2/G4 archived absent workload evidence. See [current status](CURRENT-ENGINE-BOTTLENECK-STATUS-20261206.md). |
| G5 streaming fingerprints | do not restore | measured slower |
| Staged publish for incremental updates | RESEARCH | the durability fix for partially written scalar indexes; cost is a full index copy, so it needs a design (reflink/checkpoint) |
| Selective dirty masks | — | `DIRTY_ALL` is accurate for a file replace; not a lever |

## 5. Native maintenance (the mission's symptom)

| Item | Class | Evidence / next step |
|---|---|---|
| Bounded/deferred maintenance with durable debt | **DONE — default** | `bounded:4` for incremental passes (full builds forced immediate); 24 h age backstop; 39.99 s → 9.87 s, 1.95 GB → 0.56 GB, 5.95 M → 92 k FS blocks; 200 storage tests (D3 §3b, §3c) |
| CLI settle-without-a-write (`--maintain`) | FIX | required so a quiet workspace with debt can be compacted; no entry point exists yet |
| Age/time trigger so debt cannot stay deferred indefinitely | **DONE** | 24 h marker age settles at the next pass (`55330e02`); a fully idle workspace still needs an explicit pass |
| WAL crash with debt pending | **DONE** | `test/e1-wal-debt-20261205` `6572c91d`: kill a deferred writer, recover, debt preserved, later pass settles (D3 §3c) |
| Native segment statistics | RESEARCH | `stats` exposes only completeness; a segment-count metric is needed to bound deferral by segments rather than writes |
| HNSW construction parameters / FP32 trial | closed | owner decision (2026-12-03); do not reopen |

## 6. Pipeline orchestration

| Item | Class | Evidence / next step |
|---|---|---|
| Optimize runs at the end of every writing pass | RESTORE via E1 | policy decision belongs to the owner |
| `#451` status burst (5.5 s at 32 concurrent requests) | FIX | single-flight coalescing per workspace; design recorded in `ENGINE-PERF-20261202.md` §4 |
| Watcher liveness above ~200 events/s | RESEARCH | measure under real editing before changing |
| Concurrent search + indexing while deferred | — | measured: 0.08 % of queries blocked 0.3–14.2 s on a 97 s optimize, 0 timeouts, p95/p99 hide it (D3 §3d) |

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
5. Requalify G1/G3 selectively against the Dec 4 extraction/readback profile; do
   candidate-vs-main end-to-end measurement before porting. Keep G2/G4 optional
   unless a workload demonstrates they matter. See the current status note.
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

## Appendix B — `verify_storage`: rescue the mechanism, not just its cost

**Implemented** on `fix/verify-trust-20261205` (`3e1eb6b9`). Composes with the
other two branches: E1 + ASCII merge with no conflicts; adding the verification
gate leaves one trivial conflict in `storage/mod.rs` (two module declarations),
and the combined tree passes 199 storage tests and the tokenizer suite. Measured on
`bench/ws2` (4,417 files, 373 MB): **314–318 MB RSS before, 115–120 MB with a
trusted record**; the probe alone is 420–460 ms (wall differences are inside
host noise on this shared workstation). Tests: 190 storage
+ 2 corruption-recovery. Raw output in `receipts/verify-trust-checks.txt`.


`verify_storage` is **local**, not upstream: `ed973f6f` (2026-12-02) and
`481721d2`, merged on 2026-12-03. Upstream 0.3.1 has no such call.

What it protects (measured in those commits):

- `zvec error InternalError: Failed to open scalar indexer` after a native
  maintenance crash or a truncated `scalar.*.ipc` made **every later `--index`
  fail forever** until a manual `--rebuild`.
- A damaged fragment collection plus a clean-scan hit returned exit 0 with
  `0 scanned` and "No indexable files were found" while `--status` said
  `storage unavailable` — a false success over an unreadable index.
- `481721d2` added `files`/`directories` reads because a damaged table still
  produced a plausible status and was skipped by the same cache.

The mechanism is right; only its **schedule** is wrong. Keep the function, the
classification (`is_unusable_index`), the invalidation, the forced rebuild and
`index_corruption_recovery` verbatim; change when it runs.

### B1. Trust record (the core of the rescue)

Write `storage.health` atomically on clean close, after a verified open:

```json
{"version":1,"generation":"<manifest generation>","engine":"0.3.0-rc.3",
 "native":"0.8.1","verified_at":"...","clean_shutdown":true,
 "schema_sha256":"...","manifest_sha256":"..."}
```

Rules, mirroring the clean-scan contract that the codebase already uses:

- **Remove the record before any in-place write or native maintenance.** A
  crash therefore leaves no record, and the next pass verifies deeply.
- Write it only after `verify_storage` passed and the close was clean.
- A record whose generation/schema/manifest hash does not match the current
  index is ignored (treated as absent).

This keeps both protected failure modes: a damaged collection cannot carry a
matching record, because the record is only written after a successful verify
of exactly that state, and any write that could damage the index first removes
it.

### B2. Gating

| Situation | Behaviour |
|---|---|
| Record matches, clean shutdown, pass is a no-op/clean-scan | skip the native open; trust the record |
| Record matches, but the pass writes | no preflight: the pass opens the collections anyway, and that open is the check (failure → classify → invalidate → rebuild) |
| Record missing / hash mismatch / last shutdown unclean | run today's full `verify_storage` before the pass |
| Native or engine version changed | run the full check once, then record |

Cadence backstop: run the full check anyway every N passes or T hours (bit rot
is not observable through the record). A single counter in the record is
enough; no new storage format.

### B2.1 Where the check moves to (lifecycle)

The point is not to check less often in total, but to check where it is free:

1. **No-op / clean-scan path**: record matches → no native open, no verify.
2. **Writing pass**: no preflight. The pass already opens every collection, so
   after the write (and after the pass's own maintenance decision) call
   `verify_storage` inline — the open is already paid, the marginal cost is the
   row reads plus checksums. On success, mark the session verified.
3. **Clean close** (`close()`): if the session is verified and the flush
   succeeded, write the trust record. If the session wrote anything and could
   not verify, remove the record (pessimistic).
4. **First pass after a crash / version change / hash mismatch**: full
   preflight, exactly today's code path.

This turns "open everything twice, once to verify and once to use" into "verify
the thing you already opened", which is the part that was wrong in the first
place. It also removes the write→next-no-op penalty that a naive gate would add.

### B3. Why not replace it

- Deleting it re-opens the bricked-index and false-success bugs.
- Replacing it with a "cheap preflight" only (table rows) misses damaged
  HNSW/FTS segments before the clean-scan decision.
- Streaming the check into first use is a good complement for the write path,
  but it does not cover the no-op path, which is exactly where the 226 MB is
  spent.

So the rescue is: **same function, same response, gated by a trust record and a
cadence**, with the native open removed from the hot no-op path. Expected
effect: no-op RSS back to ~148 MB and wall back to ~5.9 s on 16,848 files,
while both original failure modes still rebuild.

### B4. Tests to add

1. clean shutdown + unchanged fingerprint → `verify_storage` not called
   (instrument with a counter), no-op stays fast;
2. truncated `scalar.0.ipc` with a stale/absent record → rebuild (the existing
   corruption test);
3. simulated crash (record removed mid-write) → deep verify next pass;
4. N-pass cadence → deep verify fires;
5. damaged `files` table with a matching-looking record → rebuild.
