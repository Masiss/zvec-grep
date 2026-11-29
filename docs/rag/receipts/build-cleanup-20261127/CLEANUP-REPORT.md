# Local build cleanup — 2026-11-27

## Authorization and constraints

- Owner requested keeping 2–3 local worktrees and removing old builds.
- Kept exactly two worktrees, satisfying both the request and repository policy:
  - `/home/masis/src/zvec-grep` on `main` at `7a2d1ba`
  - `/home/masis/src/zvec-grep-rust-rag-20261126` on
    `work/recover-rag-evidence-20261126` at `3178c8f`
- No worktree was created or removed.
- No commit, merge, push, deploy or reindex was performed.

## Deleted build artifacts

13 exact directories, approximately 6,145,701,914 bytes of file payload:

- Six historical RAG experiment `build/` trees from 2026-11-26.
- Seven superseded `rag-engine-port-20261127/bundle*` trees.

The pre-deletion manifest records path, byte size, file count, mtime and SHA-256
for every `zg`/shared-library binary:

- `BUILD-CLEANUP-MANIFEST.json`

Deletion results:

- `DELETION-LOG.json`

## Preserved

- Current reusable Cargo target:
  `/home/masis/.cache/zvec-grep/rag-engine-port-20261127/target`
- Qualified baseline bundle used by the active audit:
  `/home/masis/.cache/zvec-grep/rag-engine-port-20261127/bundle-tes-clean`
- Failed-rerank candidate bundle and all qualification receipts.
- Active index-engine build tree.
- All benchmark, source corpus, model cache, index, manifest, report and raw
  receipt directories.
- Audit artifacts and source worktrees.

Baseline binary SHA-256 verified before and after cleanup:
`6572433457d3fc6a8c81060d3ebd1b34de06aee979ba26b8733309801bf0637f`.

## Disk observation

`df` before cleanup reported 14 GiB available; after cleanup it reported 16 GiB.
The manifest's logical deleted payload was larger than the immediate filesystem
free-space delta, so the exact reclaimed filesystem blocks are not claimed.
