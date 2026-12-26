# Receipt 0146 — no-gate 0122 counterbalanced ABBA

**Result:** exact binary/SDK identity, model payload, source manifests, and query canaries passed. The target `index_optimize_files` stage was faster with 0122 in all four paired comparisons, but whole-operation reply latency changed sign by operation/order. Host I/O pressure rose during the run. Therefore this is useful component/E2E telemetry, **not a clean E2E qualification or an overall latency claim**. No PSI or competitor gate was used.

## Method and identity

Four 4,300-file generated-workspace arms ran in order baseline → candidate → candidate → baseline (pair14 B/C, pair15 C/B), using the existing Potion Code 16M v2 / Model2Vec CPU lifecycle harness. No canonical data/index was copied or mutated. The first launch attempt stopped before any arm because a shell `local` declaration referenced `sdk` before assignment; that log and pre-arm snapshot are preserved. The corrected runner then completed all four arms with exit 0.

- Same pinned release executable in every arm: `bce022df6af92ff0db9469e50ebce3e705922456bd521ab74550c64fea739dfe` (build-info commit `bbd7375adef00c611a91ce33eccd63ae62c075f8`).
- Baseline SDK `round66`: `c5f6d8ee2c129d1281b27f31b55974c2d6a0f80f9d6d46707f80928d6f95467f`.
- 0122 candidate SDK `round68`: `950f21ce721b45fc9ff8a9e3823116777018d6755edf98aa44230c9af58c3cc6`.
- `/proc/<pid>/maps` evidence in each run confirms the expected SDK was actually loaded before and after restart. The native hash embedded in the Rust `--build-info` is build-time metadata and is not used to infer runtime loading.
- All three model payload files matched source in each arm. The `.zvec-grep-artifacts-*.complete` sidecar is runtime-generated and differs by 1–2 bytes; it is excluded from payload parity.
- Operation source-manifest hashes match between paired baseline/candidate arms. Live and post-restart query canaries all pass.

## Paired results

Candidate minus baseline; lower is faster. PSS is after-operation PSS, so its delta is a memory-cost comparison, not an allocation total.

| Pair / operation | Reply wall Δ | MCP wall Δ | `index_optimize_files` Δ | PSS Δ |
|---|---:|---:|---:|---:|
| pair14 / modify | +54.3 ms | +43.6 ms | **−52.8 ms** | +23.6 MiB |
| pair14 / delete | −57.6 ms | −60.4 ms | **−93.8 ms** | +22.5 MiB |
| pair15 / modify | −10.2 ms | −8.4 ms | **−91.0 ms** | +15.9 MiB |
| pair15 / delete | +33.5 ms | +40.7 ms | **−107.9 ms** | +6.1 MiB |

The target optimize stage improved in all four arms, while total reply/MCP latency did not: modify and delete each reverse sign across the two pairs. Do not pool this into an E2E speedup. `index_flush_fragments` and process write-byte deltas are mixed; no physical-write reduction is claimed.

Index inventory was equal within each pair: modify 229→272 files and +1,555,239 B; delete 272→295 files and +128,821 B. No additional segment/file growth was observed. Query/restart canaries passed. The independent full `zg-engine` candidate-SDK suite and kill/reopen recovery evidence remain in 0133.

## Host telemetry and interpretation

No `cargo`, `rustc`, or grammar generator was present in the captured run windows. CPU PSI stayed 0.0%; I/O PSI `avg10` rose from 0.00% at pair14 baseline start to 0.86% by pair14 candidate end, 0.92% before pair15 baseline, and 1.28% after it; memory PSI also varied (up to 0.83%). A persistent unrelated `zg` daemon used about one CPU and a `kaggle kernels status` process appeared in later snapshots. These are recorded as telemetry, not execution gates. The rising I/O/memory pressure and order-sensitive total latency make the end-to-end result unsuitable as a clean causal estimate.

## Disposition

Retain 0122 in the research candidate stack: it removes the identified unselected-writer seal span (0133: baseline 127–360 ms vs candidate 1.2–1.5 μs) and this no-gate run shows a consistent 53–108 ms reduction in the Rust optimize stage. The trade-off is +6–24 MiB observed PSS with no inventory growth. Keep this as a targeted component/work-elimination result; do **not** claim stable full-operation latency improvement. A clean E2E qualification remains pending, but the mission is not blocked on waiting for a host quiet window.

`analyze-0146.py` reproduces the paired summary; it reports PSI only as telemetry. `run-0146-no-gate-abba.sh` contains no host/PSI/competitor gate. `SHA256SUMS` covers this receipt.
