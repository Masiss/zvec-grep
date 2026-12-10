# Refactor checkpoint — night of 2026-12-09

Branch: `main` (no experiment worktree created; one writer, one worktree).
HEAD: `2e0b4da1`. Working tree clean.
Everything below is committed and was verified with focused tests only, per the
owner's instruction; the full suite and performance assessment remain deferred
to the end of the refactor.

## 1. Native artifact (unblocks every Rust-side gate)

Build path: `ubuntu:20.04` container, host UID/GID, no sudo, no root-owned files.

- Image `zvec-grep-sdk:20.04` (905 MB) materialises the toolchain that
  `native/ci-sdk.sh` installs, plus `libssl-dev` and `pkg-config` — `src/core`
  does `find_package(OpenSSL REQUIRED COMPONENTS Crypto)`, which a clean
  container does not have. Dockerfile lives at
  `~/.cache/zvec-grep/4b-sdk-image/Dockerfile` (outside the repo; the build
  system was not modified).
- Container networking: `--network host`. The default bridge cannot reach
  `archive.apache.org` over IPv4, which broke Arrow's bundled thrift download.
- Crypto: `-DOPENSSL_USE_STATIC_LIBS=ON` plus explicit
  `-DOPENSSL_CRYPTO_LIBRARY=…/libcrypto.a` and `-DOPENSSL_SSL_LIBRARY=…/libssl.a`.
  The flag alone is ignored because `FindOpenSSL` caches the `.so` path. Only
  `SHA256@OPENSSL_1_1_0` is used (`src/core/interface/index.cc`), so static
  linking removes a whole runtime dependency instead of embedding it.
  **A release pipeline that builds without these flags will produce an artifact
  that requires `libcrypto.so.1.1` and will not load on Ubuntu 22.04+.**
- Artifact: `dist/native/linux-x86_64/libzvec_c_api.so`,
  sha256 `e3240ae4c671c0badbe455b068caffc919ccce80312ed92e6f38bea614035cd2`,
  38,443,296 bytes. GLIBC max requirement **2.30** (target 2.31), no
  `libcrypto`/`libssl` NEEDED entries, all five required symbols present,
  `native/verify.sh` passes, zero root-owned files.
- Prebuild precondition that cost three failed runs: `native/build.sh` applies
  the patch series on top of `git checkout -f <pin>` but never cleans untracked
  files, so a rerun over a tree that already had `integrity_verify.cc` fails.
  Reset with `git clean -fdx -e build-native` inside the disposable clone.

## 2. Commits

| Commit | Scope |
|---|---|
| `20de9603` | 4B baseline: canonical row fingerprints, fresh-build WAL, index resource profile, regenerated patch 0008 (30 files), path-patched `zvec-rust` for `set_enable_wal` |
| `6f167366` | Test fixtures follow `INDEX_FORMAT_VERSION` instead of pinning 3; stale sidecar test rewritten |
| `958dfa4d` | Phase 1 — RAG candidate harness moved to `extraction::tests::rag_candidate` (test-only) |
| `16c5270e` | Phase 2 (F12) — `Metrics` with `timings` + `counters`; 14 gauge sites moved off `Duration::ZERO` |
| `e3205289` | Phase 2 (F13) — one extraction entry point with `&mut ExtractionProfile`; nine `_profiled` twins removed |
| `2e6e7983` | Phase 2 (F28) — `IndexProgress` builder |
| `2e0b4da1` | Phase 3 (F16) — `budget::Budget` owns all five resident terms; queue gains a byte bound |
| `482fdc8b` | Phase 3 (F7/F19) — `CommitSink` decides the write path once; two duplicated loops collapse |
| `f3d56641` | Phase 4 (F21/F24) — native contention classified at the boundary; allocation-only writes keep the trust record |
| `595f4d32` | Phase 4 — `StoreMode` + one constructor per mode |
| `072b9624` | Phase 3 (F6) — one `flush_current_batch` for five decision points |
| `1d035477` | Phase 5 (F2, part) — `CleanScanPlan` replaces the anonymous tuple |
| `47d2f22e` | Phase 3 done (F6/F7/F19 + RunState) — one owner for the pass; `apply_embedding_outcome` and `flush_current_batch` deleted |

## 3. What F16 changed, precisely

Before: `bulk_commits` was bounded by 32 files and 1,024 native rows, never by
bytes, while each queued commit could hold up to 256 MiB. Worst case ≈ 8 GiB
resident, outside every declared limit.

Now: `QUEUED_COMMIT_BYTES = 256 MiB`, flushed before a commit that would cross
it, so the stated invariant is
`accounted_resident ≤ 512 MiB + 256 MiB + 256 MiB = 1 GiB`,
independent of individual file sizes. `PendingFileCommit` is measured once when
queued. Two counters (`index_budget_resident_bytes`,
`index_budget_ceiling_bytes`) report the budget a run actually used.

## 4. Remaining

1. **Phase 5 rest (F2)** — designed, not started. The shape is:
   `Freshness { manifest: ManifestEvidence, source: SourceEvidence, storage:
   StorageEvidence, pending: PendingWork }` with
   `fn next_action(&self, request: &IndexRequest) -> Action` where
   `Action = Skip { reason } | VerifyStorageThenPass | Pass`. Each of the four
   observers keeps its own fail-closed call and its own documented question;
   only the decision centralises, and because it is pure it can be table-tested
   without native storage. Also in scope: replace `clean_scan::eligible`'s
   20-term negative conjunction with a named predicate on `IndexOptions`, and
   keep `CleanScanPlan` (already landed) as the source evidence it feeds.
   Blast radius: the ~160-line prologue of `run_index` in
   `pipelines/indexing/service.rs`, which decides whether an index runs at all —
   so it needs its own session, not the tail of this one.
3. **Phase 6** — daemon job state transitions (table first, representation
   second, as the plan requires).
4. **Phase 7** — `zg/src/main.rs` split (2,085 lines) and the `cli/install.rs`
   agent matrix (10 agents × 5 near-identical functions). Both are large,
   mechanical and security-sensitive (they rewrite user config files).
5. **Phase 8** — execution model; needs the deferred performance measurement
   first, so it stays after the owner re-authorises benchmarking.
3. Deferred by owner instruction: full test suite, performance assessment,
   parallel-locking investigation, Ricons.

## 5. Environment notes for the next session

- `cargo test` needs no manual env: `.cargo/config.toml` (local, git-ignored)
  pins `ZVEC_LIB_DIR`, `LD_LIBRARY_PATH` and the rpath to
  `dist/native/linux-x86_64`. The previous failure mode was a stale
  `libzvec_c_api.so` inside the cargo target dir shadowing that rpath; all such
  copies were deleted.
- Run `zg` integration tests with the observability variables unset
  (`ZVEC_PI_OBSERVABILITY`, `ZVEC_GREP_OBSERVABILITY_*`), otherwise the spawned
  `zg` child exits with `ZG.OBSERVABILITY.CONFIG`.
- Serial (`--test-threads=1`) is the green contract; parallel runs are 814/1 with
  a different test each time (native `Can't lock read-write collection`).
  Documented as P-2; not investigated, by owner instruction.
