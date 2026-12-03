# Local main vs current upstream benchmark — 2026-12-03

## Revisions

| Arm | Revision | CLI |
|---|---|---|
| Local `main` | `b58103a737322054d1f7c0d89b09fab231d5cb5b` | `0.3.0-rc.3` |
| Current `upstream/main` | `ebe0f56f7c6bc2896b67f62236776fa9e1407371` | `0.3.1` |

The upstream SHA was verified with `git ls-remote` before the final runs. An
initial three-run pilot used the stale local upstream ref `583856ad`; it was
moved to `preliminary-583856/` and is excluded from all tables below.

## Index cost

Three-run medians from fresh workspaces. Wall and CPU are whole `zg` process
measurements; peak RSS is the process high-water mark. Index size is the
`.zvec-grep` directory after the one-file update.

| Corpus | Arm | Files / source bytes | Cold wall | CPU (user + sys) | Peak RSS | Index size | Entity units |
|---|---|---:|---:|---:|---:|---:|---:|
| Rust `.rs` | `main` | 300 / 5,437,193 | 14.51 s | 19.15 s | 628 MiB | 58.93 MB | 7,106 |
| Rust `.rs` | upstream | 300 / 5,437,193 | 11.32 s | 16.45 s | 475 MiB | 52.10 MB | 7,160 |
| C# `.cs` | `main` | 391 / 1,964,194 | 9.77 s | 11.38 s | 520 MiB | 36.99 MB | 6,442 |
| C# `.cs` | upstream | 391 / 1,964,194 | 2.54 s | 3.41 s | 321 MiB | 15.09 MB | 1,380 |

| Corpus | Arm | No-op CLI wall | One-file update CLI wall | Query process p50 (15 calls) |
|---|---|---:|---:|---:|
| Rust | `main` | 0.54 s | 2.92 s | 0.77 s |
| Rust | upstream | 0.26 s | 2.00 s | 0.26 s |
| C# | `main` | 0.52 s | 2.34 s | 0.80 s |
| C# | upstream | 0.28 s | 1.28 s | 0.27 s |

All operation walls include CLI startup. The five hybrid queries per run each
start a new CLI process and load the model; they are not persistent MCP
latencies. Every one of the twelve runs indexed the expected file count with
zero failures, no-op passes reported every file unchanged, and each update pass
reported exactly one modified file.

The release `zg` executable is 64,862,808 bytes on `main` and 68,562,720 bytes
upstream. Both use the same 40,560,496-byte zvec library. Executable size is
supplementary and is not full installed-package size.

## Gold-labeled retrieval quality

I also ran the current upstream AACR retrieval-only suite on both packages. The
harness, source commits, model snapshot, queries, and gold targets were the same
for both arms. AACR contains six semantic code-review queries from four pinned
repositories and one exact-lookup control (Q09), with five calls per mode.

| Route | `main` File Recall@10 | Upstream File Recall@10 | `main` Entity Recall@10 | Upstream Entity Recall@10 |
|---|---:|---:|---:|---:|
| Hybrid | 0.461 | 0.628 | 0.100 | 0.292 |
| FTS | 0.322 | 0.433 | 0.050 | 0.208 |
| Vector | **0.539** | 0.483 | 0.063 | 0.264 |

On six semantic queries, upstream scored higher on Hybrid and FTS File/Entity
Recall@10 and on Vector Entity Recall@10. `main` scored higher on Vector File
Recall@10. Q09 exact-lookup File and Entity Recall@10 was 1.0 for both arms on
Hybrid and FTS and 0.0 for both on Vector.

AACR's per-call p50 latencies in the persistent MCP session were 19.4/15.2/12.8
ms on `main` and 24.4/22.3/18.7 ms upstream (Hybrid/FTS/Vector). This is a
different measurement surface from the CLI process-per-query timing above.
AACR labels are AI-assisted and AI-reviewed, not human-validated; treat these
scores as diagnostics, not a definitive product ranking. The two index-cost
corpora do not have relevance labels.

AACR index status reported 371,039 Entity units on `main`; upstream reported
386,610 Entity units and 532,096 Fragments. The `main` build does not expose a
comparable Fragment count through this harness. Counts are not quality metrics.

## Decision

Do not describe local `main` as faster or lighter overall. On these fixed
corpora, upstream used less peak RSS, less index storage, and less cold-index
time. The `main` executable itself is smaller, but that does not offset the
runtime and index-cost differences measured here.

On AACR, upstream scored higher on five of the six semantic File/Entity Recall
comparisons; `main` retained a Vector File Recall advantage and lower per-call
p50 latency in the persistent MCP session. This is mixed, diagnostic evidence.
The supported conclusion is that current upstream is the stronger baseline on
these tested workloads; any decision to keep or port a specific `main` behavior
should use the per-query evidence and broader product tests.

## Method and limitations

- Release builds came from clean detached worktrees at the exact commits above,
  using Rust/Cargo 1.98.1. Cargo.lock SHA-256:
  `b1e0b4cfb3992a4eb0a8e1c072b0ec7226fa288d5c8c801c63761f4436b27c1d` (`main`),
  `d3b5ba5af9536334e9748a6fcb153a98746e5b9df769722e13efafc999e7b658`
  (upstream). The lockfiles pin llama.cpp 0.1.154 and 0.1.162 respectively;
  Potion model2vec did not use llama.cpp.
- Same host: Intel Core i7-12700H, 20 logical CPUs; index/query operations were
  pinned to CPUs 0 and 1. No cgroup was applied and host swap settings were not
  changed. Host load, available RAM/swap, and disk space were recorded around
  each run.
- Same model: `local/potion-code-16m-v2`, revision
  `e9d2a44ca6a05ac6685f3b23709ea57eb7352d5b`, CPU, two index workers. Model and
  tokenizer SHA-256 are in the protocol receipt. Both binaries used zvec 0.8.1
  (`f9d83ee18a04ef926a7a5177967c3cb79686eef9051187605d3f42e4b23814a0`) and
  ONNX Runtime 1.21.0 (`3c8181b339025dd18899916357e74290029722e1d5a5778b4071a733f813420d`).
- Rust corpus: 300 `.rs` files, 5,437,193 bytes, from a local Rust workspace
  snapshot whose `Cargo.toml` and `Cargo.lock` match commit `481721d2`; selected
  file manifest SHA-256
  `bf5ea0da3af2ca35563bb77c9043ac7965b2dde8ca23f4423d5751e9b6a885f2`.
- C# corpus: Apache Arrow 21.0.0, 391 `.cs` files, 1,964,194 bytes; selected
  file manifest SHA-256
  `3c7033c75d6f75189dacb251f8c22f47edb730e53c723101dca43d45d64ed8f3`.
- Index timing used three fresh-workspace repeats per arm/corpus in a
  counterbalanced order. Each workspace ran a cold index, no-op index, one
  fixed-file comment update, and five fixed hybrid queries. `/usr/bin/time -v`
  captured wall, process CPU, and peak RSS; `du -sb` captured storage.
- AACR used the upstream harness at `ebe0f56f`, four source commits pinned in
  `data/aacr.json`, and identical verified model/source audit hashes for both
  arms. The model artifact manifest SHA-256 was
  `30b5e852a6403b15e41c5107e9d7de6b47d3bc1218e1c92743a7b063f7c2df9e`.
  Each of three routes received five calls per query. The AACR arm order
  was `main` then upstream, so its latency comparisons are descriptive; the
  index-cost run order was counterbalanced.
- AACR gold was AI-assisted and AI-reviewed; the reviewer model is unknown and
  the labels are not human-validated. Results are diagnostic.

Raw per-run logs, AACR reports, host snapshots, pinned binaries, and corpus
manifests are in the local ignored directory
`.tmp/benchmark-main-vs-upstream-20261203/`.
