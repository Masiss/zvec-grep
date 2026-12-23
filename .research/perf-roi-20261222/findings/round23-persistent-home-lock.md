# Round23 — persistent home-lock descriptor screening result

## Status

**PARTIAL / not accepted for production or default.** The temporary implementation was built and screened, tests passed, then all source changes were restored. Exact patch and raw receipts remain in `receipts/round23-persistent-home-lock/`; no source code was committed.

## One-run synthetic comparison

The same eight tiny one-document FTS fixtures and 50-ms cadence were used as Round22; baseline counts/handoffs are reused from the existing Round22 50-ms receipt. No canonical data was opened.

| Metric | Round22 50-ms baseline | Round23 persistent-handle candidate |
|---|---:|---:|
| Window | 3.007455 s | 3.008494 s |
| `statx` under `.zvec-grep/` | 912 | 896 |
| `openat` targeting `.zvec-grep/` | 456 | 0 |
| `flock` | 456 | 896 |
| Active FDs | 108 | 116 |
| Active-to-closed PSS difference | 430,536 KiB | 415,896 KiB |
| 5 writer waits, median | 33.76 ms | 15.26 ms |

The implementation removed repeated lock-path `openat` calls while keeping the 50-ms cadence, but doubled `flock` calls because each successful shared probe now explicitly unlocks a retained descriptor. `statx` counts were essentially unchanged. The trace did not include `close`, so it does not directly establish total syscall savings. Process CPU ticks increased by 7 in both the baseline and candidate 3-s windows; this coarse counter showed no CPU reduction. Active FDs rose by eight (one per resident synthetic session); PSS deltas were noisy and show no material change.

Candidate writer waits were 27.45, 15.26, 11.53, 18.93 and 9.17 ms; baseline waits were 3.72, 39.09, 20.01, 33.76 and 35.71 ms. The candidate's single five-sample median was lower, but the runs occurred under different host load and are too small for a latency-improvement claim.

Verification: three new lock-probe tests passed (explicit unlock, busy writer detection/recovery, and replaced/symlinked path rejection); the read-session module passed 19 tests / 2 ignored; the synthetic probe passed. The bounded release test build completed in 2m34s after correcting an initial cfg compilation error. It emitted one `dead_code` warning for the old path-open helper, which is only used by tests on Unix and by the non-Unix fallback; if the candidate is ever resumed, gate that helper with `#[cfg(any(test, not(unix)))]` and rebuild.

## Why not accepted

The candidate's `WorkspaceLockProbe::open` currently calls `open_lock_file`, which uses `create_dir_all` and `create(true)`. That differs from the existing non-creating reaper probe: if `locks/home` disappeared in the race before handle creation, this could create a new lock inode and violate the “all processes lock the same path” invariant. The replacement/symlink tests cover changes after opening but do not cover this open-time gap. A no-create open helper plus path/identity checks is required before this candidate can be considered safe.

Even aside from that correctness gap, evidence only proves the path opens disappeared; with doubled `flock` and unchanged `statx`, no material end-to-end or CPU improvement was measured. Keep the existing implementation. Do not rerun the same candidate. Any future version must use a no-create open, remove the production warning, and pass the plan's identity/writer checks before one further screening run.

## Cleanup and resources

All three temporary Rust source/test files were restored byte-for-byte to HEAD; hashes are in `receipts/round23-persistent-home-lock/baseline-source.sha256`. Temporary fixture roots were removed. The existing `.tmp/build/cargo-target` and SDK remain because they are active verification artifacts. At the post-probe preflight MemAvailable had fallen to 3.58 GiB with `qmd embed` and another Cargo test active, so no further build was started.

## Lane disposition

Treat this as a no-go for the default implementation, not a pending optimization: the observed change is limited to openat removal, with no coarse CPU reduction, more `flock` calls and +1 FD per cached session. Do not spend another build on a no-create refinement unless a representative workload first shows lock-path opens are a material cost.
