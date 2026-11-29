# zvec-grep 0.3.0-rc.3 — Linux CPU qualification report

## Verdict

**RC_QUALIFIED** for **Linux x64 GNU CPU, glibc ≥ 2.39**.

- Source/tag: `rust-v0.3.0-rc.3`
- Commit: `6cd4bdeddef4e8490ca390113edfc7250c56979c`
- Independent reviewer: GPT-6.1 Sol High — `RC_QUALIFIED`
- Scope is a partial validation candidate. It is **not approved for publication or promotion**.
- macOS, Windows, Linux ARM64 and CUDA remain unqualified.

## Frozen artifacts

Directory: `release/tarballs/`

| File | SHA-256 |
|---|---|
| `zvec-zvec-grep-0.3.0-rc.3.tgz` | `af46846d9e1fd6cba6ed8e36bd4d5ce7bb23c8f49e99d95699aa33c528d54266` |
| `zvec-zvec-grep-linux-x64-gnu-0.3.0-rc.3.tgz` | `2ec39e50c7779e8ab29d12d8d2ba24d8d5bf1b6b7aff65b1a00cf09256f6e10f` |
| `release.json` | `1b9d56d3782426ac6bbe8c243f947a92491ba7784400d5a99fabd5073b5b33ea` |
| `SHA256SUMS` | `1174092546c37fab23d3044cd416cc1fd4c4a082bccec927838ae98f71f416cc` |

`release.json` records `partial: true`, target `linux-x64-gnu`, and the exact clean commit.

## Evidence

- Rust workspace: **1,504 passed, 0 failed, 29 ignored** (`tests-final3.log`).
- npm/installer: **154 passed, 0 failed, 2 skipped** (`npm-tests-final-glibc4.log`).
- Clippy: `cargo clippy --workspace --all-targets -- -D warnings` passed (`clippy-final2.log`).
- Formatting and clean-tree checks passed.
- Frozen artifact packaging, integrity and installed smoke passed (`artifact-qualification-final3.log`).
- Native ABI: every shipped ELF is x86-64; RUNPATH, required zvec symbols, dependency resolution and absence of legacy Jieba accessors passed (`native-abi.json`).
- Declared and measured glibc baseline: **2.39**. Installer rejects older glibc; tests cover rejection of 2.38.
- Installed Potion FP16 path: fresh indexing, FTS, vector, hybrid, incremental add/delete, MCP search, and indexed vector query after daemon restart passed (`installed-model-smoke.log`, `release/model-smoke-final/`).
- Lifecycle: rc.2 identity/operation, same-prefix upgrade with a running daemon, protocol mismatch refusal, v2 refusal without mutation, v2→v3 rebuild, rc.3 operation, rollback identity/managed-rg operation, uninstall/reinstall passed (`lifecycle-smoke.log`, `upgrade/lifecycle-*`).
- Fault handling: interrupted-recovery guard fails closed without mutation, recovery restores original hashes, corrupt/missing native payload self-repairs, stdout remains clean (`fault-smoke.log`, `fault-*`).
- Embedded provenance matches the clean commit, lockfile, zvec 0.8.0, index format 3 and packaged zvec/ORT hashes (`installed-build-info.json`).

## Reviewer artifacts

- Plan/code review: `sol-plan-review.txt`, `sol-design-review-20261124.txt`, `sol-code-review.txt`
- First final review: `sol-final-review.txt` (`RC_NOT_QUALIFIED`, three blockers)
- Remediation re-review: `sol-remediation-review.txt`
- Final re-review: `sol-final-review2.txt` (`RC_QUALIFIED`)

## Important limitations

- This qualification ran on Arch Linux with glibc 2.44. The package declares and enforces a glibc 2.39 minimum; older hosts are rejected before installation.
- No registry publication, macOS/Windows/ARM64 build, CUDA runtime, signing/notarization, or agent-benefit claim is included.
- The local tag and tarballs are validation artifacts only.
