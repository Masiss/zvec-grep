# RC3 local promotion report

## Status

**PROMOTION_COMPLETE** — independently reviewed by GPT-6.1 Sol High (`sol-final-review3.txt`) for the final plain-`zg` setup and rebuilt project index.

- Qualified commit/tag: `6cd4bdeddef4e8490ca390113edfc7250c56979c` / `rust-v0.3.0-rc.3`
- Maintained branch: `work/zg-recovered`, fast-forwarded from `d9a9b1abad0711a3e77d0ec031ff44b771ea3d01`
- Maintained worktree: `/home/masis/src/zvec-grep-core-20261124`
- Scope: local-only Linux x64 GNU CPU, glibc >=2.39
- No push, publish, upstream sync or RAG experiment integration. The initial promotion preserved the old project index; after explicit owner approval it was rebuilt and the v2 original was retained for rollback.

## Git

- Verified the three promoted commits contain only core FTS/storage health, Clippy remediation, and release packaging/provenance work.
- No new worktree was created. The existing clean core worktree was switched to `work/zg-recovered`.
- Maintained HEAD equals the qualified tag and the worktree is clean.
- Documentation-only follow-up commit: `c200a51e160dd5c1ea8f21b22443bdbb433d23b9` (`docs: record RC3 promotion and daily runtime handoff`). Runtime provenance remains the qualified tag; maintained branch is four commits ahead of the cached remote and is not pushed.
- The dirty research worktree's source files and the evidence worktree were not modified.

## Runtime installation

- Frozen tarball checksums matched `SHA256SUMS` and `frozen-sha256.txt`.
- Installed executable: `/home/masis/.local/bin/zg`, SHA-256 `4eee4e09911258d56caf661758e1725ec80c7df4f18467a7face47468408bb23`.
- Installed zvec runtime: `/home/masis/.local/lib/libzvec_c_api.so`, SHA-256 `5093c7d722304b0efaa7425f206456ca902dc377d5a0ae8056f1c5c010fe763e`.
- Installed ORT: `/home/masis/.local/lib/libonnxruntime.so.1`, SHA-256 `3c8181b339025dd18899916357e74290029722e1d5a5778b4071a733f813420d`.
- `ldd` resolves zvec through `$ORIGIN/../lib`; embedded provenance reports the exact clean commit, zvec 0.8.0, index format 3 and embedded Jieba.
- Legacy daemon PID 5872 was validated, stopped through its matching client, and port 7999 was confirmed free before replacement.

## Daemon and MCP

- RC3 daemon runs on `127.0.0.1:7999`, agent toolset. Plain `zg` defaults to `~/.zvec-grep`, now a symlink to `~/.zvec-grep-dogfood`; the previous runtime home is preserved at `~/.zvec-grep-legacy-backup-20261125`.
- Live process maps resolve `/home/masis/.local/bin/zg` and `/home/masis/.local/lib/libzvec_c_api.so`.
- Codex MCP registration uses the absolute binary and agent toolset only; no wrapper or home override is required.
- MCP stdio initialize, tools/list and `zvec_grep_search` passed.
- Host HTTP MCP initialize, initialized notification, tools/list and tools/call passed against the live daemon (`http-mcp-smoke.json`).
- A fresh Codex session made **6 real `zvec_grep_search` calls** through server `zvec_grep` and returned the correct evidence chain: `storage/fragments/mod.rs`, `storage/store/mod.rs`, `pipelines/indexing/service.rs`, and `api/info.rs`.

## Dogfood index and searches

- New unprotected index only in the maintained worktree; format 3, Potion CPU FP16.
- Bounded indexing: 5,149 tracked files / 279 MiB input; 1,442 indexed files after the handoff docs update; about 149 MiB `.zvec-grep`.
- Preflight: 41 GiB free disk, 5.9 GiB available RAM. Abort bounds: 10 GiB free disk, 4 GiB available RAM, 10 minutes, 2 GiB output.
- CLI FTS, semantic vector and fused hybrid searches passed.
- Daemon-mode indexed query passed and remained identical across daemon restart.

## Project reindex

After explicit owner approval, the primary project index at `/home/masis/src/zvec-grep/.zvec-grep` was rebuilt with plain `zg`.

- Old v2 index preserved at `~/.cache/zvec-grep/rc3-promotion-20261125/protected-index-v2-backup`.
- New v3/Potion CPU index: 3.516 files, about 596 MiB, 100% ready.
- Source-scoped FTS, vector and hybrid acceptance passed.
- Build/cache/large-artifact directories were excluded; this is a source/docs project index, not a full 17 GB filesystem dump.

## Original protected-storage receipt

- Before the approved rebuild, complete `/home/masis/src/zvec-grep/.zvec-grep` was snapshotted: **11,454 files**, SHA-256 manifest `ec63f1eb1d8b980a172a41236457d99621b973f24b1006e8d8591b3f5bd53476`.
- That original tree was moved intact to the rollback backup rather than deleted.
- Legacy `workspaces.json` remained byte-identical to backup.

## Rollback

- Backup contains old binary, native library, Codex config, registry, daemon state, legacy runtime home, Git refs and the original project index v2.
- `rollback-runtime.sh` restores rc2 to the canonical paths, removes the newly introduced ORT library, restores Codex config, restores the legacy home mapping, and restores the preserved project index v2. It does not reset Git refs automatically.
- The backup payload was validated in an isolated `bin/`–`lib/` layout and runs as `0.3.0-rc.2`.

## Daily use

Use plain `zg` from either indexed project root. Prefer semantic/hybrid search for unknown concepts; prefer `rg` or `zg --rg` for known literals, regex, exhaustive search and non-indexed files. Full commands: `DOGFOOD-GUIDE.md`.
