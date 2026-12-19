# Pre-merge recovery and architectural regression audit — verdict

Date: 2026-12-04/05. Audit branch `audit/premerge-recovery-20261204` (worktree
`/home/masis/src/zvec-grep-audit-20261204`), based on `main` `e783d594`.
Candidate branches `recovery/e1-bounded-20261204` (clean, one commit on `main`)
and `audit/e1-bounded-port-20261204` (per-commit port history).

**Verdict: `TARGETED_RECOVERY_RECOMMENDED`.**

> **Current-main update (2026-12-06):** this audit is a snapshot from the
> pre-GC-merge investigation. Plan-based maintenance, daemon idle settlement,
> unified native/GC segment-cap configuration, lease-contention handling, and the
> verified-index trust fast path have since landed on the local `main` (see its
> status/remote relation in [current engine bottleneck status](CURRENT-ENGINE-BOTTLENECK-STATUS-20261206.md)).
> An exploratory current-main Ricons profile is recorded in
> [the 2026-12-06 profile report](../index-engine-current-main-ricons-profile-20261206.md):
> concurrency 2 took 1,371.8 s versus 2,876.7 s at concurrency 1, with identical
> output cardinality, but host pressure differed and each arm ran once; this is
> not production qualification. The direct `bounded:4` and ASCII WordPiece
> branches remain separate historical candidates. Treat the “not merged”/“next
> action” statements below as audit-time history.

The merge did not lose the engine work. The incremental-indexing cost the owner
measured is an upstream design (`#246`, 2026-10-13) that rewrites whole native
collections after every writing pass; it is identical before and after the merge
and scales with index size. The historical fix — durable bounded maintenance
(E1) — was never merged. It ports cleanly onto `main`, and on the Ricons-scale
index it turns a one-file edit from **39.99–53.68 s / 1.95 GB / ≈3 GB of writes**
into **9.87 s / 0.56 GB / 47 MB**, with 55 storage tests green. Two port gaps
(full builds deferring themselves, and clean-scan stranding debt) were found in
re-assessment and fixed in `7e580ae0` (D3 §3b).

## Deliverables

| Doc | Content |
|---|---|
| [D1-GIT-ARCHAEOLOGY.md](D1-GIT-ARCHAEOLOGY.md) | actual timeline, refs/merge map, preservation receipts, what was never merged, native dependency map |
| [D2-CAPABILITY-MATRIX.md](D2-CAPABILITY-MATRIX.md) | 57 capabilities with original implementation, qualification, pre/post-merge behavior, status, gap register with origin/feasibility/action |
| [D3-REGRESSION-EVIDENCE.md](D3-REGRESSION-EVIDENCE.md) | controlled comparisons, raw numbers, root cause, first-bad commits, reproduction, limitations |
| [D4-UPSTREAM-VALUE.md](D4-UPSTREAM-VALUE.md) | what the merge bought, what upstream still offers, what a recovery must forward-port |
| [D5-RECOVERY-STRATEGY.md](D5-RECOVERY-STRATEGY.md) | Strategy A/B/C comparison, the measured candidate, remaining blockers |
| [D6-LAYER-HANDOFF.md](D6-LAYER-HANDOFF.md) | historical remaining-work handoff; see current status before acting on its next steps |
| [current engine bottleneck status](CURRENT-ENGINE-BOTTLENECK-STATUS-20261206.md) | current-main disposition of GC, pipeline, and native-build findings |
| [bottleneck/GC handoff](BOTTLENECK-HANDOFF.md) | historical implementation/branch handoff; current code status is in the status note above |
| [pipeline profile audit](../index-engine-pipeline-profile-audit-20261204.md) | archived cold/incremental stage profile; based on `e783d594` plus audit instrumentation and ASCII tokenizer fast path |
| [current-main Ricons profile](../index-engine-current-main-ricons-profile-20261206.md) | exploratory cold rebuild on `3fd2ae8c`; con1 vs catalog-default con2, one run per arm with host-pressure caveats |
| [GC maintenance-lease contention](GC-LEASE-CONTENTION-20261206.md) | root cause of the nondeterministic no-op/fresh-build failures, with evidence and the fix plan; **open for a separate session** |
| [segment-cap sweep](https://github.com/Masiss/zvec-grep/blob/experiment/segment-cap-config-sweep-20261206/rust/docs/premerge-recovery-20261204/SEGMENT-CAP-SWEEP-20261206.md) | historical four-cap ws2 sweep; its unified maintenance-config/cap fix has since been merged into local `main` (see current status); sweep remains candidate-scale evidence |
| `receipts/` | raw `.out`/`.time` files, query parity lists, binary hashes (`MANIFEST.md`), E1 hardening checks |

At the time of this audit, follow-ups had started on separate branches:
`recovery/e1-bounded-20261204` (engine; the later `test/e1-wal-debt-20261205`
branch defaults to `bounded:4` incremental maintenance with a 24 h age backstop,
`55330e02`) and `feat/ascii-wordpiece-20261205`
(tokenizer, `24234c9c`, 791 engine tests) and `fix/verify-trust-20261205`
(`3e1eb6b9`, verification gate: 314–318 MB → 115–120 MB RSS on a no-op,
probe 420–460 ms).
The verification design is in D6 App. B. Merge check: E1 + ASCII are
conflict-free; adding the gate needs one line resolved in `storage/mod.rs`.

## Direct answers

### 1. What did we lose after the upstream merge?

**No engine capability.** The merge resolution (`git diff 481721d2 345759df`)
changes 8 files and is formatting/lint plus three audit documents; the engine
diff `b463708e..e783d594` is the audited branch's correctness work plus the WAL
port, and it does not touch the write→optimize path. The only "missing" work is
work that was **never on `main`**: E1 bounded maintenance, foundation G1–G4, the
cgroup-aware native config, and the ASCII WordPiece tokenizer experiment.

The merge did introduce one measurable cost: the new `stored_index_unusable`
probe opens every native fragment collection (FTS + HNSW) on every pass to verify
checksums, so a no-op pass on 16,848 files went from 148 MB / 5.9–6.5 s to
374 MB / 6.8–7.4 s (+226 MB, +0.7 s; ablation in D3 §5b). That is a fixable
probe, not a lost capability.

One real loss is administrative: `2e7d0f90` (cgroup-aware zvec pools) and
`1b4bfb79` (docs) were committed on `main` and then removed by the 2026-12-03
20:20 reset to `origin/main`. They survive only on
`work/hold-unrequested-rag-20261203` (D1 §2, §6).

### 2. What was thought lost but actually still works?

- No-op fast path: 5.38–5.85 s for 16,848 unchanged files, optimize ≤ 9 µs, 16
  filesystem output blocks.
- E2 cross-pass content-addressed reuse: a line-shift edit reused **566 of 567**
  fragment vectors and computed one embedding.
- Same-pass dedup: 732,907 requests → 547,508 unique on the Ricons cold build.
- FP16 storage, reconciliation sidecars, readback binding, lazy collection open,
  skip-flush-when-no-write, manifest publication, clean-scan cache, staged
  build/crash recovery, C# depth, exact-symbol lookup, SQL facts, FTS multi-term
  fix, Vulkan query-only acceleration, WAL recovery on 0.8.1.

### 3. What was never merged?

E1 durable bounded maintenance (`cc567c47`…`47cb38b4`, explicitly excluded at
E8-P2), foundation G1–G4 (`05cf15a7`, `26df0035`, `c7e21c1d`, `e97f4e12`), G5
streaming fingerprints (rejected), cgroup resource config (`2e7d0f90`), ASCII
WordPiece tokenizer (uncommitted), Model2Vec truncation change (deferred), E7
scalability hooks (removed intentionally), HNSW FP32 trial and the structural
graph POC (closed by owner decision).

### 4. Where does the incremental-indexing regression really come from?

Upstream `#246` (`f80ffcfa`, 2026-10-13): `finalize_writes()` optimizes **all
four** native collections at the end of every pass that wrote anything. A file
replace genuinely touches all four tables, so `DIRTY_ALL` is accurate; finer
dirty masks are not the lever. `Collection::optimize()` is a full merge, so the
cost tracks index size, not the delta: 33.5–44.6 s of a 40–54 s one-file pass on
the 2.72 GB index, writing ≈3 GB. The same mechanism is visible in E1's own
2026-11-10 measurement (1.19 s of 1.61 s on a 300-file corpus).

The merge and the 0.8.1 upgrade are not the cause: pre-merge `b463708e` measures
50.09/60.09 s and pre-merge Rust with the 0.8.1 native library 51.13 s, inside the
noise band of `main` (39.99–53.68 s).

### 5. Is `main` worth continuing on?

Yes. It is the only line that has the durability and correctness work (WAL
recovery, skipped-state persistence, rebuild probe, table verification, the five
upstream ports) plus the local C#/exact-symbol capabilities. Nothing was lost;
the missing optimization lives in one subsystem and has a working port.

### 6. Should we recover the pre-merge foundation instead?

**No.** The pre-merge tree measures the same on incremental indexing, and
recovering it would discard the merge's correctness fixes unless they are
forward-ported — i.e. re-doing the merge in reverse with no performance gain
(D4 §7). The pre-merge tree is preserved and usable as a reference, not as the
new base.

### 7. If recovery, what exactly should be kept from upstream?

Keep all of: `#409` WAL recovery, `#380` JSONC + duplicate-key rejection, `#381`
directory `.env`, `#396` watcher filter, `#451` status serialization (plus the
still-missing coalescing), `#456` watcher drain, and the four local defect fixes
(binary skip, skipped persistence, unusable-index rebuild, table verification).
Keep upstream's design decisions that are load-bearing (`#246`, `#319`, `#284`,
`#341`, `#329`, `#271`) — the fix changes *when* optimize runs, not whether the
engine has it.

### 8. Is there a proven recovery candidate?

Yes, `audit/e1-bounded-port-20261204`: `main` + E1, default `immediate`
(behaviour unchanged), `bounded:K` opt-in.

| Metric (Ricons-derived 2.72 GB index, one-file edit) | `main` | candidate `bounded:4` |
|---|---:|---:|
| Pipeline wall | 39.99–53.68 s | **9.87 s** |
| `index_optimize` | 33.54–44.57 s | **0.039 s** |
| Peak RSS | 1.95 GB | **0.56 GB** |
| FS output blocks | ≈5.95 M | **92 k** |
| 4-edit amortized cost | ~50 s/edit | **15.3 s/edit** |
| Storage tests | — | 55 passed / 0 failed / 6 ignored |

Trade-offs measured, not hidden: index grows +0.68 % after 3 deferred edits at
2.7 GB; FTS/vector top-10 identical on 4/4 parity queries, hybrid 3/4 (one file
left the top 10); deferred states serve queries and persist debt across reopen,
crash and concurrent writes (unit tests).

### 9. What must the owner decide?

1. **E1 policy**: keep `bounded:K` experimental (env-gated) or make it the default
   for incremental passes with full builds immediate. This is the only decision
   that blocks productionizing the candidate.
2. **Accept the ANN/retrieval trade-off** (bounded deferral changes segment
   layout) and authorize a labelled parity run before defaulting.
3. **Operational surface**: add a settle-without-a-write entry point and an age
   trigger so a quiet workspace cannot stay deferred.
4. **Port `2e7d0f90`** (cgroup-aware native pools) — independent, targets the
   2.6–3.0 GiB peak.
5. **Qualification**: release-profile Ricons one-file and 4-edit receipts; this
   audit measured debug builds on a shared host.
6. **Separate tracks** (not recovery): staged publish for incremental updates;
   the local-vs-upstream-0.3.1 baseline question; G1–G4 (only if a new profile
   shows their paths above noise).

## What this audit did not change

No reset, clean, rebase, force-push, branch deletion, worktree removal, schema
change, default-model change, ranking change, installed-binary change, daemon
restart, or production-index rebuild. `main`, `origin/main` and every existing
worktree are byte-identical to the start. All experiments ran in isolated
worktrees and on corpus copies under
`/home/masis/src/.tmp/premerge-audit-20261204/`.

Preservation performed first (D1 §1): 142-ref bundle (98 MB,
sha256 `e5754f3c…`), 118 unreachable commits pinned under
`refs/audit/preserve-20261204/`, 3 stashes pinned, and every dirty worktree's
tracked diff and untracked files archived.
