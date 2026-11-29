# H3R10 index fix — verification report

Date: 2026-11-27  
Status: **fix applied in external corpus v2 and verified**; frozen v3/v1 and
production defaults unchanged.

## Root cause

`ScanPolicy::new()` applies index-only default exclusions. The built-in
directory list contains `env`, producing a gitignore-style `env/` pattern that
matches at any depth. The frozen manifest had `use_default_ignores: true`, so
`clap_complete/src/env/` was rejected during discovery before extraction.

Result: 335 indexed files instead of 337; the two omitted files were:

- `clap_complete/src/env/mod.rs`
- `clap_complete/src/env/shells.rs`

Root-cause receipts:
`~/.cache/zvec-grep/h3r10-index-rootcause-20261127/`.

## Scoped fix

No production default or engine code was changed. A new corpus copy was created:

```text
/home/masis/.cache/zvec-grep/h3r10-index-fix-20261127/corpus-v2
```

Reindex used corpus-scoped `--no-ignore=true -t rust`. The v2 manifest has
`use_default_ignores: false`; model and index format remain unchanged.

- Source files copied: 337 Rust files; both target hashes match frozen v1.
- Index build: 337/337 scanned, 337 added, 0 failed, 4,881 entities.
- Build wall 7.79s; user 9.83s; system 0.82s; max RSS 539,516 KiB.
- Manifest SHA-256:
  `2e288c8c5e414fbe5f2adac06d47ba7bbb017b123a0fd27329403dd18212e15a`
- Status: 337/337 files.
- Exact probe retrieves `try_complete`, `try_complete_`, and
  `CompleteEnv` from `clap_complete/src/env/mod.rs`.

Two rejected reindex attempts are preserved:

- `invalid-index-1/`: file-only whitelist indexed 0 files.
- `invalid-index-2/`: file+directory whitelist indexed only 2 files.

## Benchmark v3.1

A versioned erratum was created:

- `benchmark-v3.1.json`
- `benchmark-root-v3.1/benchmark.json`
- SHA-256:
  `d4c7362b0e0d852d2c56ba2b61a3b478e542b07c9682c5a369b385ac69e19ae2`

Only the Rust corpus root/manifest identity changed. Cases, gold, assertions,
model, caps and C# corpus are unchanged. Frozen v3 was not edited.

## Quality verification

Baseline binary: qualified TES bundle from `3178c8f`.

| Metric | v3 TES | v3.1 TES |
|---|---:|---:|
| H3R10 semantic assertions | 0/7 | **1/7** |
| H3R10 precision | .000000 | **.030270** |
| Rust semantic assertions | 54/70 | **55/70** |
| Rust macro precision | .019120 | **.021026** |
| Rust semantic-complete | 11/16 | 11/16 |
| C# all metrics | baseline | unchanged |

Only H3R10 changed among Rust cases. It is still incomplete; no tuning was done
after the result.

Operational note: the v3.1 Proxima read cache changed during scoring, matching
known read behavior. No source, model or workspace-manifest payload changed.

## Sufficiency verification

External artifact root:
`~/.cache/zvec-grep/rag-evidence-sufficiency-check-20261127/`

- 64 frozen packs (C0 + TES).
- Oracle signals using structured assertion literals/gold spans: AUC 1.0.
- Gold-blind question-term/anchor signals: AUC .623/.669.
- Conclusion: structured benchmarks can validate packs post hoc, but current
  deployable signals are not adequate as a sufficiency verifier.

## Repository state

RAG worktree source remains clean at `3178c8f` except two untracked plan docs.
No code fix, production default, model, daemon, benchmark v1, main branch,
commit, merge, push or deploy was changed.

## Artifacts

- `INDEX-FIX-PLAN.md`, `PREFLIGHT-v3.1.json`, `BENCHMARK-V3.1.sha256`
- `index-build.log`, `index-build.time`, `h3r10-probe.txt`
- `v31-quality/{RESULTS.json}`, `v31-run.log`, host/time receipts
- `VALIDATION.json`, invalid reindex receipts
