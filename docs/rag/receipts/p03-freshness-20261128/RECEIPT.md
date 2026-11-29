# P0-3 — transport conflated index activity with source drift

Date: 2026-11-29 (worktree `/home/masis/src/zvec-grep-rust-rag-20261126`, branch
`work/recover-rag-evidence-20261126`, base HEAD `8990446` at run time).
Binary built for these runs: debug `zg` from that worktree, copied to `/tmp/zg-p03`
(see "Binaries"). No index, model, manifest, default-flag or config was written.

## 1. Defect and fix

The transport printed `status: possibly_stale` whenever a background indexing job
existed, even when every delivered item was `Fresh`
(`rust/crates/zg-cli/src/render.rs::write_context_status`), and the MCP formatter
derived its `freshness:` header from that same buffer
(`rust/crates/zg-transport-mcp/src/search_format.rs::format_search_result`).

Change (only the *trigger* moves; line names and shapes are unchanged):

| signal | evidence used | rendered as |
|---|---|---|
| source drift | `items[].status == PossiblyStale`, or `diagnostics.delivery.stale > 0`, or legacy engine marker `result.freshness == "possibly_stale"` | `status: possibly_stale` (CLI, and MCP `freshness: possibly_stale`) |
| index activity | `result.indexing` (`state`, optional `completed/total`), falling back to `result.background_refresh` for older payloads | `results: served_from_current_index` + `background_refresh: <state> [(c/total)]` (CLI); same lines below the MCP `freshness:` header |

Emitted shapes (identical to before the change, only the stale trigger differs):

```
(nothing)                                            neither drift nor activity
status: possibly_stale                               drift only
results: served_from_current_index                   activity only  <- was: status + results + background_refresh
background_refresh: running
status: possibly_stale                               drift + activity
results: served_from_current_index
background_refresh: running
```

Terminal (`stderr` is a TTY) keeps `Warning: Index may be out of date` +
`  Results use the current index` and `  Refresh: <state> · c/total files`; the
warning is now gated on drift and the `Refresh:` line on activity.

Field choice (no engine field added): drift is computed from `items[].status` and
`diagnostics.delivery.stale` (the engine's `DeliveryVerification`, populated by
`verify_delivered_ranges`); activity from `result.indexing` / `result.background_refresh`.
`result.freshness` stays honoured only as the engine-level marker for payloads produced
before per-item verification existed — criterion (c), "delivery absent behaves as today".
The current engine leaves `freshness` unset, so real payloads never rely on it.

Files changed (only these):
- `rust/crates/zg-cli/src/render.rs` — `delivered_source_is_stale` (new public predicate),
  `indexing_activity` (new), `write_context_status`, `write_context_status_with_options`, tests.
- `rust/crates/zg-cli/src/lib.rs` — export `delivered_source_is_stale`.
- `rust/crates/zg-transport-mcp/src/search_format.rs` — freshness from the drift predicate.
- `rust/crates/zg-transport-mcp/src/search_format/tests.rs` — branch tests + CLI-parity helper.

No `rust/compat/*` fixture was modified (none needed to be): see §5.

## 2. Binaries

- after: `/tmp/zg-p03` = `target/debug/zg` built with the shared target dir from the
  worktree, sha256
  `dfd1c88d142be3fc5021e83a4baa8381349faefa65ded742d9903db394f65982`. All "after" lines
  in §3 were produced by this source revision (captured in `/tmp/v2-*.err`, after the final
  comment/`drifted`-rename edits; item lists identical to the earlier run in `/tmp/final-*.err`).
- before: `/tmp/zg-l2-base` — release `zg` copy made at 2026-11-28 23:43:46, i.e. before
  any edit of this task, sha256
  `266426e18f379bf51575befcabe6fd0d29cbe527580abbb6a4bc1917b5726871`; needs
  `LD_LIBRARY_PATH=<target>/release` at run time.
  (The shared `target/release/zg` was rebuilt at 23:58 and already contains an
  intermediate version of this change, so it is *not* usable as "before".)

Both binaries were run against the same working copies in the same order; stdout item lists
(`#N path:range`) are identical for every pair, so each diff is the diagnostics only.

Run environment for both binaries:
`env -u ZVEC_PI_OBSERVABILITY ORT_DYLIB_PATH=/home/masis/.local/lib/libonnxruntime.so.1 ZVEC_GREP_OBSERVABILITY=1`
(+ `LD_LIBRARY_PATH=.../target/release` for the before binary). `--mode direct` makes
`refresh = Off`, so the run only inspects the index — it never writes to it.

## 3. Before/after on real corpora

Query A (Rust corpus, `~/.cache/zvec-grep/h3r10-index-fix-20261127/corpus-v2`):
`In clap_complete, how does an environment completion request distinguish registration from completion and dispatch to the shell writer?`

Query B (C# corpus, `~/.cache/zvec-grep/rag-phase5-heldout-eval-20261127/work/csharp-corpus`):
`where is employee working day computed`

### 3.1 No indexing job (both corpora, index current)

```
cd ~/.cache/zvec-grep/h3r10-index-fix-20261127/corpus-v2
  env -u ZVEC_PI_OBSERVABILITY ORT_DYLIB_PATH=/home/masis/.local/lib/libonnxruntime.so.1 \
      ZVEC_GREP_OBSERVABILITY=1 LD_LIBRARY_PATH=<target>/release \
      /tmp/zg-l2-base --mode direct "<query A>"        # before -> stderr empty
  env -u ZVEC_PI_OBSERVABILITY ORT_DYLIB_PATH=/home/masis/.local/lib/libonnxruntime.so.1 \
      ZVEC_GREP_OBSERVABILITY=1 /tmp/zg-p03 --mode direct "<query A>"   # after -> stderr empty
cd ~/.cache/zvec-grep/rag-phase5-heldout-eval-20261127/work/csharp-corpus
  (same two commands, "<query B>")
```

stderr, before = after = empty (no drift, no activity → nothing printed).

### 3.2 With indexing activity, delivered items fresh

Activity was produced without touching any existing index: the corpora (including their
`.zvec-grep` index) were copied to `/home/masis/.cache/zvec-grep/p03-freshness-20261128/`
and one comment line was appended to a file that is **not** among the delivered items
(`clap_builder/src/builder/os_str.rs` in the Rust copy,
`DBContexts/HRIS/DBContext.Core/Entities/Employee/CbLeadership.cs` in the C# copy), so the
inspection reports `files_modified > 0` while every delivered item still matches its source.

```
cd ~/.cache/zvec-grep/p03-freshness-20261128/rust-activity      # copy of corpus-v2
  ... /tmp/zg-l2-base --mode direct "<query A>"   # stderr:
      status: possibly_stale
      results: served_from_current_index
      background_refresh: idle (336/337)
  ... /tmp/zg-p03 --mode direct "<query A>"       # stderr:
      results: served_from_current_index
      background_refresh: idle (336/337)

cd ~/.cache/zvec-grep/p03-freshness-20261128/cs-activity        # copy of csharp-corpus
  ... /tmp/zg-l2-base --mode direct "<query B>"   # stderr:
      status: possibly_stale
      results: served_from_current_index
      background_refresh: idle (821/822)
  ... /tmp/zg-p03 --mode direct "<query B>"       # stderr:
      results: served_from_current_index
      background_refresh: idle (821/822)
```

(`...` = the `env -u ZVEC_PI_OBSERVABILITY ORT_DYLIB_PATH=... ZVEC_GREP_OBSERVABILITY=1
LD_LIBRARY_PATH=<target>/release` prefix from §3.1; the before binary needs both variables.)

stdout (delivered items) is byte-identical between the two binaries in all four pairs
(checked with `diff` on the `#N path:range` lines): the fix changes only the diagnostics,
not retrieval. A scan counts 336/337 and 821/822 unchanged files; no item is stale, so the
after binary reports no source drift, while the before binary claimed `possibly_stale`
purely because a job was observable.

### 3.3 One delivered item actually stale

Same C# copy, plus a comment line appended to `Webs/HRM/Controllers/CB/TimekeepingController.cs`
(a delivered file, ranks #1 and #7):

```
cd ~/.cache/zvec-grep/p03-freshness-20261128/cs-stale-item
  /tmp/zg-p03 --mode direct "<query B>"        # stderr:
      status: possibly_stale
      results: served_from_current_index
      background_refresh: idle (820/822)
```

before and after agree here (the old behaviour was already correct for genuine drift);
the body also carries the per-item `status: possibly_stale` lines that produce this
verdict (`grep -c` = 2).

### 3.4 `delivery` absent (older payload)

Not reachable through the current binary: the engine always attaches
`diagnostics.delivery` for indexed results. Covered by unit tests instead
(`absent_delivery_falls_back_to_the_legacy_drift_signal` in both crates), which assert the
pre-change text for a payload whose `freshness` marker alone says `possibly_stale`.

## 4. Tests

All through `flock <shared lock>` + `CARGO_TARGET_DIR=.../rag-arch-20261128/target`,
`ORT_DYLIB_PATH`, `TMPDIR=/tmp/zg-test-run`, `HOME=/tmp/zg-test-run/home`.

```
cargo test -p zg-cli                # 183 lib + 6 search_presentation + 0 windows_terminal
cargo test -p zg-transport-mcp      # 63 lib (+ 0 doc tests); crate has no integration target
cargo fmt -p zg-cli -p zg-transport-mcp -- --check   # clean
cargo clippy -p zg-cli -p zg-transport-mcp --all-targets  # no warning in the changed files
```

Re-ran all four commands after the last source edit (local `stale`→`drifted` rename,
clippy `similar_names`); counts unchanged.

New/updated tests (one per branch, in both crates):
- `index_activity_is_reported_without_claiming_stale_sources` (a: fresh items + running job)
- `stale_delivered_item_reports_possibly_stale` (b: item status / `delivery.stale`)
- `absent_delivery_falls_back_to_the_legacy_drift_signal` (c: payload without `delivery`)
- `context_status_reports_index_progress_independently_of_results` (states, `off`→`idle`,
  `background_refresh` fallback, Rg sources stay silent)
- `terminal_status_separates_drift_from_index_activity` (TTY wording + redirected parity)

## 5. Compat fixtures

`rust/compat/mcp/search-presentation.json` and `rust/compat/cli-search-presentation.json`
were **not** modified. The two fixture cases that carry a job (`groups-outline-and-matched-window`,
`empty-stale-index`, plus `query-groups-with-empty-group` in the CLI fixture) also carry
`freshness: "possibly_stale"` in their payloads, which the legacy-marker rule still honours,
so their captured `expected_*` text (status + results + `background_refresh`) is reproduced
exactly. The MCP test helper `cli_output` derives the header from the same predicate as the
formatter, and `search_format/tests.rs` / `zg-cli/tests/search_presentation.rs` pass unchanged.

## 6. Out-of-scope breakage found (needs owner action)

`rust/crates/zg/tests/` encodes the old conflated text and is outside this task's edit scope:

1. `rust/crates/zg/tests/implicit_index.rs:659`
   (`indexed_cli_queries_do_not_wait_for_incremental_writer`) expects
   `status: possibly_stale\nresults: served_from_current_index\nbackground_refresh: running`
   while a job is gated and the delivered item is fresh. Actual now:
   `results: served_from_current_index\nbackground_refresh: running\n` → FAILED (run below).
2. `rust/crates/zg/tests/implicit_index.rs:712`
   (`direct_search_warns_about_unmatched_index_drift_on_stderr`) searches with
   `--refresh off` after adding an unindexed file; the result is `No matches.` (zero delivered
   items), so under the approved rule ("only when a delivered item is actually
   unverified/stale") no item is stale. Actual now:
   `results: served_from_current_index\nbackground_refresh: idle (0/1)\n` → FAILED.
   This one is a semantic call: source/index divergence that hid no result now reports
   activity only. If the owner wants "index missing a file" to keep raising a stale status,
   that needs an explicit delivery-independent signal (engine or transport decision).

Reproduction (run twice, incl. after the final edits; same two failures):

```
cargo test -p zg --test implicit_index -- --test-threads=1 \
  indexed_cli_queries_do_not_wait_for_incremental_writer \
  direct_search_warns_about_unmatched_index_drift_on_stderr
# test result: FAILED. 0 passed; 2 failed
#  implicit_index.rs:679  "... --mode server --refresh off omitted the running index status:
#                          results: served_from_current_index\nbackground_refresh: running\n"
#  implicit_index.rs:712  "results: served_from_current_index\nbackground_refresh: idle (0/1)"
```

`rust/crates/zg/tests/server_lifecycle.rs` was reviewed, not run (out of scope): its tolerant
branch (≈line 950) accepts both outcomes, and the drift assertions (≈1188-1198) search a file
whose bytes were modified on disk after indexing, so the delivered item should still be
`PossiblyStale` and the lines it asserts still produced — unverified by execution.

`benchmarks/zg-retrieval/engines/zg/parse.mjs` still parses the output: it accepts
`freshness: <x>` followed by `results: served_from_current_index` + `background_refresh: ...`
without requiring a `status:` line (parse.mjs:176-190).

## 7. Artifacts and cleanup

- `/home/masis/.cache/zvec-grep/p03-freshness-20261128/`
  - `RECEIPT.md` (this file)
  - `rust-activity/`, `cs-activity/`, `cs-stale-item/` — corpus+index copies used only to
    provoke index activity/staleness without writing to the real indexes (~215 MB total).
    They can be deleted once this receipt is accepted; the originals were never modified.
- Raw runs: `/tmp/v2-*.{txt,err}` (final binary), `/tmp/final-*.{txt,err}` (same source
  revision), `/tmp/base-*.{txt,err}` (pre-change binary).
- `/tmp/zg-p03` is the after binary; `/tmp/zg-l2-base` the before binary.

## 8. Not verified

- MCP end-to-end binary output for the activity case: covered only by `search_format` unit
  tests (no daemon/server run in this task).
- Branch (c) through a real binary (see §3.4).
- `cargo test -p zg` as a whole: only the two affected integration tests were run, because
  the rest of that suite builds indexes/daemons and is outside the assigned verification.
- `server_lifecycle` MCP runtime tests were not executed (see §6).
