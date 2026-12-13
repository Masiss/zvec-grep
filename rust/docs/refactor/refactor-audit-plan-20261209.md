# Rust engine refactor — audit and target architecture (proposal)

> Historical baseline (2026-12-09). For the current first slice, file-size
> guidance, and what is in scope now, see the [active plan](../../../PLAN.md).

Status: **CLOSED 2026-12-13** — all phases landed; see §9 closure. Historical status line: REVISED AFTER OWNER REVIEW — architecture settled, implementation authorised to proceed phase by phase with per-phase reporting.
Baseline: `main` @ `8af37aa5`, working tree **dirty** (see §0).
Scope: `rust/` as it exists in the working tree (12 tracked crates + 1
untracked vendored binding; 166,647 lines). Note that `rust/crates/zvec-rust`
is **not** tracked at HEAD — it is part of the in-flight change described in §0,
so the committed baseline is 157,008 lines across 11 crates.
Date: 2026-12-09.

This document is an audit plus a staged plan. Each phase names its own
acceptance criteria and verification.

**Revision 2 (owner review, 2026-12-09).** Owner decisions recorded: finish 4B
first (done — see §0), move the dead research tree to `benches/`, review phase by
phase but do not gate on review (architecture is settled), `zg-transport-mcp` is
in scope (see §2.9), Phase 8 measurement authorised.

Owner corrections incorporated, and they changed the plan materially:

| Correction | Where |
|---|---|
| Phase 3 must not gate on trace identity (`IndexResult` byte-equality, batch sequence) or a fixed ±5% perf threshold; gate on semantic correctness and stated invariants | §Phase 3 |
| The four freshness mechanisms answer *different* questions; unify orchestration, never collapse evidence into exclusive states | F2, §Phase 5 |
| Do not force state into enums; model transitions first, then choose representation | F8, F9, §Phase 6 |
| Never remove native re-chunking | F18 |
| F16 was not actually solved — the declared budgets do not bound the payload | F16 |
| Explain live vs dead GC, and whether telemetry is redundant | F9, F13b |
| Audit `zg-transport-mcp` | §2.9 |

---

## 0. The 4B in-flight change: re-verified — correctness holds, durability does not

**Owner question: "làm nốt 4B được không?" — Yes, and it is much closer to done than
the handoff says.**

The handoff records the native-write correctness gate as FAIL ("after upsert,
fetch returns `canonical_vector_fingerprint` = null"). That result is an
**environment artifact**, not an implementation defect. Evidence:

1. `rust/.cargo/config.toml` (local, git-ignored, not in the repository) forces
   `LD_LIBRARY_PATH = /home/masis/.local/share/zvec-grep/rollback-20261101T130300Z`
   with `force = true`. That directory holds a **2026-10-31** `libzvec_c_api.so`
   (sha256 prefix `5093c7d722304b0e`), predating patch 0001.
2. Building `-p zg-engine --lib` under that config fails to link, with four
   unresolved symbols that only the patched library exports:
   `zvec_collection_maintenance_plan`, `zvec_maint_plan_free`,
   `zvec_collection_optimize_segments`, `zvec_collection_seal`.
3. The library that actually contains the 4B native work is
   `.local/native/zvec-native-build/lib/libzvec_c_api.so`
   (sha256 prefix `39beb41cdb7dec04`, built 2026-12-09 19:19 — **after** the
   handoff was written).
4. Building with `ZVEC_LIB_DIR` pointing at that library and running the recorded
   failing test against it:

```
storage::fragments::tests::native_row_fingerprints_are_atomic_and_checked_against_canonical_bytes
    ... ok            (0.84s)
```

So the canonical fingerprint **is** written and verified. The handoff's own
suspicion — "thực tế runtime library mà test binary load" — was correct.

### 4B gate matrix (re-run 2026-12-09, `--test-threads=1`, fresh lib)

| Gate | Result |
|---|---|
| `native_row_fingerprints_are_atomic_and_checked_against_canonical_bytes` | **PASS** |
| `native_canonical_fingerprint_matrix_survives_flush_reopen` | **PASS** |
| `reusable_rows_are_hidden_until_the_indexed_completion_marker_is_published` | **PASS** |
| `committed_rows_are_searchable_before_optimize_and_optimize_preserves_results` | **PASS** |
| `first_search_recovers_interrupted_incremental_wal` | **PASS** |
| full `storage::` module (serial, 68s) | **204 passed, 0 failed, 8 ignored** |

### Three real problems this uncovered

**P-1 — Three separate mechanisms made tests run against a pre-patch library.
[FIXED, verified through `cargo test`]**

This is the root cause of the handoff's "FAIL", and it was not one bug but three
stacked ones:

| # | Mechanism | Effect |
|---|---|---|
| 1 | `rust/.cargo/config.toml` (local, git-ignored) forced `LD_LIBRARY_PATH` to `…/rollback-20261101T130300Z`, a 2026-10-31 snapshot | link-time search and build scripts resolved a pre-patch SDK; linking fails outright on `zvec_collection_{seal,maintenance_plan,optimize_segments}` |
| 2 | `zvec-rust-sys` keeps the `bundled` feature on by default and, when `ZVEC_LIB_DIR` is unset, **downloads the upstream 0.8.1 prebuilt** SDK | links the *unpatched* upstream ABI while running against something else |
| 3 | A stale `libzvec_c_api.so` (2026-12-08, sha `4f8f7c9d`) sat in the cargo target dir `debug/`, which cargo prepends to the test process's `LD_LIBRARY_PATH` | the loader picked it **before** the binary's `DT_RUNPATH`, so a correctly linked test still reloaded a pre-4B library and died with `undefined symbol: zvec_collection_options_set_enable_wal` |

Fixes applied:

1. `rust/.cargo/config.toml` now pins the single stamped artifact for both link
   and run, plus an rpath, because cargo's `[env]` does **not** win over the
   `LD_LIBRARY_PATH` it injects for test execution:

```toml
[env]
ZVEC_LIB_DIR    = { value = "<repo>/dist/native/linux-x86_64", force = true }
LD_LIBRARY_PATH = { value = "<repo>/dist/native/linux-x86_64", force = true }
ZVEC_JIEBA_DICT_DIR = { value = "<repo>/native/prebuilt/jieba-dict", force = true }

[target.x86_64-unknown-linux-gnu]
rustflags = ["-C", "link-arg=-Wl,-rpath,<repo>/dist/native/linux-x86_64"]
```

2. Deleted the stale `debug/libzvec_c_api.so` from the cargo target dir (it is
   not regenerated — nothing copies it there any more).

3. `LD_LIBRARY_PATH` in `[env]` reaching only build scripts is now documented in
   the file itself, so the next person does not repeat the mistake.

Result: `cargo test -p zg-engine --lib` needs **no** manual environment and
reports **815 passed, 0 failed, 30 ignored** in 149 s (serial).

Previous config archived at
`~/.cache/zvec-grep/audit-refactor-20261209/cargo-config.toml.bak`.

**P-2 — Parallel test execution is not safe around native collection
open/close. [open — measured, pre-existing, not caused by 4B]**

Measured on 2026-12-09 (same binary, same library):

| Run | Result |
|---|---|
| `cargo test -p zg-engine --lib -- --test-threads=1` | **815 passed, 0 failed**, 30 ignored (149 s) |
| `cargo test -p zg-engine --lib` (default parallelism, 3 runs) | **814 passed, 1 failed** each time — a *different* test each run |
| `cargo test -p zg-engine --lib storage::store::` (parallel, module only) | **92 passed, 0 failed** |

Observed failures, all with the same native error:

```
zvec error InternalError: Can't lock read-write collection: <tmp>/files/LOCK
```

- `native_canonical_fingerprint_matrix_survives_flush_reopen` — fails at the
  reopen of an *isolated* collection after `try_close()`.
- `crash_marker_between_phase_a_and_c_reopens` — this test deliberately spawns a
  child process to simulate a crash; under load the child still holds the native
  lock when the parent reopens.
- `dirty_optimize_failure_preserves_marker_and_retries_after_reopen` — fails in
  `IndexStore::open`.

Three properties of this evidence matter:

1. It is **not caused by 4B**: the crash-recovery and dirty-optimize tests are
   pre-existing, and the failures appear only under parallel process-wide load.
2. It is **not a global test-hook collision**: the failing tests do take
   `m3_test_guard()`, and the store module alone runs green in parallel.
3. It is a **native collection lifecycle** property: close/reopen and
   parent/child handoff are not safe to interleave with many concurrent
   collection opens in one process.

Consequence for the plan: Phase 7's goal "tests run in parallel without
`M3_TEST_LOCK`" is currently **not achievable** and must not be asserted. Phase 7
starts by characterising this constraint (which native operations tolerate
concurrency, whether it is per-path or global, and whether a serialising fixture
or process-per-test is required). Until then, the supported test command is
serial.

**P-3 — The native half of 4B was only 17% captured. Fixed and verified.**

`native/patches/0008-canonical-fingerprints-and-fresh-build-wal.patch` was
444 lines covering **7 files**. Reconstructing the native tree from
`pin + patches 0001..0008` and diffing against the working tree
`.local/native/zvec-native-profile` showed the repository was **missing**:

- `src/binding/c/integrity_verify.cc` — a **new 1,159-line native file**
  (`zvec_collection_verify_integrity`, `zvec_integrity_abi_version`,
  `zvec_integrity_report{,_ok,_json,_complete,_free}`), listed in
  `src/binding/c/CMakeLists.txt:42` and present in the built `.so` as exported
  symbols — so the library that passes the 4B tests **linked code that existed in
  no patch**;
- **774 changed lines across 22 further files** (`segment_helper.cc` ±323,
  `memory_forward_store.cc` ±123, `index_mapping.cc` ±94,
  `index/interface/index.cc` ±59, inverted/vector column indexers, WAL files,
  `native_timeline.h`, …).

In total ≈1,933 lines of native implementation existed only in
`.local/native/`, which is excluded by a **local** `.git/info/exclude` entry
(`/.local/native/`), not by any repository file.

**Action taken (verified).** `0008` was regenerated from the working tree, so the
whole patch chain is now the authoritative native source (the stamped
`dist/native/linux-x86_64` artifact was pre-4B — it lacks
`zvec_collection_options_set_enable_wal` and `zvec_collection_verify_integrity`
— and is being rebuilt from this chain):

```
pin 8f6d600 + 0001..0007  (committed as base)
      -> rsync working src/
      -> git diff  =  new 0008: 30 files, 2,922 patch lines
```

Verification performed:

| Check | Result |
|---|---|
| `pin + 0001..0007 + new 0008` vs working `src/` | **IDENTICAL** (`diff -rq` empty) |
| Replay `native/build.sh`'s patch loop from a clean pin | **all 8 patches apply** |
| Old 444-line patch archived | `~/.cache/zvec-grep/audit-refactor-20261209/0008-original-444lines.patch`, sha256 `ceb7f771…` |
| New patch sha256 | `ec3a86c62c48e66e…` |

Not captured by design: repository-root `CMakeLists.txt` and
`thirdparty/arrow/CMakeLists.txt`. The working tree carries a hand edit
("Profiling build: omit tests") that is *superseded* by patch `0002`'s
`ZVEC_SKIP_TESTS` guard, and `build.sh` rewrites the Arrow file itself. Both are
build-script territory; a clean `build.sh` run produces the intended state.

**Caveat.** The library built from the working tree was **not** rebuilt from the
regenerated patch chain, because that requires a full C++/Arrow rebuild. The
patch chain is proven to reproduce the *source* byte-for-byte; reproducing the
*binary* from it is the remaining verification step (see below).

### Remaining work to finish 4B (bounded)

| # | Step | State |
|---|---|---|
| 1 | Capture the full native delta as a patch | **DONE** — regenerated `0008`; `pin+0001..0007+0008` reproduces `src/` identically (30 files, 2,922 patch lines); `build.sh` replay applies 8/8 from a clean pin |
| 2 | Fix the build environment | **DONE** — three stacked causes removed (P-1); `cargo test` needs no manual env |
| 3 | `zg-engine` lib suite | **DONE** — **815 passed, 0 failed, 30 ignored** via plain `cargo test`, serial |
| 4 | Settle the parallel native open/close race (P-2) | **open** — serial green (815/0); parallel 814/1 with a different test each run; pre-existing, now measured |
| 5 | Produce a **shippable** native artifact | **BLOCKED — needs owner action**, see below |
| 6 | `zg` integration tests, then commit 4B as its own change | **open** |

### Step 5 is a release blocker, not a correctness one

The library at `dist/native/linux-x86_64` was built **on this host**, so it
records the host's glibc:

| Library | Max required GLIBC |
|---|---|
| pre-4B (`…/benchmark-main-vs-upstream-20261203/lib/…`, 2026-12-03) | **2.27** |
| current 4B build (host, 2026-12-09) | **2.44** |
| release target enforced by `native/verify.sh` | **2.31** |

`native/verify.sh` therefore **fails** the current artifact:
`SDK requires GLIBC_2.44, newer than the 2.31 release target`.

The supported path is `native/ci-sdk.sh linux-x86_64`, which builds inside
`ubuntu:20.04` with gcc-10 (glibc 2.31). Two things block running it here:

1. It ends with `sudo chown -R "$(id -u):$(id -g)"`, and this session has **no
   passwordless sudo**. A container writing into the bind mount `$ROOT:/work`
   creates root-owned files (`dist/`, `.cache/zvec-*`) that cannot be removed
   afterwards. Starting it without an ownership plan would be a destructive
   commitment, so it was not started.
2. A from-scratch host build is independently impossible right now: Arrow 21's
   bundled thrift 0.22.0 does not compile against the host's **OpenSSL 4.1.1**
   (`TLSv1_2_method`, `ASN1_STRING_data`, const-correctness errors). The existing
   Arrow objects are from 2026-10-16, before that upgrade. This is pre-existing
   and unrelated to 4B.

So the sequence to finish is: run `native/ci-sdk.sh linux-x86_64` (needs sudo for
the chown), then re-run the 4B gates against the resulting 2.31 artifact, then
run `zg` integration tests and commit.

### Original §0 note (retained: the working tree is still uncommitted)

The rest of this section records what the working tree contains, which remains
true and is the reason Phase 1 should start from a committed baseline.

## 0.1 Working tree contents

`git status` at audit time:

```
33 modified files, +3,290 / −2,150
 D rust/crates/zg-engine/src/storage/manifest.rs        (678 lines deleted)
 M rust/crates/zg-engine/src/pipelines/indexing/pipeline.rs   (±1,986)
 M rust/crates/zg-engine/src/storage/store/mod.rs            (+378)
 M rust/crates/zg-engine/src/storage/fragments/mod.rs        (+246)
?? rust/crates/zvec-rust/                                    (432K vendored binding)
?? native/patches/0008-canonical-fingerprints-and-fresh-build-wal.patch
?? rust/crates/zg-engine/src/pipelines/indexing/resource_profile.rs
?? rust/docs/handoff-canonical-storage-fingerprint-4b-20261209.md
```

`storage/manifest.rs` is deleted and its content re-homed; `Cargo.toml` patches
`zvec-rust` to the vendored copy; `resource_profile.rs` is new.

**Resolution: owner chose A — finish 4B first.** Per the re-verification above,
"finishing" means the four bounded steps in §0, not a correctness investigation.
Everything below in §1-§7 still assumes the refactor starts from a committed
baseline after 4B lands, because the areas the plan restructures most
(`pipeline.rs`, `store/mod.rs`, `fragments/mod.rs`, the reuse gate) are exactly
the areas 4B rewrote.

Verification at audit time: `cargo check --offline -p zg-engine --all-targets`
with the dirty tree → **0 warnings, 0 errors** in 1m22s
(`CARGO_TARGET_DIR=~/.cache/zvec-grep/audit-refactor-20261209/target`). The tree
compiles. The *test binary*, however, cannot be produced under the local
`.cargo/config.toml` (see P-1); it builds in 25s once `ZVEC_LIB_DIR` points at the
patched library.

---

## 1. Measured baseline

| Measure | Value |
|---|---|
| Total Rust lines (working tree) | 166,647 |
| … of which untracked vendored `zvec-rust` (part of §0) | 9,639 |
| **Committed baseline (HEAD)** | **157,008** |
| Production lines (working tree) | 87,788 (52.7%) |
| Test lines (in-file `mod tests` + `tests/`) | 78,859 (47.3%) |
| Tracked crates | 11 |
| `#[test]` / `#[tokio::test]` | 1,830 |
| `#[allow(dead_code)]` / `#![allow(dead_code)]` | 33 |
| `#[expect(clippy::too_many_lines)]` | 57 |
| `too_many_arguments` suppressions | 10 |
| `#[ignore]` tests inside `src/` | 36 |
| Test-only global hooks (`static …TEST…`, `*_for_test`) | 10 statics + 2 test locks, 11 accessors |
| `IndexProgress { … }` literal constructions | 59 |
| `Duration::ZERO` used as a metric channel | 15 in `pipeline.rs`, 24 across `src/` |

Crate sizes (lines):

| Crate | Lines | Role |
|---|---|---|
| `zg-engine` | 95,812 | domain, extraction, models, storage, pipelines |
| `zg-cli` | 18,383 | argument model, render, install/upgrade |
| `zg` | 14,665 | binary + composition root (`main.rs` is 2,085) |
| `zg-daemon` | 13,975 | lifecycle, scheduler, workspace runtime, transport |
| `zvec-rust` | 9,639 | **untracked** vendored native binding (§0), excluded from the workspace |
| `zg-transport-mcp` | 6,906 | MCP server surface |
| `zg-host-native` | 4,535 | discovery/scan/read/watch ports |
| `zg-daemon-protocol`, `zg-llama-native`, `zg-observability`, `zg-testkit`, `zg-zvec-fp16` | 2,732 | protocol, native llama glue, observability, fixtures, fp16 helpers |

Largest single files (production / test split):

| File | Total | Production | Test |
|---|---|---|---|
| `pipelines/indexing/pipeline.rs` | 6,154 | 3,629 | 2,524 |
| `daemon/job_scheduler.rs` | 4,000 | 1,632 | 2,367 |
| `pipelines/indexing/service.rs` | 3,457 | 1,504 | 1,952 |
| `daemon/workspace_runtime.rs` | 2,912 | 1,666 | 1,245 |
| `storage/store/mod.rs` | 2,356 | 2,354 | tests live in `tests.rs`, `tables_tests.rs`, `graph_tests.rs` |
| `extraction/candidate.rs` | 2,624 | 683 | 1,941 |
| `cli/install.rs` | 3,613 | 2,982 | 630 |

The ratio that matters: `zg-engine` is 57.5% of the code and holds every
dimension the audit was asked about.

---

## 2. Audit findings by requested dimension

Each finding is tagged **[keep]**, **[merge]**, **[split]**, **[remove]**,
**[fix]** with the evidence that produced it.

### 2.1 Module responsibilities

**F1 — `pipelines/indexing/pipeline.rs` is one file with four responsibilities
and no explicit stage boundary. [split]**

Evidence: `grep -n '^\(pub(crate) \)\?\(async \)\?fn '` yields 100 top-level
items, including:

- orchestration (`index_workspace`, `run_index_pass`, `plan_pass`,
  `index_candidates_inner`, `delete_stale_files`)
- the fresh-build batch writer (`queue_bulk_commit`, `flush_bulk_commits`,
  `bulk_commit_native_row_count`, `commit_bulk_files`)
- the incremental writer (`commit_incremental_file`, `commit_file`,
  `record_invalid_commit`, `finish_file_commit`)
- the embedding scheduler and retry policy (`EmbeddingScheduler`, 12 retry
  constants, `classify_embedding_retry`, `retry_delay`, `abortable_delay`,
  `pseudo_jitter`)
- extraction preparation and fingerprinting (`prepare_candidate`,
  `prepare_fragments`, `bind_entities`, `lexical_text`, `append_contents`)
- presentation (`report`, `report_indexing`, `report_embedding_progress`,
  `describe_files`, `build_index_result`, `TimingCollector`)

These responsibilities are not merely co-located: they are **joined by 8- and
9-argument functions** whose arguments are the orchestrator's mutable locals:

```rust
// pipeline.rs:1443-1446
#[expect(clippy::too_many_arguments, reason = "the ordered outcome handler
    updates embedding, commit, and progress state together")]
fn apply_embedding_outcome(
    context, diff, progress_base, timings, stats,
    bulk_commits, bulk_documents, outcome) -> Result<(), EngineError>
```

`queue_bulk_commit` (9), `flush_bulk_commits` (7), `apply_embedding_files` (9),
`index_candidates_inner` (7 + a `&mut FuturesUnordered`). The same seven locals
are threaded through every function: `context, diff, progress_base, timings,
stats, bulk_commits, bulk_documents`. That is a missing type, not a missing file.
Splitting into files without introducing that type would reproduce the reviewer's
rejected "move code into more files" outcome.

**F2 — Four freshness mechanisms answer four different questions; the
orchestration is duplicated, the evidence is not. [merge orchestration only]**

| Mechanism | File | Question it answers | What it must never be used to infer |
|---|---|---|---|
| Manifest version + generation + `published_ms` | `workspace/manifest.rs`, `workspace/index.rs` | Is the generation readable and is its format compatible? | that the source is unchanged, or that storage is intact |
| `clean_scan.json` tree hash | `indexing/clean_scan.rs` (749) | Did the source tree *and* the storage tree change since the last published pass? | that a pending build/publication is complete |
| `read_only_noop_pass` | `indexing/service.rs:318` | Is there indexing work to do (scan+classify+diff)? | that storage is trustworthy |
| `health.json` trust record | `storage/health.rs` (256) | Is the native storage verified and unchanged since verification? | anything about source freshness |

These are **independent observations**, not mutually exclusive states: a
workspace can simultaneously have a current manifest, a changed source tree, a
trusted storage record, and no pending work. Collapsing them into one exclusive
enum (`ManifestCurrent | CleanScanHit | …`) would be wrong, and the owner is
right to reject it.

What *is* duplicated is the orchestration: four call sites in
`WorkspaceIndexService` each re-decide "call this, interpret failure as
fall-through", and `clean_scan::eligible` is a 20-condition negative conjunction
over unrelated `IndexOptions` fields (`clean_scan.rs:402-420`) whose only meaning
is "no per-run option was set".

Target shape — a struct of independent evidence plus one pure decision:

```
struct Freshness {
    manifest: ManifestState,        // Current | Missing | RebuildRequired{reason}
    source:   SourceEvidence,       // Unknown | Unchanged(hash) | Changed(hash)
    storage:  StorageEvidence,      // Unverified | Trusted | Denied(reason)
    pending:  PendingWork,          // Unknown | None | Some(counts)
}
fn next_action(&self, request: &IndexRequest) -> Action
    // Action = Skip{reason} | VerifyStorageThenPass | Pass
```

Each observer keeps its own fail-closed semantics and its own documented
question; only the *decision* is centralised, and it is a pure function over the
four values, which makes it testable without native storage.

Also replace `verify_clean_scan_before_index`'s
`Option<(bool, Option<String>, bool)>` (`service.rs:883`) with a named struct.

**F3 — The model runtime layer is clean and should be the template. [keep]**

`models/` (catalog → artifacts → runtime lease → backend) has a single seam
(`EmbeddingModel` SPI + `ModelRuntimeLease`), bounded caches, and adapters that
are 100–200 lines. `pipelines/indexing/model_progress.rs` (120 lines) adapts
model lifecycle → index progress at exactly one boundary. This is what the rest
of the engine should look like.

**F4 — `zg/src/main.rs` is a 2,085-line composition root. [split]**

It holds runtime construction, CLI dispatch, engine lifetime, daemon client
fallback, install-plan execution, config handling and error rendering. A binary
should be `main() -> exit code` over `exec::{context, index, server, config,
install}`.

**F5 — `cli/install.rs` implements 10 agent integrations with 5 near-identical
functions each. [merge]**

`Agent::{Claude, Codex, OpenCode, Cursor, Qwen, Qoder, Copilot, VsCode, Grok,
Pi}` × `detect_*`, `install_*`, `install_*_into`, `uninstall_*`,
`uninstall_*_from`, × JSON / JSONC / TOML config dialects. The file also
contains raw-mode terminal handling (`SelectionRawMode`, `select_agent_key`,
`render_agent_selection`, `prompt_agent_line_selection`, ~160 lines) which is
presentation, not installation. `install/upgrade.rs` repeats the same dialect
logic again for upgrades.

### 2.2 Control flow and state transitions

**F6 — The embedding pipeline control flow is open-coded six times. [fix]**

In `index_candidates_inner` (pipeline.rs:1004–1263):

- `ensure_model_prepared(...)` + `push_embedding(...)` + `current_fragments = 0`
  appears **5 times** (lines 1053, 1192, 1201, 1205, 1217) and the push alone a
  6th time (1246).
- `while let Some(outcome) = running.next().await { apply_embedding_outcome(…8 args…) }`
  appears **4 times** (1062, 1229, 1248, and via `drain_embedding_futures` at 996).
- `flush_bulk_commits(…7 args…)` appears **3 times** (1074, 1254, and inside
  `queue_bulk_commit` twice).

Every one of those blocks is identical modulo the batch it pushes. The pipeline's
real control flow (`prepare → batch → embed → commit`, bounded by source bytes,
prepared bytes, fragment count, task concurrency and native row count) is
therefore expressed as five interleaved copies at three nesting levels. This is
the single largest simplification opportunity and the single largest source of
subtle-bug risk (a bound added to one copy is not added to the others).

**F7 — Fresh-build and incremental are distinguished by repeated predicates
rather than by one policy value. [merge]**

`storage.is_fresh_build()` is consulted at `pipeline.rs:1169, 1487, 1564` and
`storage.is_bulk_ingestion()` inside `store/mod.rs:658, 802, 829`. Those six
sites implement three different behaviours (batched vs per-file commit, queued
vs immediate flush, deferred vs forced maintenance). Additionally
`service.rs:455` decides fresh-build mode from
`rebuilding || storage_is_empty` — i.e. an incremental pass on an empty index
silently becomes a bulk ingestion. That rule is correct but is only discoverable
by reading `run_index`.

**F8 — Index job state is spread over 16 fields and 7 mutexes. [merge]**

`zg-daemon/src/job_scheduler.rs:176-199`, `ScheduledJob`:

```
id, canonical_root, trace_id: Mutex, blocked_by: Mutex, submitted_at,
started_at: Mutex, snapshot: Mutex, options: Mutex, pending_changes: Mutex,
cancellation, shared: AtomicBool, result: Mutex, finished: AtomicBool,
completed: Notify, coalescing_wakeup: Notify, lane_wakeup: Notify,
watch_coalescing: Mutex
```

`JobState` is a 5-variant enum, but consistency between `snapshot.state`,
`finished`, `result` and `blocked_by` is maintained by convention across
`create_job`, `spawn_job`, `finish_job`, `finish_cancelled`, `supersede_watch`.
A single `Mutex<JobCell>` holding `{state, options, changes, result, timestamps}`
plus one `Notify` would make illegal states unrepresentable.

Owner correction accepted: the target is not "one mutex because fewer is better".
Several of these fields genuinely hold concurrently (`blocked_by` while `Queued`,
`result` after `Succeeded`, `watch_coalescing` while queued-but-not-started), so
the work starts with the transition table (§Phase 6) rather than with a struct
shape. The concrete defect that motivates any consolidation is narrower and
provable: `snapshot.state == Succeeded` and `result == None` are both reachable
today, because `finish_job` and the `result` write are separate critical
sections. Consolidation is justified as *making that pair inseparable*, not as
field-count reduction.

Related: `merge_options` + `merge_runtime_options` (75 lines) encode per-field
merge rules for `IndexOptions`' saved-vs-runtime override pairs
(`device`/`runtime_device`, `model_cache`/`runtime_model_cache`,
`api_key`/`runtime_api_key`, `allow_remote`/`authorized_remote`). The pairing
exists to keep persisted config separate from per-request overrides; it is
legitimate, but the merge rules should be a method on `IndexOptions`, not a
scheduler function that must be updated whenever an option is added.

**F9 — Store maintenance state is five overlapping fields; model the transitions
before choosing a representation. [fix — representation deferred]**

`finalize_writes_detailed` (`store/mod.rs:923`) coordinates five interacting
variables: `dirty: u8` bitmask, `needs_optimize: bool`, `forced_maintenance:
bool`, `optimizing: bool`, a durable `optimize_marker` file, plus
`write_generation` to detect writes that arrive during maintenance. The
correctness reasoning is well documented, but `dirty` and `needs_optimize` encode
overlapping facts and the success path re-derives `settled` from three of the
five.

Owner correction accepted: **fewer fields do not automatically mean better
correctness**, and several of these can legitimately hold at once (a collection
can be dirty *and* maintenance-forced *and* have arrivals during the run). The
plan therefore does not prescribe an enum. It prescribes, in order:

1. Write the state-transition table as a document plus a table-driven test:
   * which combinations are reachable, which must be treated identically, which
   are forbidden, and which durable marker state each implies. *
2. Only then choose the representation — a struct, an enum, or a struct with an
   enum for the mode and bits for the per-collection debt, whichever the table
   evidences.

The likely outcome is a struct with an explicit `MaintenanceMode` (rotating /
forced) plus the dirty bits kept as bits (they are genuinely per-collection),
which is *not* the 5-variant enum this audit first proposed. The win is the
written transition table, not the field count.

**Live vs dead GC (owner question).** The live path is entirely inside
`run_maintenance` (`store/mod.rs:1074`–~1300):

```
finalize_writes_detailed
  -> run_maintenance
       flush fragments (outside state lock) + scalar tables (under state lock)
       if forced  -> finish_forced_maintenance: seal_all + build_indexes for every
                     dirty collection (fresh-build path)
       else       -> PlanCandidate per collection from native maintenance_plan
                     -> decide_maintenance_with_policy
                     -> one MaintenanceAction {Seal | BuildIndexes | Evacuate | Consolidate}
                     -> executed inline (store/mod.rs:1252-1300)
                     -> gated by the cross-process MaintenanceLease
```

Dead (compiler-proven, `#[allow(dead_code)]`): `next_gc_target`,
`gc_sequential_enabled`, `optimize_one`, `optimize_dirty`
(`store/mod.rs:1742-1835`) — a complete sequential round-robin GC policy gated by
the `ZG_GC_SEQUENTIAL` environment variable, superseded by the plan-based policy
— plus `Fragments::needs_optimize` and `StoreState::gc_cursor`. The four
per-collection `optimize()` methods (`directories`, `entities`, `files`,
`fragments`) are also production-dead but are still **referenced by tests**
(`store/tests.rs:1546-1574`, `2820-2822`, `2966-2968`), so removing them means
removing those tests too. `optimize_with_backoff` and `is_iterator_exclusion`
are **live** (used by `finish_forced_maintenance`); the earlier draft wrongly
listed them as dead.

### 2.3 Ownership, borrowing, allocation and copies

**F10 — The whole stored file table is copied twice per plan pass. [fix]**

`plan_pass` (`pipeline.rs:481`) does `let all_stored = storage.list_files()?;`
which already allocates a fresh `Vec<FileRecord>`, then
`classify_files(… &all_stored …)` immediately does `let stored = stored.to_vec();`
(pipeline.rs:3151) plus `workspace.clone()`, purely to satisfy `spawn_blocking`'s
`'static` bound. On a 700k-file workspace that is the complete `FileRecord`
table copied twice, once per pass, and `index_workspace` runs up to **two**
passes (`retry`). `read_only_noop_pass` (`service.rs:318`) does the same for a
read-only probe. Target: pass `Arc<Vec<FileRecord>>` across the blocking
boundary, or enumerate inside the blocking task.

**F11 — Search result assembly clones each owner entity and file repeatedly.
[fix]**

`load_search_hits` (`store/mod.rs:2069`): for N hits across F files it
1. builds `entity_ids: HashSet<String>` (clone of every entity id),
2. builds `file_ids: HashSet<FileId>`,
3. calls `files.fetch(&file_ids)` → `HashMap<FileId, FileRecord>`,
4. for each entity: `fragment.id.as_str().to_owned()` as map key **and**
   `fragment.clone()` as value, then `entities.insert(entity.id().clone(),
   StoredEntity { entity, file: file.clone() })`.

So each hit pays two `EntityId` clones, one `String` key clone and one full
`FileRecord` clone; a file with k matched entities is cloned k times. The map
keys duplicate data already inside the values. Target: index-based access
(`Vec<StoredEntity>` + `HashMap<EntityId, usize>` borrowing into it) or
`Arc<FileRecord>`.

**F12 — `TimingCollector` is used as a metrics channel via `Duration::ZERO`.
[fix]**

15 sites in `pipeline.rs` (24 across `src/`) record a byte count, an entity count, a capacity or a boolean outcome
with a zero duration, e.g. `pipeline.rs:1807`:

```rust
timings.record("index_prepare_text_source_capacity_bytes", Duration::ZERO, text.capacity());
```

`prepare_candidate` alone does this 7 times (pipeline.rs:1807, 1816, 1824, 1882, 1887, 1892, 1897), and
`record_reconcile_timings` (`pipeline.rs:3544`) emits 7 of its 9 entries this
way. A `TimingEntry { duration_micros, count }` cannot represent "bytes" or
"gauges", so consumers must know per-name conventions. Target: `Timings`
(durations) and `Counters`/`Gauges` (values) as separate collectors, serialised
into `IndexResult` as separate arrays.

**F13 — `extraction::ExtractionProfile` is threaded through every extractor
signature. [merge]**

`spi.rs:75-110` is a 12-field, 9-`Duration` struct; `profile` appears 128 times
in `extraction/`, `&mut ExtractionProfile` in 11 signatures, and there are 21
"profiled"/non-profiled function pairs (`extract`, `extract_profiled`,
`extract_for_indexing`, `extract_for_indexing_profiled`,
`extract_plain_text_entities_profiled`, …). Each extractor therefore carries
instrumentation in its type regardless of whether profiling is on. Target: one
`&mut Metrics` parameter defaulting to a no-op sink, or a `#[cfg(feature =
"extract-profile")]` build. This removes the duplicated non-profiled entry points
entirely.

**F13b — Is telemetry redundant now that `resource_profile.rs` exists?
[no — three channels, three questions; keep all three, fix the shape]**

| Channel | Availability | Question | Granularity |
|---|---|---|---|
| `pipelines/indexing/resource_profile.rs` | opt-in (`ZG_INDEX_RESOURCE_PROFILE`), best-effort, off by default | how much RSS/PSS/swap/IO at which phase | ~10 `/proc` samples at named events |
| `TimingCollector` | always on, part of `IndexResult.timings` (crosses daemon and MCP) | how long each stage took, aggregated over passes | ~44 stage entries |
| `ExtractionProfile` | always on, folded into the collector | which extraction sub-stage cost what, and how much capacity was retained | 9 durations + 7 counts per file |

`resource_profile` cannot replace the other two: it samples the **process**, not
the stage; it is disabled by default, so it cannot serve the API contract; and it
carries no per-file attribution. What it *can* replace is the ad-hoc capacity
accounting, if that accounting were made a first-class part of the profile — but
today the profile is not in the result path.

So the finding is not "telemetry is redundant"; it is "two of the three channels
are being used as a generic key-value bag". The fix is the split in F12/F13, and
one additional rule: a measurement belongs to `resource_profile` only if it is
process-level and may be absent, and to `IndexResult` only if a caller can act on
it.

**F14 — Fingerprint preparation does O(entities × models) work with string
clones. [fix]**

`prepare_candidate` (`pipeline.rs:1859-1972`) builds
`owners: HashMap<EntityId, String>` (one `String` clone of a model reference per
entity), then for every fragment linearly scans `context.embedding_models` for a
matching `reference()` and clones the reference into `fragment.model`. With one
model this is N string clones and N linear scans per file for no information
gain. Target: resolve each distinct model reference to an index once per file
and store the index (or an `Arc<str>`).

**F15 — Structural copies in the file/materialisation path are justified;
`doubles` and `to_owned()` on hot paths are not. [keep]/[fix]**

Cloning is *not* uniformly wrong here:

- `prepare_candidate_file` keeps `source.bytes` and `String` text separately
  because extraction borrows ranges into the decoded text — [keep].
- `source_text.into_owned()` (pipeline.rs:1830) forces a copy even when decoding
  produced a borrowed `Cow` — [fix]: keep the `Cow` and pass it through, or
  accept the copy explicitly with a comment.
- `PreparedFile` → `PendingFileCommit` moves (no copies) — [keep].

Relevant coupling: `timings.record("index_prepare_text_source_capacity_bytes",
Duration::ZERO, text.capacity())` deliberately promotes borrowing to owning so
the reported capacity is stable. F12 and F15 are the same defect seen twice.

### 2.4 Resource bounds and backpressure

**F16 — The declared budgets do not bound the resident payload. Five terms, only
one counted. [fix]**

`pipeline.rs:77-84` declares `INDEX_PIPELINE_SOURCE_WINDOW_BYTES = 64 MiB`,
`PREPARED_FILE_BYTES = 256 MiB`, `PREPARED_WINDOW_BYTES = 512 MiB`, with an
honest caveat that these are payload budgets, not an RSS cap. That caveat
understates the gap. During one indexing run the live payload is:

| Term | Content | Counted today? |
|---|---|---|
| A. Prepared window | `current_batch` + files already moved into embedding futures | **yes** — `window_prepared_bytes`, reset only at full drain, so in-flight futures stay counted |
| B. Queued bulk commits | `bulk_commits: Vec<PendingFileCommit>` — entities + fragments + vectors waiting to flush | **no** |
| C. Embedding transients | tokenized inputs, model activations, output buffers inside the backend | **no** |
| D. Produced vectors | `Vec<Vec<f32>>` per file, held in `EmbeddingBatchOutcome.outcomes` until commit | **no** |
| E. Extraction temporaries | tree-sitter nodes, decode buffers, chunk vectors | **partially** — only the capacities the extractor chooses to report |

Term **B** is the one that breaks the bound: `queue_bulk_commit` flushes at
`BULK_INGEST_FILE_LIMIT = 32` files or `BULK_INGEST_NATIVE_ROW_LIMIT = 1_024`
documents, and each queued commit holds a full `PreparedFile`-derived payload,
each of which may be up to `PREPARED_FILE_BYTES = 256 MiB`. The window counter is
reset when the window drains, but the payload **stays resident** in
`bulk_commits`. The nominal worst case on this host (15 GiB RAM) is therefore
32 × 256 MiB ≈ 8 GiB of committed-but-unflushed payload, entirely outside every
declared budget.

Term **D** is also structural rather than incidental: vectors are produced by
embedding and only consumed by commit, so the count is
`fragments_in_flight × dimension × 4` bytes per model, unbounded by any constant.

Two more defects in the same mechanism:

- The bounds are enforced at four separate sites
  (`source_file_exceeds_pipeline_limit`, `pipeline_window_needs_drain`,
  `prepared_file_exceeds_pipeline_limit`, `prepared_window_needs_drain`) over
  four bare locals of `index_candidates_inner`, reset in only one of three drain
  paths. A bound added to one site is not added to the others.
- `EmbeddingScheduler::task_concurrency()` returns `policy.maximum`, so the number
  of concurrently resident embedding batches is `maximum` regardless of the
  adaptive `state.current` that the semaphore actually admits. Term C therefore
  scales with the *configured* maximum, not the running concurrency.

Target: one `Budget` value owning A–E with an explicit `resident_bytes()`, one
flush decision that accounts for B before it accepts another commit, and a stated
invariant `resident ≤ WINDOW + one_file + queued_commit_cap + embed_transients`
where each term has a named constant and a test that asserts the arithmetic. The
current code cannot state that invariant, which is why the bound has not been
"solved" — it was never a single bound.

**F17 — CPU-bound preparation and synchronous native IO run on tokio worker
threads. [fix — needs measurement first]**

`prepare_candidate` performs decode, tree-sitter extraction, chunking, SHA-256
fingerprinting and entity binding inline in an `async fn` (no `spawn_blocking`
between pipeline.rs:1764 and 1993). `commit`/`finalize` call the synchronous
`IndexStorage` trait directly (`bulk_ingest_files`, `replace_file`,
`finalize_writes_detailed`) — all of which are blocking native calls. Today the
only `spawn_blocking` in the indexing path is `classify_files` (3150).

Recorded prepare cost in `BOTTLENECK-REGISTER-20261207.md` is ~391 ms/file, and
`fragments.seal_all()` dominates finalize at 94–99%. With daemon scheduler
concurrency defaulting to 2 and tokio workers defaulting to core count, two
concurrent index jobs can occupy two workers for seconds at a time.

This is stated as a hypothesis with evidence, not a measured latency regression;
Phase 8 measures it before changing execution strategy.

**F18 — Two batch limits, two different guarantees; both are required.
[keep both, document the contract]**

Owner correction accepted: the native re-chunking must not be removed.

- The **pipeline** limit (`BULK_INGEST_FILE_LIMIT = 32`,
  `BULK_INGEST_NATIVE_ROW_LIMIT = 1_024`) exists for latency and memory: it bounds
  how much payload one commit slice materialises and how long a flush blocks.
- The **native** re-chunking in `Entities::bulk_ingest_files` exists as a
  native-boundary guarantee: whatever a caller passes, no single native write
  exceeds the row limit, including the single-oversized-file case that the
  pipeline deliberately admits.

These are different invariants at different layers, and the inner one must hold
even if the outer one is bypassed (a test storage, a future caller, a retry path).
The defect is only that the relationship is undocumented: nothing states that the
pipeline bound is a *performance* policy and the native bound is a *correctness*
policy, so the native chunker looks like dead duplicate logic (which is how this
audit initially mis-filed it).

Target: keep both, name them differently (`COMMIT_SLICE_TARGET` in the pipeline,
`NATIVE_ROW_LIMIT` in the store), document the two guarantees at both sites, and
add a test that feeds the store a batch larger than the native limit to prove the
inner guarantee holds independently.

### 2.5 Fresh rebuild vs incremental paths

**F19 — Both paths exist, both are correct, and they share everything except the
commit. [keep structure, merge implementation]**

- Fresh build: `IndexStore::open_for_bulk_ingestion` → `bulk_ingest_files`
  (bounded micro-batches) → `force_maintenance` → `finish_forced_maintenance`
  (seals every writing segment, builds every index) → `close` → publish staged
  generation atomically (manifest replace is the commit point).
- Incremental: `replace_file_with_graph` per file under the store lock, fragment-
  level delta via `Fragments::retain_unchanged`/`delete_ids`/`write`, then
  bounded one-action maintenance rotation.

What differs is genuinely three things: batch scheduling, maintenance policy
(forced vs rotation), and completion marker. What is duplicated is the decision
*where* to branch — six `is_fresh_build`/`is_bulk_ingestion` sites (§F7) and two
parallel commit pipelines (`commit_file` re-enters `commit_bulk_files` with a
one-element vector, `pipeline.rs:1564`).

Target: one `CommitSink` value chosen once, with `batch_limit()`,
`flush_policy()`, `maintenance_mode()` and a single `commit(batch)` operation.

**F20 — Publication and recovery are well designed; keep them. [keep]**

`workspace/index.rs` implements a genuinely careful two-phase publication:
`prepare_build` (record + staged dir) → `publish_build` (backup swap + atomic
manifest replace as the single commit point) → `recover_build_with` (rollback,
`is_committed` check, manifest-hash guard against concurrent publication) →
`discard_build` (generation guard so a stale completion cannot discard a newer
attempt). This is the highest-quality concurrency reasoning in the codebase and
must survive the refactor unchanged in semantics.

### 2.6 Error handling, cancellation and recovery

**F21 — The `EngineError` contract is good. [keep]**

Stable codes, `ErrorSite` capture with `#[track_caller]`, transport-safe
`ErrorReport`, explicit retryability. One defect: `is_retryable()` and callers
reason about codes by string comparison, and `store/mod.rs:1721`
`is_iterator_exclusion` decides retryability by lowercasing `error.to_string()`
and searching for `"iterators are open"`. That is a native-error-class
distinction turned into a substring match. Target: a `NativeClassifier` at the
`zvec` boundary that maps the native failure into a typed variant once, instead
of one place where the mapping already exists (`storage/zvec.rs`) and one place
where it is re-derived.

**F22 — `map_host_error` / `host_engine_error` are duplicated verbatim across
crate boundaries. [merge]**

`pipeline.rs:3473-3508` and `workspace_runtime.rs:1615-1655` implement the same
6-arm match twice, with different constructor styles
(`EngineError::new_at(CODE, …)` vs `EngineError::cancelled(…)`). Divergence risk
is real: one uses `EngineError::INVALID_ARGUMENT` and the other
`EngineError::invalid_argument`. Target: `impl From<HostError> for EngineError`
in `zg-host-native`'s nearest consumer, or a small shared mapping module.

**F23 — Cancellation is checked at loop granularity, which is appropriate, but
the check is spelled three ways. [merge]**

`throw_if_cancelled` (pipeline.rs:3465), `check_cancelled`
(`lexical/mod.rs:170`, `clean_scan.rs:107`), and inline
`signal.is_some_and(CancellationToken::is_cancelled)` (12+ sites). Each returns a
slightly different message. Target: one `Cancel` newtype wrapping
`Option<CancellationToken>` with `check()`, `sleep(d)` and `control()`.

**F24 — Cancellation between commit and publication is handled correctly.
[keep]**

`run_index` (`service.rs:424`) reports `Finalizing` after optimization completes,
then `writer.retire().await`, then `storage.close()`, then re-checks
cancellation *before* publication. So a cancelled index never publishes a
half-written generation. `read_only_noop_pass` deliberately does not allocate
file IDs (`resolve_ids: false`). Preserve both.

One residual: `IndexStore::write` removes `health.json` before the first
mutating operation of a session "because a native write can partially mutate
storage". `resolve_file_ids` is routed through `write` although it only appends
to an allocation sequence — so a session whose only "write" is ID allocation
loses the trust record and forces a full `verify_storage` next open. Target:
separate `write()` from `allocate()`.

### 2.7 Dead code, legacy mechanisms and duplicate logic

**F25 — `extraction::candidate` and its entire dependency tree have no
production caller. [remove]**

Verified by grep of every identifier it exports: `candidate::`, `CandidateItem`,
`ExpandRequest`, `expand(`, `csharp_facts`, `sql_facts` are referenced *only*
from within the dead tree and from its own tests.

| Module | Production lines | Test lines | Production callers |
|---|---|---|---|
| `extraction/candidate.rs` | 683 | 1,941 | **none** |
| `extraction/csharp_facts.rs` | 1,295 | 451 | only `candidate.rs` |
| `extraction/sql_facts.rs` | 479 | 271 | only `candidate.rs` |
| **total** | **2,457** | **2,663** | |

It is hidden by `#![allow(dead_code)]` at the top of all three files. Eight of
the module's tests are `#[ignore]`d pending "the external HRM2.0 checkout" and
"frozen B0/dev receipts" — i.e. research pilot harnesses compiled into the
shipped crate. `extraction/code/outline.rs` (`code_outline`) *is* live
(`indexed_search/context.rs:355`) and must be kept.

**F26 — A complete second GC implementation is dead. [remove]**

Eleven `#[allow(dead_code)] // legacy path; retained for the non-Linux fallback`
items plus one field:

| Item | Location |
|---|---|
| `Directories::optimize`, `Entities::optimize`, `Files::optimize` | `storage/{directories,entities,files}/mod.rs` |
| `Fragments::needs_optimize`, `Fragments::seal(name)`, `Fragments::optimize` | `storage/fragments/mod.rs:490,556,606` |
| `next_gc_target`, `gc_sequential_enabled`, `optimize_one`, `optimize_dirty` | `storage/store/mod.rs:1742-1835` |
| `StoreState::gc_cursor` | `storage/store/mod.rs:175` ("replaced by the plan cursor file") |

`optimize_one` + `optimize_dirty` + `next_gc_target` + `gc_sequential_enabled`
together are a **complete alternative maintenance policy** — sequential
round-robin GC gated by the `ZG_GC_SEQUENTIAL` environment variable, spawning
`std::thread::scope` workers per collection — superseded by
`decide_maintenance_with_policy` (plan-based, one action per pass). Note
`Fragments::seal_all` (line 537) is live and used by forced maintenance; only
`seal(name)` is dead. `optimize_with_backoff` (75 lines of retry with
`std::thread::sleep`) exists only to service this path.

The comment's claim of a "non-Linux fallback" is not supported: neither
`decide_maintenance_with_policy` nor the planner contains `cfg` divergence, so
there is no platform on which these are reachable.

**F27 — Two response paths for the same batch-commit outcome. [merge]**

`record_invalid_commit` and the `Err(error) if error.code() == INVALID_ARGUMENT`
arms appear in `commit_incremental_file` (1583) and `commit_bulk_files` (1661)
with the same body. Same class: `mark_file_failed`, `mark_file_skipped`,
`record_file_failed` each take a `&FileRecord` and re-derive a message that
`finish_file_commit` also formats.

**F28 — Progress reporting is 59 literal constructions for a 6-field struct.
[merge]**

`IndexProgress { phase, files_total, files_indexed, files_failed, detail,
embedding }` is written out in full 59 times across 11 files, most with 3–4
`None`s and `..Default::default()` avoided. `pipeline.rs` alone has 8, all shaped
`IndexProgress { phase: X, files_total: Some(..), files_indexed: Some(..),
files_failed: None|Some(0), detail: Some(string), embedding: None|Some(..) }`.
Target: `IndexProgress::phase(IndexProgressPhase)` builder plus
`.files(total, indexed, failed)`, `.detail(impl Into<String>)`,
`.embedding(..)`. Cuts ~150 lines and makes "did I forget embedding progress"
statically visible.

**F29 — Verify-then-write duplication in the store's bulk path. [merge]**

`bulk_ingest_files` (`store/mod.rs:654`) validates and writes a batch;
`mark_file_failed`/`mark_file_skipped`/`update_file_snapshot`/`delete_file` each
contain a `if self.bulk_ingestion { … bulk_ingest_files(&batch) … }` re-entry
(802, 829) that revalidates an already-validated single file. Two-thirds of the
bulk path is shared with the incremental path but expressed as a copy.

### 2.8 Testability

**F30 — 920 tests in `zg-engine` (50% of the total suite), and the suite is only
green when run serial. [fix]**

Measured 2026-12-09: serial → 815/0; default parallelism → 814/1, a different
test failing on each run, every failure a native
`Can't lock read-write collection` (see P-2). Serial-green is the current contract
and nothing documents it.

Test-only globals the suite depends on: `DIRTY_OPTIMIZE_TEST_HOOK` (thread-local
`Cell<(u64,bool)>`), `DIRTY_OPTIMIZE_TEST_ACTIVE`, `FINALIZE_TEST_PAUSE_AFTER_SNAPSHOT`
/ `_REACHED` / `_RELEASE` (an `AtomicBool` handshake), `SEGMENT_CAP_TEST_OVERRIDE`,
`MAINTENANCE_LEASE_TEST_FORCE`, `MAINTENANCE_LEASE_TEST_BUSY`,
`OPTIMIZE_TEST_HOOK`, `OPTIMIZE_TEST_ACTIVE`, plus 11 `*_for_test()` accessors on
`IndexStore` and two environment-variable modes (`ZVEC_GREP_MAINTENANCE_LEASE`,
`ZG_SEGMENT_MAX_DOCS`). Tests must therefore take `M3_TEST_LOCK` or
`WAL_RECOVERY_TEST_LOCK` to serialise, and one test
(`close_waits_for_in_flight_fragment_optimization`) still sets the global segment
cap with a raw setter instead of the `SegmentCapGuard` its neighbours use.

These globals exist because the behaviours they force (deferred GC, lease
contention, finalize interleaving, in-flight optimize) are not injectable.

Target: inject a `MaintenancePolicy` / `StoreHooks` value (test impl supplies
delays, failures and lease contention) at `IndexStore::open`; the production
constructor passes the real policy. That removes 10 statics, 2 test locks and the
env-var modes, and makes the parallel constraint a property of the *fixture*
rather than of the process.

**F31 — Research harnesses are compiled into unit-test builds. [remove/move]**
Beyond F25: `pipelines/indexed_search/ranking/replay.rs` is a `#[ignore]`d
`tests` submodule inside `src/` that reads external snapshot JSON;
`extraction/service.rs:348` is an `#[ignore]`d "frozen fixture root and hash"
test; `candidate.rs` holds 6 more. These belong in `benches/` or
`examples/` (there is already `examples/index_bench.rs`) where an absent fixture
is a skip rather than a shipped artifact.

**F32 — Integration tests already cover the risky contracts; use them as the
refactor's regression gate. [keep]**

`zg-engine/tests/`: `storage_crash`, `index_corruption_recovery`,
`index_version`, `noop_fast_path`, `concurrent_queries`, `file_selection`,
`index_skipped_content`, `engine_storage`, `scan_failures`.
`zg/tests/`: `implicit_index`, `server_lifecycle`, `index_progress`,
`lexical_modes`, `auth`, `install`, `upgrade_installed`.
These are the behaviours the plan must not change, and they are already written
against public surfaces (`r1_public_api.rs`), which is the right shape.

---

### 2.9 `zg-transport-mcp` audit (owner: in scope)

5,309 lines in 6 files. `lib.rs` is 3,754 (production ≈2,495; tests start at
2,496) and holds 6 `#[tool(...)]` handlers, 6 input structs, 20 output structs,
9 `normalize_*` functions and 9 `From` impls.

**F33 — `lib.rs` again holds four responsibilities in one file. [split]**
Tool routing (rmcp), input DTO + JSON Schema, normalization/validation, and output
DTO + formatting are interleaved in one 3,754-line file. Same defect class as F1,
same fix shape: `tools/`, `input/`, `output/`, with the router as the only file
that knows about `rmcp`.

**F34 — The rg argument dialect is correctly shared, not duplicated. [keep]**
`RgInput::into_request` (`lib.rs:1762`) tokenises the shell command string with a
local lexer (`scan_rg_command`, quote/escape handling) and then calls
`zg_cli::managed_rg::parse_rg_args`. So there is exactly one implementation of the
managed-rg dialect and one shell lexer that is MCP-specific by necessity (the MCP
tool receives a command string, not an argv). This is the right structure and
should be preserved — it is listed here because a file-level reading suggests
duplication that does not exist.

**F35 — 20 output DTOs are justified by `JsonSchema`, but they are the MCP JSON
contract and should own it explicitly. [keep, relocate]**
Engine result types do not derive `schemars::JsonSchema`, and MCP tools must
publish output schemas, so a projection layer is required; `zg-cli` does not
duplicate it (it renders directly, 0 parallel structs). The issue is placement,
not existence: the DTOs and the formatting functions
(`context_result_to_tool_result`, `info_result_to_tool_result`,
`index_operation_to_result`) are mixed with routing. Move them to `output/` so the
MCP wire contract has one owner.

**F36 — `setup.rs` (541 lines) is an elicitation form state machine inside the
transport crate. [keep, isolate]**
It implements a multi-phase first-run setup form over MCP elicitation
(`Phase`, `form()`, `accepted_content`, `binding`). The owner is defensible
(MCP-specific protocol), but it is UI state, not transport, and it should be
tested against elicitation responses rather than through the transport. Treat as
its own module boundary with direct tests.

**F37 — 4 untagged enums accept scalar-or-array to keep the schema ergonomic.
[keep, document]**
`GlobListInput`, `QueryListInput`, `PathListInput`, `TimeInput`. Each makes the
generated schema ambiguous (either form is valid), which is acceptable for tool
ergonomics but must be documented per field. Low severity; no change required
beyond a note in the tool description.

## 3. Target architecture

### 3.1 Principles

1. **One type per invariant.** Resource budgets, commit mode, freshness evidence
   and job state each become one value with one owner. No invariant expressed by
   a predicate repeated at N call sites.
2. **Stages produce values, not mutations of the orchestrator's locals.** The
   indexing run becomes a fold over batches; the seven threaded locals become
   one `RunState`.
3. **Instrumentation is a parameter with a no-op default, not a signature
   suffix.** No `*_profiled` twin functions.
4. **The public API surface does not change.** `api::*` option/result/progress
   types keep their serialized shape (they cross the daemon and MCP boundary).
   Internals are free.
5. **Blocking stays blocking; make the boundary explicit** rather than pretending
   native IO is async.
6. **Delete before abstracting.** Two-thirds of the "complexity" in §2.7 is
   removable without replacing it with anything.

### 3.2 Target module graph (`zg-engine`)

```
api/            public typed surface: options, result, progress   [keep, compress]
domain/         pure data; no IO, no native                          [keep]
workspace/      layout, manifest, locks, build publication FSM      [keep unchanged]
source/         discovery + selection + reading over host ports     [merge: file_selection + host usage]
extraction/     text -> entities; pure, no profile plumbing         [simplify]
models/         catalog, artifacts, runtime lease, backends         [keep]
storage/        store facade + one adapter per collection           [merge: mode unification]
index/          NEW name for pipelines/indexing:
                  run.rs        IndexRun (orchestrator + RunState)
                  pass.rs       scan -> classify -> diff -> plan
                  budget.rs     Window/Budget (all four bounds)
                  sink.rs       CommitSink (fresh vs incremental, one impl)
                  embed.rs      batching + scheduler + retry policy
                  prepare.rs    read -> decode -> extract -> fingerprint
                  evolve        result assembly + Counters
search/         merged retrieval:
                  route.rs      route resolution
                  recall.rs     fts/vector recall + adaptive pool
                  fuse.rs       fusion + evidence
                  context.rs    context assembly (was indexed_search/context.rs)
                  lexical.rs    direct/embedded grep path
                  paths.rs      path/symbol lookup
```

`zg-transport-mcp` target:

```
tools/    6 tool handlers (rmcp only here)
input/    DTOs + JsonSchema + normalization
output/   DTOs + From impls + formatting (the MCP wire contract)
setup.rs  elicitation form state machine, isolated
consent.rs remote-embedding consent, unchanged
```

Deltas from today: `pipelines/` disappears as a namespace (it named a
transient concept, not a module); `direct_search` + `path_search` +
`indexed_search` + `symbol_lookup` become one `search/` with an explicit route
enum (they already share `ContextOptions`/`ContextResult` and dispatch through
`ResolvedSearchRoute`); `lexical` folds under `search/` because it is the
implementation of one route.

### 3.3 Keep / merge / split / remove

| Item | Disposition | Why |
|---|---|---|
| `workspace/index.rs` publication + recovery FSM | **keep, unchanged** | F20: correct, well-reasoned, and the single commit point |
| `storage/health.rs` trust record | **keep** | self-contained, fail-closed, no coupling |
| `pipelines/indexed_search/writer.rs` (`WriterSession`) | **keep** | 123 lines, single responsibility, correct retire/drain |
| `pipelines/indexing/model_progress.rs` | **keep** | the adapter shape the rest should follow |
| `models/**` | **keep** | F3 |
| `EngineError` / `ErrorReport` contract | **keep** | F21 |
| `IndexStorage` trait | **narrow** to `plan_read` / `commit(FileCommit)` / `record_status` / `finalize` | currently 11 methods mixing read, allocate and write |
| `is_fresh_build()` + `bulk_ingest_files` branching | **merge** into `CommitSink` (F7, F19) | 6 sites → 1 |
| `index_candidates_inner` + 5 push blocks + 4 drain blocks | **rewrite** as `IndexRun` + `Batch` (F6) | the core deliverable |
| four window counters + four limit predicates | **merge** into `Budget` covering all five resident terms (F16) | the current bound does not bound the payload |
| `TimingCollector` | **split** into `Timings` + `Counters` (F12) | |
| `ExtractionProfile` param | **merge** into one optional `&mut Metrics` (F13) | 21 twin functions → 0 |
| `clean_scan` + `read_only_noop_pass` + manifest check + health check | **merge orchestration only** behind `Freshness` + one pure decision (F2); evidence stays four independent observations | |
| `StoreState` maintenance fields | **defer**; write the transition table first, then choose representation (F9) | |
| `ScheduledJob` 16 fields / 7 mutexes | **transition table first**; consolidate only what the table proves illegal (F8) | |
| `redact_*` (≈300 lines) in `job_scheduler` | **move** to `zg-observability` | log scrubbing is not scheduler logic |
| `map_host_error` ×2 | **merge** (F22) | |
| `throw_if_cancelled` / `check_cancelled` / inline checks | **merge** into `Cancel` (F23) | |
| `extraction/candidate.rs`, `csharp_facts.rs`, `sql_facts.rs` | **remove** (F25) | 2,457 prod + 2,663 test lines, zero callers |
| 11 `legacy path` items (dead sequential-GC policy) + `gc_cursor` (F26) | **remove** | no `cfg` fallback exists to serve |
| `ranking/replay.rs`, `service.rs:348` ignored tests (F31) | **move** to `benches/` | |
| 9 test-only globals + 2 env modes (F30) | **replace** with injected policy | |
| `cli/install.rs` 10×5 agent functions | **merge** into descriptor + 3 generic ops (F5) | |
| raw-mode terminal selection in `install.rs` | **move** to `cli/render/interactive.rs` | |
| `zg/src/main.rs` | **split** into `main` + `exec/*` (F4) | |
| `pipelines/` namespace | **remove** | replaced by `index/` + `search/` |
| `zg-transport-mcp/src/lib.rs` four responsibilities | **split** into `tools/` + `input/` + `output/` (F33) | |
| MCP `parse_rg_args` reuse + local shell lexer | **keep** | one dialect implementation, justified lexer (F34) |
| MCP 20 output DTOs + 9 `From` impls | **keep, relocate** to `output/` (F35) | required by `JsonSchema` |

### 3.4 Data lifecycle (target)

**File record lifecycle** (unchanged semantics, single writer path):

```
discovered(DiscoveredFile)
  -> ScannedFile { id: Option<FileId>, formats, detection_error }
  -> resolve_ids once per pass (allocate-only; does not invalidate trust)
  -> diff vs stored FileRecord            [pass.rs]
  -> prepare: FileRecord(NotIndexed) + entities + fragments + fingerprints
  -> embed: pending fragments -> vectors (or reused vectors)
  -> commit: FileIndexStatus::Indexed { epoch, entity_count }   [sink.rs]
  -> status transitions: Indexed | NotIndexed+pending | Failed(reason) | Skipped(reason)
  -> delete -> file + entities + fragments + directories released together
```

Invariant to preserve: `FileIndexStatus::Indexed` is the *only* completion gate
that makes vectors reusable (`load_reusable_vectors` refuses non-Indexed rows).
Fingerprint work in flight (4B) adds a second gate; the refactor must keep the
gate placement (read side) rather than the predicate spelling.

**Generation lifecycle** (unchanged, `workspace/index.rs`):

```
no index
  -> prepare_build (record{generation, previous_manifest, had_index, publishing=false})
  -> staged_index_dir  (~bulk ingestion, unpublished)
  -> publish_build: publishing=true -> swap index->backup -> staged->index
                    -> atomic manifest replace  == COMMIT POINT
  -> recover_build_with: rollback if !is_committed; guard on manifest hash
```

**Vector reuse lifecycle**: `EmbeddedQuery -> recall -> fuse -> rank -> context`,
with reuse gated by (Indexed status) ∧ (model matches) ∧ (input fingerprint
matches) ∧ (canonical fingerprint matches, per 4B). Reuse must stay a read-side
decision made in `prepare`, never a write-side shortcut.

**Job lifecycle** (target, single cell):

```
Queued -> Running -> {Succeeded | Failed | Cancelled}
             ^            |
             +-- followup -+   (watch supersede / change merge)
```

with `blocked_by`, `options`, `pending_changes` and `result` inside the same
`JobCell` lock as `state`, so "Succeeded but result is None" is unrepresentable.

---

## 3.9 Progress (updated 2026-12-13 night)

| Phase | State |
|---|---|
| 0 — baseline | **done** (`20de9603`); native artifact rebuilt for the release target |
| 1 — dead code | **done** (`958dfa4d`) |
| 2 — telemetry split | **done** — F12 (`16c5270e`), F13 (`e3205289`), F28 (`2e6e7983`) |
| 3 — pipeline restructure | **done-ish** — F16 `Budget` (`2e0b4da1`); `RunState` already existed; `CommitSink` extracted (`2d13d2f2`); fold collapse landed (`5ecf43c4`, bypass-preserving). Remaining: none scoped |
| 4 — store unification | **done** (`119335bc`, `1b40ecfd`) — classification moved to `zvec.rs`, maintenance fields grouped into `MaintenanceState` (grouping, not a 5-variant enum, by design), `StoreMode` replaces the bool; allocate_ids proven already distinct; `IndexStorage` narrowed to `plan_read`/`commit`/`record_status`/`finalize` (`1b40ecfd`) with two documented seams kept (`resolve_file_ids`, `load_reusable_vectors` — see trait doc) |
| 5 — freshness | **done** (`f16f21f8`) — `FreshnessEvidence` (renamed; four evidences stay independent), `CleanScanEligibility{eligible,reason}` with order-preserving checks, table tests |
| 6 — daemon job state | **done** (`ba798a7c`) — transition table + tests on `JobView`, representation kept (single-cell publication already excludes illegal pairs), `merge_options` -> `IndexOptions::merge_from`, `redact_*` -> `zg-observability` |
| 7 — testability/CLI | **done** — CLI items already landed upstream (`25fa8762`, `622bf2b5`); engine hooks injection landed (`d1a3fa99`: 11 test statics + 12 for_test fns deleted, `StoreHooks`/`OptimizeHook`/`FinalizeGate` injected, lease env read once at open). Production statics (native init, llama backend, registries) intentionally not folded — sketches in `refactor-phase7-statics-inventory-20261213.md` |
| 8 — execution/copies | **done with receipt** (`c27fc1ab`, `1b40ecfd`) — F10/F11 done (incl. F11 index-based fragments), F14/F15 already fixed, F17 not evidenced as starvation (receipt below); the ~30 s co-resident query wait is diagnosed as workspace-lock exclusion by design (receipt addendum), and P3 A/B is decided: keep rollover builder + cap 8 (receipt addendum) |

Wave execution 2026-12-13: two subagent waves (wave 1: Phases 3-CommitSink/5/6/7-audit; wave 2: Phases 4/3-fold/8) in isolated worktrees, cherry-picked after per-diff review. Native waste-audit items N1-N7 and R1-R4 landed separately (0027/0028) — see `native-and-rust-waste-audit-20261213.md`.

Details and environment traps: `refactor-checkpoint-20261209-night.md`.

## 4. Refactor plan

Each phase is independently reviewable, independently revertible, and ends with
a gate. Phase ordering is by risk-adjusted value: delete first, restructure
second, measure third. **No phase changes `api::*` serialized shapes.**

### Phase 0 — Baseline and ownership decision (blocking)
- Resolve §0 (land/park 4B). Record `git rev-parse HEAD` as the refactor base.
- Record a pre-refactor measurement receipt so later phases can prove
  no-regression: wall time, peak RSS, index size, files/s for one fixed workspace
  and one fixed model, plus `cargo test -p zg-engine` and `-p zg` pass counts.
- **Gate**: clean tree at a named SHA; receipt committed with hashes.

### Phase 1 — Dead code and legacy removal (no behaviour change)

**Destination decision for F25 (owner: move, don't lose the work).** Moving the
three files to `benches/` or `examples/` as-is does not work: they are written
against `crate::` internals and `pub(crate)` types, so an integration-test or
example target cannot see them without widening the public API. `examples/` also
already holds ten runnable harnesses (`index_bench`, `r1_evidence_pilot`,
`symbol_bench`, …) and these are `#[test]` functions, not `main`s.

So the move is a **module move inside the crate**, to the test-only module tree:

```
src/extraction/candidate.rs      -> src/extraction/tests/rag_candidate/expand.rs
src/extraction/csharp_facts.rs   -> src/extraction/tests/rag_candidate/csharp_facts.rs
src/extraction/sql_facts.rs      -> src/extraction/tests/rag_candidate/sql_facts.rs
declared by:  #[cfg(test)] mod rag_candidate;
```

Effect: identical code and identical tests, but ~2,460 lines leave the shipped
library and the `#![allow(dead_code)]` headers disappear because the code is now
*used only by tests*, which is true. No rewrite, no test deletion, and the pilot
harnesses stay runnable with `cargo test -p zg-engine rag_candidate -- --ignored`.

Reachability was re-checked exhaustively before planning the move: all **39**
public items across the three files were grepped workspace-wide; the only hits
outside the tree are homonyms in unrelated modules
(`macros::file_formats::expand`, `ranking::query::query_tokens`). Zero production
callers.

Phase 1 verification, mechanical and cheap:
```
cargo check -p zg-engine --lib            # moved files must NOT be compiled
cargo check -p zg-engine --all-targets    # they must still compile as tests
cargo test  -p zg-engine rag_candidate -- --list   # same test inventory
grep -rn "allow(dead_code)" crates/zg-engine/src/extraction/   # must be empty
```

Remove F25 (`candidate`/`csharp_facts`/`sql_facts`), F26 (the dead sequential-GC
module `next_gc_target`/`gc_sequential_enabled`/`optimize_one`/`optimize_dirty`,
the four per-collection `optimize()`/`seal(name)`/`needs_optimize` items,
`gc_cursor`, and `optimize_with_backoff`), F31 (move ignored research tests to
`benches/`). Remove their `#![allow(dead_code)]` headers, then confirm the crate
still builds with no `dead_code` suppressions carrying the removed items.
- Verify: `cargo check --all-targets` clean **without** the removed `allow`s;
  full test suite unchanged; `grep -c allow(dead_code)` drops from 33 to ~20.
- Expected: −2,457 production lines, −2,663 test lines, −7 suppressions.
- **Gate**: no behaviour change; test count unchanged except deleted research
  tests named explicitly in the commit message.

### Phase 2 — Telemetry channel split (mechanical, low risk)
- `TimingCollector` → `Timings` (durations) + `Counters` (gauges), serialized as
  two arrays in `IndexResult`. Migrate every `Duration::ZERO` metric site (F12).
- `ExtractionProfile` → one `&mut Metrics` parameter with a no-op default;
  delete the 21 non-profiled/profiled twins (F13).
- `IndexProgress` builder (F28).
- Verify: `IndexResult` JSON is byte-identical for a fixed workspace+model run
  except the new counter array; every existing test that asserts on
  `timings` entries passes.
- **Gate**: schema diff reviewed and accepted; no dropped measurement.

### Phase 3 — Indexing pipeline restructure (the core change)
Target files: `index/{run,pass,budget,sink,embed,prepare}.rs`.
1. Introduce `RunState` holding exactly the seven threaded locals.
2. Introduce `Batch` (files + fragment count + prepared bytes) and `Budget`
   accounting for all five resident terms A–E of F16, not just the two that are
   counted today.
3. Introduce `CommitSink` chosen once from `StoreMode`, replacing all six
   `is_fresh_build`/`is_bulk_ingestion` sites and `commit_file`'s re-entry into
   `commit_bulk_files` (F7, F19, F29). The native row-limit guarantee inside the
   store is untouched (F18).
4. Collapse the 5 push blocks and 4 drain blocks into the fold; keep the
   `running.len() >= task_concurrency` backpressure point explicitly and
   documented, since it is a real bound.

**Acceptance is semantic, not trace-level.** Owner correction accepted: timing,
`operation_id` values and scheduling interleaving may legitimately differ between
two runs of correct code, so requiring a byte-identical `IndexResult` or an
identical micro-batch sequence would gate on something that is not a contract.
The gate is instead:

*Correctness (must be identical)*
- The set of file rows after the run, and each file's
  `Indexed`/`Failed`/`Skipped` classification and reason.
- The set of entity rows and fragment rows per file: identity, ranges, content,
  FTS text — compared as sorted sets, not as a sequence.
- Stored vectors: byte-identical for the same input, same model, same
  quantization, compared per fragment id.
- Fingerprint verification still rejects a missing, stale or mismatched
  canonical fingerprint, and still refuses reuse across models.
- The reuse decision set (which fragments were reused vs embedded) is identical,
  since it depends on per-file row state, not on batching.
- Cancellation before publication never publishes; an interrupted build is
  recoverable; a failed commit leaves the file in the same status it had before.

*Invariants (must hold, values may differ)*
- Every resident-payload term in F16 has an enforced bound and the asserted sum
  holds under a test that drives an oversized file through a full batch.
- No unbounded queue: `running`, `bulk_commits` and the prepared window all have
  named limits reachable in one place.
- Two-pass retry still retries exactly once and does not duplicate rows.

*Performance (evidence, not a gate)*
- Re-measure the Phase 0 receipt on the same host, serial, with load/RSS/swap
  recorded before and after. Report the delta. A regression beyond measurement
  noise is investigated by A/B in the same session; it is not an automatic
  rejection threshold, because this host's workload is not stable enough to
  justify a fixed ±5% cutoff.

*Explicitly not required*
- identical `timings` values, identical `operation_id` numbering, identical batch
  boundaries, identical progress-message sequence, identical wall time.

### Phase 4 — Store mode unification
- `IndexStore::open(mode: StoreMode)` replacing `open` /
  `open_with_maintenance` / `open_for_bulk_ingestion`.
- Narrow `IndexStorage` to four semantic operations; make `allocate_ids`
  distinct from `write` so ID allocation stops invalidating `health.json` (F24).
- Move native-error classification into `storage/zvec.rs`; delete
  `is_iterator_exclusion` string matching (F21).
- Reduce the maintenance field set to a 5-variant state (F9).
- Verify: WAL-recovery, crash and GC tests; `ZVEC_GREP_MAINTENANCE_LEASE=on`
  path still exercised (moved to a test hook, not an env var, in Phase 7).
- **Gate**: no test relying on `*_for_test()` accessors changes semantics.

### Phase 5 — Freshness orchestration (evidence stays separate)
- Introduce the `Freshness` struct of four independent observations and one pure
  `next_action()` (F2). The four observers keep their own fail-closed semantics
  and their own documented question; **do not** collapse them into one enum.
- Replace `clean_scan::eligible`'s 20-condition negative conjunction with a
  positive `CleanScanEligibility` that names why the fast path is (in)applicable.
- Replace `Option<(bool, Option<String>, bool)>` with a named struct.
- Verify: `noop_fast_path` integration test; a **table-driven test over the whole
  `IndexOptions` surface** asserts, for each field set individually, which
  evidence is consulted and which action is chosen. This is the property the
  current deny-list cannot guarantee: today, adding a field silently re-enables
  the fast path.
- **Gate**: the decision function is a pure function over `Freshness` and is
  tested without native storage; no observation is assignable as evidence for a
  question it does not answer (each has a negative case in the table).

### Phase 6 — Daemon job state (transitions first, representation second)
1. Write the job state-transition table: states, legal events, illegal events,
   and the fields that must be consistent in each state. Test it as a table
   before changing any code. Include the reachable-but-illegal pair called out in
   F8 (`state == Succeeded` while `result == None`) and the watch lane's
   queue/supersede/coalesce paths.
2. Only then choose the representation. The audit does **not** prescribe one enum:
   several fields legitimately coexist, and the point is to make the *illegal*
   pair unrepresentable, not to minimise the field count.
3. Move the per-field `IndexOptions` saved-vs-runtime merge rules
   (`merge_options`/`merge_runtime_options`) into a method on `IndexOptions`, so
   adding an option cannot silently miss a merge rule.
4. Move `redact_*` (≈300 lines) to `zg-observability` with its own tests — log
   scrubbing is not scheduler logic and applies to errors from every layer.
- Verify: the daemon's 143 tests, `server_lifecycle`, and the watch-coalescing
  timing tests. Add a property test: for every reachable state, the transition
  function either produces a legal successor or rejects the event.
- **Gate**: the transition table is committed as a document plus a test, and the
  illegal pair is unrepresentable by construction (whatever representation the
  table evidences).

### Phase 7 — Testability and CLI split
- Inject `MaintenancePolicy`/`StoreHooks`; delete 10 test statics, 2 test locks,
  2 env-var modes, 11 `*_for_test` accessors where an injected value works (F30).
- `cli/install.rs` → `AgentIntegration` descriptor + 3 generic operations; move
  raw-mode TUI to `cli/render/interactive.rs` (F5).
- `zg/src/main.rs` → `exec/{context,index,server,config,install}.rs` (F4).
- Verify: full suite run **serially** (the current, measured contract); then
  re-run the parallel experiment from P-2 and report whether the failure rate
  changed. `zg/tests/install.rs`, `pi_install.rs`, `upgrade_installed.rs`
  unchanged; identical `zg install --yes` output on the same host.
- **Gate**: no test depends on a process-global mutable hook; the parallel
  constraint, if it survives, is documented with its measured failure rate
  instead of being asserted away.

### Phase 8 — Execution model and copy elimination (measure first, then change)
- Measure F17: search p99 latency during a concurrent index job (this is the
  claim that must be evidenced, not assumed).
- If measured: route `prepare`/`commit` through a bounded blocking pool sized
  independently of tokio workers, with the permit count matching the commit
  batch policy.
- F10 (`Arc<Vec<FileRecord>>` across `spawn_blocking`, or enumerate inside),
  F11 (`load_search_hits` index-based), F14 (model-reference resolution once per
  file), F15 (`Cow` retention).
- Verify: same suite; Phase 0 receipt re-measured serially on the same host with
  load/RSS/swap recorded; report the delta rather than asserting a fixed
  threshold. The claim being tested is "worker starvation under a concurrent
  index job", so the measurement is search latency during an index run, before
  versus after — not throughput of the index itself.
- **Gate**: measurement receipt before and after, with load/RSS/swap state
  recorded per the workspace benchmark convention.

#### Phase 8 receipt (2026-12-13, from existing runs 5–19; no new benchmark run)

Claim tested: search latency during a concurrent index job; starvation signal is
tokio wake lateness (`runtime_starvation` harness, gate p99 < 250 ms) with query
p50/p99 + empty count as user-visible latency. Entities exact 1,166,508 in every
analyzed run; 20 workers. Sources: `/tmp/zgprof-e2e-run{5..19}/test.log`,
`uptime-before/after.txt`, `sampler.tsv`, `out.jsonl`.

| run | pass wall | queries | query p50 (µs) | query p99 (µs) | empty | wake samples / p50 / p99 / max (µs) | load before→after | sampler peak RSS |
|---|---|---|---|---|---|---|---|---|
| 5–12 (range) | — | 0 recorded | 0 | 0 | 0 | 106k–283k / 1081–1097 / 1272–2613 / 6302–17621 | not extracted per-run | not extracted |
| 13 | — | 14 | 30,001,214 | 30,059,809 | 13 | 125,066 / 1104 / 2364 / 12,093 | not extracted | not extracted |
| 14 | — | 12 | 30,001,565 | 40,213,588 | 11 | 114,823 / 1102 / 2534 / 11,062 | not extracted | not extracted |
| 15 | 404.7 s | 14 | 30,000,906 | 33,407,069 | 13 | 128,307 / 1112 / 3103 / 11,793 | 5.90/10.09/15.91 → 9.42/10.25/13.58 | sampler unusable (stub pid) |
| 16 | 433.9 s | 15 | 30,011,140 | 35,989,154 | 14 | 137,729 / 1107 / 3040 / 12,371 | 3.86/8.13/12.51 → 21.62/13.31/12.80 | 2236 MiB |
| 17 | 381.0 s | 13 | 30,014,411 | 33,495,668 | 12 | 120,464 / 1111 / 3382 / 25,316 | 7.57/21.94/22.43 → 9.94/12.94/17.59 | 2085 MiB |
| 18 | 469.5 s | 16 | 30,014,401 | 40,372,238 | 15 | 148,330 / 1096 / 3450 / 79,338 | 4.16/7.69/9.70 → 13.44/13.49/11.71 | 2340 MiB |
| 19 | 470.1 s | 16 | 30,012,241 | 36,527,025 | 15 | 148,944 / 1096 / 3444 / 21,270 | 5.73/10.31/10.35 → 12.44/12.03/11.03 | 2193 MiB |

Mitigation verified in code at `16f99309`: prepare on `spawn_blocking`, embedding
via `spawn_blocking` + `Handle::block_on`, commit sink `spawn_blocking`
(Dec-12 driver work).

**Verdict: F17 worker starvation is NOT evidenced in any run.** Wake p99 never
exceeds 3.45 ms across runs 5–19 (gate 250 ms; >70× margin), including
pre-mitigation runs 5–12 (p99 ≤ 2.61 ms). Phase 8's blocking-pool change is
therefore not justified by this data (and landed independently on 2026-12-12
anyway). What IS evidenced is a different defect: from run 13 on, co-resident
search queries sit at p50 ≈ 30.0 s (suspiciously exactly the 30 s floor) with
11–15 of 12–16 queries returning 0 hits, while the runtime stays responsive
(wake p99 ≈ 3 ms) — pointing at a wait inside the query path (storage lock
acquisition or freshness probe), **not** scheduling starvation. That needs its
own diagnosis; it is not F17.

**Diagnosis of the 30 s wait (2026-12-13, from run19 profiles):** the wait is
`workspace_search_lock_wait` = 30.005 s in `profile.workspace-search-2.jsonl`
(-vs `workspace_search_lock_hold` 4.96 s in run19's other search). In
`pipelines/indexed_search/service.rs` the context-query path retries
`try_acquire_workspace_read` until `LockWait` hits `lock_timeout_ms` (30 s)
because the indexing pass holds the workspace writer lock for its whole
duration. The runtime stays responsive (wake p99 ≈ 3 ms), confirming this is
lock exclusion by design — consistent-snapshot semantics owned by the
workspace publication FSM (§3.3: keep unchanged), not worker starvation.
Serving stale reads during indexing would be a product semantics change
(RefreshPolicy::Wait exists to force waiting), so no code change is made
here; if stale-during-index reads are ever wanted, that is the decision to
revisit, with the read-session cache as the natural vehicle.

**P3 A/B receipt (2026-12-13):** variant SDK with `enqueue_rollover_build`
disabled (rolled segments build at seal only; release-on-seal contract kept),
one build, e2e run20 vs run19 (builder+capped queue). Both gate PASS, entities
exact 1,166,508. Run20 (no builder; load 15.3→17.0): pass 437.4 s, streaming
327.7 s, commit 353.1 s, prepare 208.0 s, embedding 15.6 s, optimize 94.0 s
(seal builds land here), sampler RSS peak 3,763 MiB. Run19 (builder; load
5.7→12.4): pass 470.1 s, streaming 444.3 s, commit 497.5 s, prepare 288.1 s,
embedding 32.7 s, optimize 6.9 s, RSS peak 2,193 MiB. The no-builder variant is
faster on wall (builder thread otherwise competes for CPU during streaming;
all seal work concentrates in optimize) despite running under higher load,
but RSS peak rises 72% (+1.57 GiB) because rolled segments' source indexers
stay resident until seal. Per P3's own criterion (drop the builder only if
the simple version keeps the RAM ceiling), the decision is **keep builder +
hard cap** (0026 + 0027 queue bound of 8). Variant dist was discarded; shipped
SDK remains 0028 (`ab9c43a4`). Evidence gaps: runs 5–12 recorded 0 completed
queries (cannot distinguish skip-env from first-query-never-returned); no
per-query wait attribution exists; run 15 sampler captured a stub pid; all runs
under heavy co-resident load (loadavg up to ~22), one run per condition — wall
deltas are load-confounded.

---

## 5. Risks and open questions

1. **§0 is no longer a correctness blocker** (4B gates pass), but it is still a
   *baseline* blocker: the tree must be committed before Phase 1 so the refactor
   has a bisectable starting point. The one remaining risk is step 5 — the
   native library has not been rebuilt from the regenerated patch chain.
2. **Phase 3 is the only phase that can silently change performance.** Its gate
   is semantic correctness plus stated invariants (see §Phase 3), with
   performance reported as evidence rather than asserted as a threshold. It must
   not be merged together with anything else.
3. **`IndexResult`/`IndexProgress` cross the daemon and MCP boundary.** Phase 2's
   new counter array must be additive and optional, or MCP parity tests
   (`mcp_parity.rs`) will fail for a reason that has nothing to do with search.
4. **`candidate`/`csharp_facts`/`sql_facts` (Phase 1)** — owner chose **move to
   `benches/`**, not delete. Sequenced after 4B is committed so the move does not
   collide with the in-flight change.
5. **The maintenance-state reduction (Phase 4)** touches the one area where the
   existing comments record a rejected alternative (overlapping M3-B stages were
   rejected for reader latency). The refactor must not re-introduce overlap; the
   rejected experiment is documented and stays rejected.
6. **F17 is a hypothesis.** Phase 8 measures before changing execution strategy.
   If the measurement does not reproduce worker starvation, Phase 8 reduces to
   copy elimination only.
7. **Not audited in depth**: `zg-transport-mcp` (3,754 + 1,260 lines),
   `zvec-rust` (9,639, vendored binding), `zg-llama-native`, and the native
   (`native/`) tree. The plan intentionally leaves them out; if the MCP surface
   is in scope, it should get its own short audit.

## 6. What this plan deliberately does not do

- It does not change the index format, the native ABI, or the manifest schema.
- It does not re-tune the owner-approved micro-batch limits (32 files / 1,024
  native rows) or the maintenance/GC policy.
- It does not re-introduce maintenance stage overlap.
- It does not modify `api::*` serialized shapes beyond one additive optional
  counter array.
- It does not re-run any frozen benchmark corpus or reopen a closed research
  line.

## 7. Decisions resolved and what remains

Resolved by the owner on 2026-12-09:

| # | Question | Answer |
|---|---|---|
| 1 | Finish 4B, park it, or refactor on top? | **Finish 4B first.** Re-verified in §0: correctness gates pass; four bounded steps remain (regen patch 0008, fix the local `LD_LIBRARY_PATH`, settle the parallel close/reopen race, commit) |
| 2 | Delete the dead research tree, or move it? | **Move to `benches/`** |
| 3 | Review Phases 1–3 as one unit or individually? | **Phase by phase**, but do not gate on review — architecture is settled, proceed and report per phase |
| 4 | Is `zg-transport-mcp` in scope? | **Yes** — audited in §2.9 (F33–F37) |
| 5 | Is the Phase 8 latency measurement authorised? | **Yes** |

Still open:

1. **Where does the owner want the Phase 8 latency measurement to run?** A
   specific workspace + model is needed so the before/after receipts are
   comparable. Without that, Phase 8 measures on a synthetic workspace and the
   result is only indicative.
2. **Should `rust/.cargo/config.toml` (local, git-ignored) be fixed or left
   alone?** It forces a stale native library, so anyone building tests on this
   machine silently links the wrong build. This is the root cause of the false
   "4B FAIL" and will keep producing false results.

## 8. How work will be reported

Per owner direction, implementation proceeds without a review gate, but each
phase lands as its own change with:

- the phase's acceptance evidence from §4 (semantic checks, not trace identity);
- the verification commands actually run, with pass/fail counts;
- anything the phase discovered that changes a later phase, recorded in this
  document rather than in chat only.

No phase will be merged together with another, and Phase 3 (the pipeline
restructure) will be isolated, because it is the only phase that can move
performance.

## 9. Closure — 2026-12-13 (owner decision: closed at the 600-line threshold)

Phase 0–8 are complete (see §3.9 receipts). After the phase work, four further
mechanical rounds (2026-12-13) decomposed every remaining large production
file by responsibility cluster and moved large inline test suites to named
`tests.rs` modules, per the owner's agent-readability criterion: a file an
agent must read in multiple passes loses context and invites missed-call-site
errors. Final measured production sizes (tests excluded): **>600 lines: exactly
one file** — `pipelines/indexing/pipeline.rs` (1,017), kept as the
indexing-pass coordinator (plan_pass + RunState + candidate loop; entry,
prepare, planning, service, helpers, commit_sink all extracted in earlier
rounds). Next largest ≤600 (`zvec-rust/src/doc.rs` 600). 68 production files
are above 400 lines in total (67 of them at ≤600), each a single-responsibility module; the reopening
trigger is ~1,200 lines or a second responsibility, not the number alone.

Known deviations carried forward (unchanged): `IndexStorage` keeps two seams
beyond the four-op target (`resolve_file_ids`, `load_reusable_vectors`);
maintenance state is grouped rather than a five-variant enum; production
statics that remain are documented in the Phase 7 inventory; P3 keeps the
builder + capped queue after the A/B receipt; F17 starvation was not proven
(wake p99 within bounds on all runs) and the flat-30 s co-resident query
behaviour is a separate, still-open query-path locking question.

Not refactor (next session): W2/W5/W6 native write-path items, F3 native-path
tests, F6 SIGBUS flake, G4 `.ipc` parity recipe, G5 planning↔pipeline coupling,
direct `commit_sink` tests, `zvec-rust` standalone test link failure
(pre-existing). See `PLAN.md` closure note for the authoritative pending list.
