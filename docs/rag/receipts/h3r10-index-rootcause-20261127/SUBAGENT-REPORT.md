# SUBAGENT REPORT — H3R10 missing-index root cause

Base HEAD: `3178c8fcba40697054ed564c31a6c1be200dda3c`  
Worktree: `/home/masis/src/zvec-grep-rust-rag-20261126`  
Status: **DONE** — exact two files and causal chain established; no fix or reindex performed.

## Exact findings

The two files absent from the frozen Rust index are:

1. `clap_complete/src/env/mod.rs` — 13,077 bytes, SHA-256 `2f3d1e192ce16f0e9a1c8d0b286e73c71f2584f4ae9da0e329c780b749c93b85`
2. `clap_complete/src/env/shells.rs` — 19,375 bytes, SHA-256 `2f0480004f1db9cb634a67ef8d0236584ef04d57c3566da5164427b1ef0327cb`

Both have zero index file records, zero entities, and zero fragments. The Phase 0 receipt `INDEX-ENUMERATION.json` (SHA-256 `e70dff619055908407a95c05f3d346bb45f0a44c3d82dea23579c7268f0661da`) proved the entity/fragment absence; this run independently re-enumerated the 335-file catalog and tied the omission to discovery.

### Causal chain (proven)

1. Indexing builds discovery roots through `host_root()` → `ScanPolicy::root_spec()` (`pipelines/indexing/pipeline.rs:259,481,2528-2529`), which calls `ScanPolicy::new()`.
2. `ScanPolicy::new()` (`file_selection/policy.rs:49-51`) enables index-only default exclusions. Those add gitignore-style `{name}/` patterns from `DEFAULT_IGNORED_DIRECTORY_NAMES` (`policy.rs:68-72`), which contains `"env"` at line 543. `env/` matches a directory of that name at any depth, including `clap_complete/src/env/`.
3. The frozen manifest has `use_default_ignores: true`, no ignore files, no globs, no size cap, and `included_formats: ["rust"]`. `matches_rules()` consults the built-in patterns at `policy.rs:182,200`; ancestor selection at `policy.rs:110-140` rejects everything under the rejected directory.
4. Read-only diagnostic with the exact saved rules:
   - index policy (`new`): `can_descend(env)=false`, both `includes_file=false`, **335** discovered files;
   - same policy with only `use_default_ignores=false`: **337** discovered files;
   - `for_current_source` (passes `exclude_defaults=false`): `can_descend(env)=true`, both `includes_file=true`, **337** discovered files.
5. Frozen catalog = 335 records/335 paths; its path set exactly equals index-policy discovery. `source_discovered − catalog` = exactly the two H3R10 paths; `catalog − source_discovered` = empty.
6. Therefore the omission is a **discovery-stage built-in exclusion**, not a Git ignore file, not file classification, not a size/parse/extraction fallback, and not an index-writer failure. No file record exists for either path, so later stages were never reached. Scanner skip counters were zero for empty/too-large/unsupported/binary in both modes.

## Validation performed

- Test-only `#[tokio::test] #[ignore]` diagnostic: `cargo test -p zg-engine --lib -- --ignored --exact file_selection::h3r10_index_rootcause::h3r10_diagnose_index_omission`, exit 0, 1 passed / 0 failed / 865 filtered out.
- `IndexStore::open(ReadOnly)` asserted `is_read_only()` and zero writes; `close()` succeeded.
- JSON outputs validated with `python3 -m json.tool`.
- Patch preserved and verified with `git apply --check --reverse`.
- Final `git status --short`: only the two pre-existing untracked plan docs; no staged files, no production diff, no commit.

## Artifacts

All under `/home/masis/.cache/zvec-grep/h3r10-index-rootcause-20261127/`:

- `ROOT-CAUSE.md` — exact file identities and causal chain.
- `EVIDENCE.json` — raw records, hashes, source snippets, ruled-out alternatives (SHA-256 `7aafb6f103cac61b8b72b192d0777fe6932e0eee7ac8d94b882a390acfeef9e2`).
- `DIAGNOSTICS.md` — exact commands, environment, outputs, integrity checks.
- `diagnostic.patch` — test-only diagnostic (SHA-256 `cd922a28cb9fa6f43687f74171bfd728b53a3623a6b7129f91617c6b872fb859`). It is uncommitted and was restored out of the worktree after execution; applying it to the stated HEAD reproduces the diagnostic.
- `raw/H3R10-DIAGNOSTIC.json` — full 335/337 path sets and policy decisions (SHA-256 `9af9db6ccb600e0ed4002364112a4b0b5c80d270b63404511fd1c9c63df4b12f`).
- `raw/test.stdout.log`, `raw/test.stderr.log`, `raw/test-compile-failed.stderr.log` — test receipts.

## Uncertainty

- No historical index-build command log was found; the build invocation was not replayed. Confidence rests on the frozen manifest/catalog, actual corpus, and deterministic code at the stated HEAD.
- The manifest's `sourceRoot.recordedPath` differs from the relocated corpus path; the diagnostic used the actual frozen corpus root, matching its catalog.
- No reindex or retrieval/latency run was performed; no claim is made about quality impact of changing discovery.
- Read-only index access may touch known Proxima read-cache files; schema/manifest/file-ids hashes were recorded after the run.
- No repository source change remains; the diagnostic patch is preserved externally rather than committed.

## Integrity / scope

No production code, corpus, index, model, benchmark, manifest, default, or daemon was modified. No reindex, benchmark, latency measurement, commit, merge, push, deploy, or spawn occurred. One ignored Rust test ran with a pre-existing external Cargo target directory.
