# Freshness Wait probe and scan-policy cost elimination (2026-12-23)

## Finding

The `RefreshPolicy::Wait` query freshness proof is a stat-only walk of the
workspace whose cost is dominated by `ScanPolicy::includes_file`, not storage
or hashing. On canonical `/home/masis/itc/Ricons` (45,139 discovered files,
56,465 source files on disk) a release probe measured:

- First quiet baseline: 306-356 ms (`baseline-probe-release.log`).
- Instrumented baseline under host load: ~480-507 ms, with the wrapped
  `includes_file` accounting for ~240 ms per walk and the canonical digest
  ~24 ms (`baseline-breakdown.log`). Raw find/metadata floor is ~190-200 ms.
- Source cause: per-file policy evaluation ran `GlobMatcher` (even with zero
  glob rules), `Gitignore::matched` for every ancestor ignore rule set (root
  `.gitignore` plus nested files), and the default ignore set (37 directory
  patterns + 23 file patterns) for every file. The selected-directory cache
  and path joins were also repeated for every direct child during a walk.

## Change

- `file_selection/prefilter.rs` (extracted from the oversize policy module):
  conservative literal prefilter for ignore patterns:
  - suffix trie (one reverse walk over the path decides all suffix rules);
  - file-only pattern set omits directory-only rules during file checks;
  - explicit containment checks for leading/trailing `*` patterns;
  - any pattern whose glob shape cannot be reduced conservatively
    (`?`, classes, braces, escaped slash) disables filtering for that set.
  It can only skip a `Gitignore::matched` call when every pattern is
  guaranteed not to match; parity tests compare prefilter negatives against
  `Gitignore::matched` for files and directories.
- `GlobMatcher` tracks an empty rule set and returns `Match::None` immediately.
- `PathPolicy` gains `includes_file_in_directory(directory, file)` with a
  default delegating to `includes_file`; the native scanner calls it for
  ordinary direct children of an already-selected scan directory. `ScanPolicy`
  reuses that parent decision (links and non-child callers retain the full
  check), skipping ancestor selection/cache work per file.

## Verification and evidence

- `cargo test -p zg-engine --lib --offline file_selection -- --test-threads=1`:
  23 passed (including 2 new prefilter parity tests).
- `cargo test -p zg-host-native --lib --offline -- --test-threads=1`: 30 passed.
- `cargo test -p zg-engine --lib --offline -- --test-threads=1`: 909 passed,
  0 failed, 33 ignored.
- `cargo clippy -p zg-engine -p zg-host-native --all-targets`: workspace
  pre-existing pedantic warnings remain; changed code added no new warning
  after removing one duplicate match arm.
- Release instrumented surface under host load (`optimized-breakdown.log`):
  wrapped `includes_file` fell from ~240 ms to ~102 ms per 52,725 calls
  (2.2-2.4x); full probe 480-507 ms -> 395-408 ms (~17-20%). Host load was
  ~4.5-5.5 and timings are directional, not a quiet-host qualification.
- Result digest remained `Unchanged`; no canonical index or source write was
  performed. The later module extraction and escaped-slash safety guard are
  semantics-preserving cleanup on top of the measured candidate.

## Cost still present / limits

- Filesystem metadata walk floor remains ~0.19-0.20 s for 56k files on this
  host; further freshness gain requires avoiding or parallelizing OS stat work
  or a watcher-backed proof, not ignore-rule matching.
- CLI direct mode uses `RefreshPolicy::Off`; daemon uses `Background`; Wait
  freshness is paid by explicit Wait and the engine API default. No query
  pipeline/storage/native change is claimed.
- Canonical E2E query qualification remains blocked by the <3 GiB MemAvailable
  gate; indexing discovery shares the scanner hook/policy and should benefit,
  but no indexing end-to-end benchmark was run.
