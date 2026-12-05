# D4 — Upstream value inventory

What the 2026-12-03 integration actually bought, what upstream still offers that
`main` lacks, and what a pre-merge recovery would have to forward-port so it does
not lose correctness or durability work.

Sources: merge diff (`b463708e..e783d594`), `UPSTREAM-AUDIT-20261201.md`
(decision ledger and pending register), `HANDOFF-20261202-ENGINE-MERGE.md`,
`ENGINE-PERF-20261202.md`, and the 2026-12-03 main-vs-upstream benchmark.

## 1. Landed upstream value (must survive any recovery)

| Item | Commit(s) | What it fixes | Evidence in this audit |
|---|---|---|---|
| `#409` zvec 0.8.1 WAL recovery | `0cede526`, `ce7f3abc` | a collection with an unfinished WAL no longer makes the index permanently unreadable; the read-only open replays it under the exclusive storage lock | `recover_wal` + `WAL_RECOVERY_REQUIRED`; 3 WAL tests; index opened across 0.8.0→0.8.1 in this audit |
| `#380` JSONC in editor MCP configs + duplicate-key rejection | `debd96eb`, `ae1a9119` | Cursor `mcp.json` accepted as JSONC; duplicate keys refused at both parse entry points | `zg-cli/src/jsonc.rs`, `tests/install.rs` |
| `#381` directory `.env` candidates | `39d7cd10`, `a1bc173a` | a directory named like `.env` no longer blocks install/upgrade | `tests/upgrade_installed.rs` |
| `#396` watcher access-event filter | `cd956ce3` | read-only access events no longer queue indexing work | `zg-host-native/src/watcher.rs` |
| `#451` serialize workspace status inspections | `dc7ca336` | removes a status/index race | `workspace_runtime.rs`; **costs ~8× burst latency** (see §2) |
| `#456` drain buffered watcher changes | `5d8ae93d` | a manual index no longer returns while queued events are still pending | liveness matrix in `ENGINE-PERF-20261202.md` |

Local correctness fixes that arrived with the same audit branch (also new value,
not upstream):

| Item | Commit | Effect |
|---|---|---|
| binary content becomes a skip | `99be2e18` | one binary file no longer fails every pass |
| skipped content persisted | `f4fded2e` | a skipped path settles instead of re-reading and re-reporting |
| unusable index rebuild probe | `ed973f6f` | a store that cannot be opened is rebuilt instead of failing forever |
| table verification before trusting an index | `481721d2` | damaged `files`/`directories`/fragment tables surface at open, not on first use |
| test isolation + fixture bounds | `6e5a2212`…`c522550e` | suites stop writing outside the workspace |

## 2. Landed changes with a measured cost — keep, but finish the job

| Item | Cost | Recommended follow-up |
|---|---|---|
| `#451` status serialization | 32 concurrent status requests: 0.68–0.72 s → 5.1–6.0 s (`ENGINE-PERF-20261202.md` §4); single request +~10 % | single-flight coalescing per workspace (design already recorded) |
| `verify_storage` on every pass | no-op peak RSS 148 MB → 374 MB, wall +0.7 s on 16,848 files (D3 §5b); reads the `files` table, loads `directories`, opens every fragment collection before an incremental pass | keep the check but make it cheap: verify a manifest fingerprint, or run it on a bounded cadence / after unclean shutdown only |
| `#456` drain | bounded to ~200 events/s in the only measured run | measure above 200 events/s and under real editing |

These are deliberate correctness trade-offs, not regressions of the merge.

## 3. Upstream design decisions already load-bearing on `main`

These are not optional improvements; removing them would rewrite behavior:

- `#246` (`f80ffcfa`) — optimize all collections at the end of a writing pass.
  This *is* the incremental cost (D3 §7). Any fix must change when it runs, not
  whether the engine has it.
- `#319` (`16603d26`) — parallel scalar-collection optimize.
- `#284` (`11ea06e2`) — FP16 persisted vectors.
- `#341` (`a2374b3c`) — short fragment paths, graph writes disabled.
- `#329` (`05faa164`) — native zvec thread/memory defaults.
- `#271` (`4e557cd9`) — graph/zvec updates coordinated through `IndexStore`.

## 4. Upstream value not in `main`

Status per `UPSTREAM-AUDIT-20261201.md` §D and this audit. None of these are
blocking; each needs its own decision and qualification.

| Item | Upstream content | Why it is not in `main` | Recommendation for a recovery |
|---|---|---|---|
| Staged publish for incremental updates | copy current index → backup, staged → index, atomic manifest | not ported; cost is a full index copy per update | **research/design first**; this is the durability fix for the "partially written scalar index" class, complementary to `#409` |
| `#358` Model2Vec catalog token limits | vectors above the old serialized limit | deferred: clean-scan reuse is decided without backend identity | keep deferred until embedding identity covers the tokenizer |
| Model family (`#373/#457/#413/#468/#350/#348/#411`) | new models, HTTP provider, llama 0.1.162, ORT threading | invalidates embedding identity and the frozen baseline | separate re-baseline; do not bundle with recovery |
| Graph family (`#291/#309/#365/#273/#440/#435/#427/#404/#399`) | graph tools/storage | needs product decision + ~5k lines of schema work | out of scope |
| `#360` MCP output schema | generated schema parity | public-contract decision | decide before porting |
| `#386` PDF extraction | PDFium pipeline | no local baseline corpus | separate track |
| `#441` stage diagnostics | opt-in per-stage trace | redundant with the RAG branch's `stage_trace.rs` | skip |
| `#448/#447` ranking scope | ranking refinements | ranking owned by the RAG rebuild | measure on the 240-case harness, never on `main` |
| `#346` multi-query CLI dividers | marks which query produced each group | presentation compatibility review | low-risk, optional |

## 5. Upstream 0.3.1 as a competing baseline

The 2026-12-03 benchmark (`docs/release/ENGINE-BENCHMARK-MAIN-UPSTREAM-20261203.md`)
compared local `main` `b58103a7` with upstream `ebe0f56f` (`0.3.1`):

| Corpus | Arm | Cold wall | Peak RSS | Index size | One-file update |
|---|---|---:|---:|---:|---:|
| Rust 300 | main | 14.51 s | 628 MiB | 58.9 MB | 2.92 s |
| Rust 300 | upstream | 11.32 s | 475 MiB | 52.1 MB | 2.00 s |
| C# 391 | main | 9.77 s | 520 MiB | 37.0 MB | 2.34 s |
| C# 391 | upstream | 2.54 s | 321 MiB | 15.1 MB | 1.28 s |

Entity counts on the same 391 C# files: `main` 6,442 vs upstream 1,380 — local
C# extraction is far deeper, which is most of the cost difference. Retrieval on
the AACR suite (AI-labeled, diagnostic): upstream higher on Hybrid/FTS file and
entity recall; local higher on vector file recall. Persistent-session p50 was
lower on `main` (19.4/15.2/12.8 ms vs 24.4/22.3/18.7 ms).

Reading for this mission: upstream is a **stronger default baseline on cost**, but
it is not a drop-in replacement — it lacks the local C# depth, exact-symbol work
and WAL integration that `main` has, and its recall advantage is measured on a
different index composition. "Use upstream instead" is a product decision, not a
recovery strategy, and it would discard the local capabilities catalogued in D2.

## 6. Non-git work that must not be lost

| Work | Where it lives | Why |
|---|---|---|
| cgroup-aware native pool config (`zvec_resources.rs`) | `work/hold-unrequested-rag-20261203` `2e7d0f90` | reads the process's real cgroup limits and passes memory/thread budget to zvec; directly relevant to the 2.6–3.0 GiB peak RSS. Dropped from `main` by the 2026-12-03 reset |
| profiling instrumentation + ASCII WordPiece experiment | dirty worktree `zvec-grep-pipeline-profile-20261204` | source of the 2026-12-04 numbers; tokenizer work never committed |
| audit instrumentation patch | dirty worktree `zvec-grep-upstream-audit-20261201` | per-stage CPU/RSS attribution |
| structural-graph / codegraph POC | dirty worktrees `zvec-grep-codegraph-*` | owner parked it; do not delete |
| G1–G4 + E1 implementations | origin branches `work/foundation-opt-20261110`, `work/e1-bounded-maintenance-20261110` | the recovery candidates; preserved by the bundle and by remote refs |

## 7. What a pre-merge recovery would have to forward-port

If Strategy B were chosen, the minimum set of landed value above would have to be
re-applied on top of `b463708e`: `#409` WAL recovery, `#380`, `#381`, `#396`,
`#451`, `#456`, plus the four local defect fixes and the test-isolation commits.
That is the same content as the 2026-12-03 merge, i.e. recovery would re-do the
merge in the other direction, with no engine-performance gain (D3 §2 shows the
pre-merge tree is not faster). This is the main reason D5 does not recommend it.
