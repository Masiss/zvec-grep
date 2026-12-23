# Round23 candidate plan — persistent home-lock descriptor

**Status:** one synthetic screening run completed; candidate not accepted. The 100-ms interval is NO-GO. This candidate preserved the 50-ms poll cadence, removed lock-path opens, but exposed a no-create/path-identity gap. Exact implementation patch is preserved under `receipts/round23-persistent-home-lock/`; source is restored.

## Question and basis

Can the cache reaper avoid one `openat`/close of `locks/home` per entry per pass by retaining an **unlocked** descriptor for each cached session, while keeping path-integrity checks and the existing cross-process writer handoff?

Round22's matched synthetic idle windows (8 tiny one-document FTS sessions, ~3 s) counted 456 `openat` + 456 `flock` at 50 ms. A 100-ms interval halved path/lock probe counts but increased the five-sample writer-handoff median from 33.76 to 79.51 ms, so it was rejected. A persistent handle could avoid per-pass open/path traversal without changing the 50-ms detection interval, but the expected savings are bounded (one openat/close pair replaced by a lock/unlock pair), and it adds one resident FD per session. Do not presume this is a win.

## Candidate invariants

- Retain the 50-ms reaper cadence and existing active-lease skip, idle TTL, generation checks, and writer-drain semantics.
- Never retain a shared `locks/home` lock between passes: try shared, then explicitly unlock before returning.
- Validate the storage/locks directories and reject missing/symlinked/replaced `locks/home`; compare the current path's device/inode with the retained descriptor before probing. A changed path retires the cache entry. No stale descriptor may be used as the current workspace lock.
- Preserve native close before the read-cache residency lock is released. The retained, unlocked home descriptor must drop after the native session during retirement.
- No global cache cap or default policy change in this candidate.

## Frozen input and baseline

Dataset/fixture v1 is exactly eight copies of the existing one-document FTS `Fixture::new` in `crates/zg-engine/src/workspace/read_session/tests.rs`, source SHA-256 `7569db9ba3dc1714a2b83f26e5814b2309d0042fae6eeccc51953ff33e460b9a`. Keep fixture text/schema/generation fixed; temp roots under worktree `.tmp/fixtures/round23-persistent-lock/`, removed after each run. Reuse only the Round22 50-ms baseline receipts for counts and writer handoffs; do not rerun the same baseline absent a harness or source mismatch.

## Qualification and decision rule

One candidate build, then one three-second idle probe under the same eight-session fixture with strace and five synthetic external-writer handoffs. Run the focused read-session unit module plus explicit tests for removed/symlinked/replaced home-lock paths and successful writer acquisition after a reaper probe. Record per-process time/RSS, host pressure, and FD count.

Candidate can be considered only if it materially reduces `openat` calls (target at least 80% in the idle window), does not increase the five-sample median writer wait by more than 10 ms versus 33.76 ms baseline, passes all lifecycle/path-identity tests, and leaves no shared lock held. Treat five waits as a screening sample, not p95 evidence. If handle identity cannot be proven without restoring the same open cost, or if measured savings are only noise, reject and retain the simple existing path.

## Resource gate / next action

At the last preflight (2026-12-23 13:39+07), MemAvailable was 3.4 GiB; `qmd embed` was active (~688 MiB RSS), I/O PSI avg60 `some/full` was 0.71/0.56. This is below the task's 6-GiB memory floor and not a suitable compile window. Do not build now. Exact next authorized action after a fresh preflight meets the floor and shared I/O pressure subsides: implement this as a temporary candidate in the clean research worktree, build once, run the paired probe and focused tests, then restore the baseline if the decision rule fails. No canonical data access.

Current main source worktree is clean at branch `research/perf-roi-20261222`, HEAD `d8a65138`.


## Screening outcome (2026-12-23)

Candidate removal of per-pass `.zvec-grep` `openat` was observed (456 baseline vs 0 candidate over ~3 s), while `statx` stayed similar and `flock` doubled (456 to 896) due explicit unlock. Three lock-probe tests and 19 read-session tests passed (2 ignored). The candidate retained eight additional FDs and showed no reliable latency benefit (five waits median 15.26 ms vs 33.76 ms baseline under different host load). Do not accept yet: its handle constructor uses `open_lock_file` (which creates path/directories), unlike the existing non-creating reaper check; an open-time unlink/replacement race could create a different lock inode. Next implementation, only if pursued, must use a no-create open and remove the Unix production dead-code warning. Raw result: `findings/round23-persistent-home-lock.md`.


## Disposition

No-go for default promotion and no planned requalification. The single synthetic run removed lock-path `openat` but showed no coarse CPU-tick reduction and doubled `flock` calls; it also adds one FD per resident session and its constructor has a create-enabled path. Only revisit if representative workload evidence identifies lock-path open overhead as material. The next independent lane is cache-residency scaling (Round24), not a repair of this candidate.
