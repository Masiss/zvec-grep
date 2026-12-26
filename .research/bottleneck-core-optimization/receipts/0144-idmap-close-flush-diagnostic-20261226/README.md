# Receipt 0144 — close-flush and native collection lifecycle diagnostic

Status: **no additional close-flush patch is justified.** This resolves the close-lifecycle follow-up from receipt 0143. The native writer campaign remains open; the 0122 clean end-to-end qualification is still pending.

## Question

After a successful write/finalize, `IndexStore::close()` still calls the Store flush path when `state.writes > 0`. Native `CollectionImpl::close_unsafe()` also invokes `flush_unsafe()`, and each `RocksdbContext::close()` flushes its DB. Determine whether these repeated close-time flushes or teardown waits are material enough to remove or alter.

## Method and identity

- Diagnostic-only spans were added to temporary native source copies; product source/patches were not changed by this receipt. Each SDK was linked in the cached `zvec-grep-sdk:20.04` container with GCC 10, stripped, and ABI-checked with `native/verify.sh`.
- Runtime SDK mappings and full `NATIVE_PROFILE` logs are preserved in the candidate profile JSON. SDK hashes and build/runner scripts are in `verification/`.
- Workload used the production-default `local/potion-code-16m-v2` / Model2Vec / CPU path. It indexed 4,307 files, then performed three one-file incremental operations after process restarts. This is diagnostic telemetry, not an A/B and not an end-to-end speedup claim.
- Host load/PSI and per-process resource snapshots are retained in each `index-resources.jsonl`; they are quality context, not an execution gate.

## Results

The Rust `IndexStore::close()` boundary varied from 77 ms to 227 ms, but the four native `Collection::flush` spans inside that boundary were only 0.097–0.222 ms in total. The native teardown spans were also small. The close boundary's residual is not explained by native flush/teardown; `IndexStore::close()` additionally runs integrity checks and writes the storage trust record, and the exact allocation of that residual was not instrumented here.

| Operation | `storage_close` | Native Collection flush calls inside close | Sum of those flush spans | Process `write_bytes` delta / `wchar` delta |
|---|---:|---:|---:|---:|
| Initial 4,307-file index | 76.989 ms | 4 | 0.097227 ms | 253,952 / 14,753 B |
| First restart/add | 149.221 ms | 4 | 0.101936 ms | 5,632,000 / 819,488 B |
| Second restart/add | 165.596 ms | 4 | 0.139099 ms | 5,537,792 / 827,049 B |
| Third restart/add | 227.232 ms | 4 | 0.222125 ms | 5,533,696 / 825,476 B |

For the first run, IDMap close spans totalled 0.642 ms across five closes; the RocksDB close-flush spans nested within those IDMap closes totalled **9.124 μs**. On the first incremental operation, six IDMap closes totalled 0.778 ms and nested close-flush spans totalled **6.670 μs**.

A second incremental trace measured full `RocksdbContext::close()` at 2.683 ms across 12 calls (maximum 0.378 ms), with its close-flush subspans at 56.9 μs across 10 calls. `CollectionImpl::close_unsafe()` totalled 4.804 ms across six collections.

A third incremental trace measured the destructor path: six `CollectionImpl::close_internal()` calls totalled 7.244 ms; `stop_rollover_builder()` took 13.419 μs total, maintenance/schema lock waits 19.176 μs total, and 12 full `RocksdbContext::close()` calls totalled 4.516 ms. Their close-flush subspans totalled 94.623 μs. These spans do not account for the 227 ms Rust `storage_close` boundary.

## Decision

Do **not** add a patch to suppress the Store/native close flushes. The normal close-time Collection flush pass is below a quarter millisecond across four collections; IDMap's nested RocksDB close flush is only single-digit microseconds; full native collection teardown is under 8 ms in the measured incremental trace. The large and variable `storage_close` residual is in the broader Rust close/integrity/trust-record path or related I/O, not demonstrated redundant native write work. Preserve the durability and error paths; investigate the Rust health-verification/fingerprint cost separately only if it becomes an explicit scope item.

No quiet-window watcher was used or restarted. No clean 0122 end-to-end claim is made here.
