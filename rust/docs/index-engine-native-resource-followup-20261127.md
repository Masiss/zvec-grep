# Native zvec, allocator lifecycle và indexing follow-up — 2026-11-27

## Current status — 2026-11-28

**PARTIAL.** The v10 diagnostic Zvec build succeeded and the native optimize
profile was completed; the statements below this block describing the original
disk rejection are the initial 2026-11-27 snapshot, not the latest state. The
balanced FTS buffer experiments and unlimited-host init-only sizing probe are
now complete (details in the 2026-11-28 addendum below). The isolated
owned-projection/cgroup candidate still has no release CLI or end-to-end
indexing comparison. A later disk sample fell to `5,666,230,272 B`, below the
unchanged 10 GiB floor; its release build and further indexing/lifecycle runs
are not started. The source/hash differences between main and the isolated
candidate remain explicit. No production/runtime/default/index changes were
made.

Read-only disk samples moved from `11,945,451,520 B` at `16:17 +07` to
`11,236,716,544 B` at `16:18 +07`; the latter is only `230,862,848 B` above
the abort guard and `2,263,283,456 B` below the 13,500,000,000-B build
preflight target. Disk is volatile and the engine-candidate build remains
unrun.

## Historical status snapshot — 2026-11-27

**PARTIAL.** Cgroup-aware sizing đã được triển khai thành candidate và runtime-qualified trên fixture nhỏ. Native v0.8.0 được phục hồi đúng provenance; native API ablation, nguồn code resource model và allocator lifecycle đã được kiểm tra. **OPERATION_BLOCKED chỉ áp dụng cho internal optimize phase profile:** bounded native build bị disk guard dừng trước khi tạo `libzvec_c_api.so`; vì policy đóng băng cấm tự retry sau disk failure, không chạy lại build hoặc index profile trong lượt này.

Không sửa thuật toán indexing, model, concurrency, chunking, production runtime/index; không merge, install hay deploy. Candidate cgroup sizing còn là thay đổi local/uncommitted. Toàn bộ scratch/source build và receipt mới nằm trong workspace `.tmp`; một số raw historical input lớn vẫn giữ nguyên ở vị trí cũ, không được mở lại.

## Kết quả chính

1. **Lỗi engine đã sửa trong candidate:** zvec 0.8.0 dò cgroup bằng các đường dẫn cố định `/sys/fs/cgroup/{cpu,memory}...`; không giải membership qua `/proc/self/cgroup` và mountinfo. Với scope lồng hiện tại, nó rơi về 20 CPU host và RAM vật lý khoảng 16 GB thay vì giới hạn scope 2 CPU / 3.5 GiB. Default soft budget vì vậy lớn hơn cgroup, dù đó không phải RSS cap. Candidate Rust giải membership, xét ancestor quota/cpuset, rồi truyền 80% effective memory limit và `min(quota, cpuset, available_parallelism)` vào `ConfigBuilder`. Fixture runtime đã ghi `memory_limit_bytes=3,006,477,107`, `workers_per_pool=2`, 128 file thành công, 0 lỗi, 384 entities. **Chưa đo full-workload before/after, nên chưa gán phần trăm cải thiện speed hoặc peak RSS cho fix này.**
2. **Hai cost center thật nhưng còn thiếu internal attribution:** v6 main/Potion arm A đo `index_optimize=17.519 s` trong 41.356 s engine time; native arm B đo fragment `Collection::optimize=18.952 s` dưới preload. Arm B hoàn tất nhưng không dùng so sánh clean speed; v6 host có external `zg` activity. Cùng payload 29,335 docs trong API ablation, FTS bật làm upsert chậm thêm 8.98–12.44 s và tăng cgroup peak xấp xỉ 0.83 GB trong bốn native API arms; thay HNSW bằng FLAT giảm optimize 8.30–13.20 s. Đây là mỗi cấu hình một mẫu, có tương tác lớn giữa FTS/HNSW; không phải phép chia chính xác native optimize thành RocksDB và Proxima, và không chứng minh retrieval/recall parity.
3. **Allocator retention là thật trong probe, nhưng không phải leak:** sau close, `zvec_shutdown()` gần như không đổi PSS; `malloc_trim(0)` hạ RSS/PSS/anonymous khoảng 139.8 MiB trên disposable collection. Đây chưa phải bằng chứng để gọi trim ở `IndexStore::close()`; close được dùng cả ở đường read/search nóng.
4. **Native globals sống lâu hơn collection:** v0.8.0 `zvec_shutdown()` hiện chỉ đổi cờ initialized, không finalize `GlobalResource`; query/optimize pools và `MemoryLimitPool` là process-global. Cache có background eviction theo áp lực, nhưng global resource/thread objects không bị collection close giải phóng.
5. **FTS/HNSW split chưa hoàn tất:** exact source đã được khôi phục nhưng instrumented C API library chưa build xong. Không có native phase timings mới; không lấy ablation hoặc v6 aggregate call làm internal split.

## Bằng chứng theo tầng

### A. Cgroup-aware sizing

- Candidate code (updated isolated branch, not the older main-worktree snapshot): [`zvec_resources.rs`](/tmp/zvec-grep-indexing-perf-20261127/rust/crates/zg-engine/src/storage/zvec_resources.rs#L1) resolves cgroup v1/v2 membership and mounts, checks all matching mounts/ancestors, intersects quota/cpuset with `available_parallelism`, preserves zvec's 80% finite-memory policy, and rejects unsupported sub-125-MiB limits before native initialization. [`zvec.rs`](/tmp/zvec-grep-indexing-perf-20261127/rust/crates/zg-engine/src/storage/zvec.rs#L18) passes the config before one-time native initialization.
- Pinned `zvec-rust 0.8.0` áp `num_threads` lên **cả** query và optimize thread counts (`ConfigBuilder::num_threads` và `initialize` tại `/home/masis/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/zvec-rust-0.8.0/src/config.rs`). Đây là worker count cho từng pool, không phải cap tổng process threads.
- Native source [`cgroup_util.cc`](../../.tmp/indexing-perf-20261127/native-v0.8.0-profile-src/src/db/common/cgroup_util.cc#L87) hard-code controller files, fallback `_SC_NPROCESSORS_ONLN` / `_SC_PHYS_PAGES`; [`config.cc`](../../.tmp/indexing-perf-20261127/native-v0.8.0-profile-src/src/db/common/config.cc#L33) dùng `0.8 * detected_memory`, và query/optimize default cùng bằng detected CPU count. `GlobalResource::initialize()` tạo hai pool theo hai count này ([`global_resource.cc`](../../.tmp/indexing-perf-20261127/native-v0.8.0-profile-src/src/db/common/global_resource.cc#L21)).
- Hiện trạng host được đọc lại: `getconf _NPROCESSORS_ONLN=20`, `MemTotal=16,050,472 KiB`, `/proc/self/cgroup` là scope lồng; hai file root `/sys/fs/cgroup/cpu.max` và `memory.max` không tồn tại trong namespace hiện tại. Đây là điều kiện tái hiện fallback. Scope benchmark vẫn được systemd giới hạn riêng: `CPUQuota=200%`, `MemoryMax=3,758,096,384 B`, `MemorySwapMax=0`, `TasksMax=256`.
- **Tác động đã chứng minh:** config native trong candidate lấy 2 workers/pool và 3,006,477,107 B cache budget thay vì fallback host. **Chưa chứng minh:** giảm full-index wall/peak hoặc retrieval latency so với `initialize(None)`.

### B. Memory budget và backend resources

- `memory_limit_bytes` đi vào singleton `MemoryLimitPool` trong `GlobalResource`; source dùng pool này cho page buffers/cache và metadata accounting của vector storage/Proxima. Nó không thay thế cgroup hard limit và không intercept mọi `malloc`.
- RocksDB được cấu hình riêng trong [`rocksdb_context.cc`](../../.tmp/indexing-perf-20261127/native-v0.8.0-profile-src/src/db/common/rocksdb_context.cc#L245): merge-operator path đặt `write_buffer_size=8 MiB`; zvec đặt `block_cache=nullptr`, `write_buffer_manager=nullptr`, nên native global budget không đặt explicit cap cho RocksDB memtables/cache. `nullptr` để RocksDB dùng semantics/options của chính nó; không kết luận là cache size bằng 0.
- Cùng hàm gọi `IncreaseParallelism()` mặc định 16; RocksDB 8.1.1 triển khai thành Env LOW pool 16 và HIGH pool 1. Điều này là nguồn thread creation process-wide đáng kể; đây là cấu hình nguồn, không phải toàn bộ allocation budget.
- FTS reduce viết postings vào RocksDB; Proxima buffer/cache có MemoryLimitPool; HNSW/reducer, Arrow, RocksDB memtables và Rust/native objects vẫn có allocation ngoài pool. Vì vậy “memory budget=3.0 GB” không có nghĩa process bị chặn ở 3.0 GB.

### C. Threads và native lifecycle

Engine gọi `zvec_rust::initialize` qua process-wide `OnceLock` và đóng từng collection/store theo session; nó không khởi tạo lại global pools cho mỗi collection. Đây khớp với native API có `GlobalResource` process-wide. Vì vậy idle threads/cache tồn tại sau collection close là thiết kế/lifecycle của backend, không tự động chứng minh engine quên close collection.

- Native direct probe với config 2: initialize có 6 threads; mở collection tăng lên 26; close, `zvec_shutdown()` và trim vẫn giữ 26 threads. **Nguồn tạo đủ +20 thread chưa được xác định bằng thread names.** RocksDB source yêu cầu pool LOW16+HIGH1, giải thích một phần hợp lý, không chứng minh đủ 20.
- `GlobalResource` gọi khởi tạo qua `call_once`; `zvec_shutdown()` trong [`c_api.cc`](../../.tmp/indexing-perf-20261127/native-v0.8.0-profile-src/src/binding/c/c_api.cc#L714) không gọi finalize mà chỉ reset trạng thái. Vì thế collection close giải phóng collection-owned handles nhưng không hủy các process-global pools; chúng còn tới process exit. `MemoryLimitPool` có evictor cho cache dưới pressure, khác với eviction/destruction của singleton.
- Read-only lifecycle experiment: 29,335 docs, iterator đọc vector; PSS từ 323,758 KiB sau iteration xuống 223,175 KiB sau close. `uordblks=3,160,880`, `fordblks=147,678,416`, `hblkhd=55,201,792` tại idle. `zvec_shutdown()` sau đó hầu như không đổi số. `malloc_trim(0)` trả 1, RSS/PSS/anonymous giảm khoảng 139.8 MiB; còn PSS 83,338 KiB. Đây là glibc allocator retention có thể reclaim trong probe này, không phân loại owner hay xác định latency cost ở server.
- Guard đo byte hash sau read-only open/use: chỉ disposable copy `0/embedding.index.5.proxima` đổi SHA-256 (`1c100a…` → `988341…`), metadata không đổi; original v6 path không được mở. Tái sử dụng một collection read-only làm baseline byte-pure là không hợp lệ; mọi lượt tương lai cần independent disposable copy và after-hash.

### D. FTS / HNSW native API ablation

Bốn arm tuần tự, cùng payload digest `abbbebd0eaca70a88dd50f6a03986d2ab29631fba132acf18ac247e12889441b`, 29,335 docs, native config budget/threads như candidate; đều không OOM, không swap, cardinality khớp:

| Arm | Upsert | Optimize | Wall | Cgroup peak | Destination storage bytes |
|---|---:|---:|---:|---:|
| FTS + HNSW | 10.475 s | 14.046 s | 28.485 s | 1.259 GB | 122,306,165 B |
| No FTS + HNSW | 1.497 s | 13.565 s | 19.370 s | 0.426 GB | 71,232,571 B |
| FTS + FLAT | 13.708 s | 5.742 s | 23.467 s | 1.266 GB | 108,117,627 B |
| No FTS + FLAT | 1.269 s | 0.367 s | 6.084 s | 0.428 GB | 57,044,033 B |

FTS-on peak delta là khoảng 0.83 GB trong cả hai cặp. FTS-on upsert delta là +8.978 s khi HNSW và +12.439 s khi FLAT. HNSW→FLAT optimize delta là 8.304 s khi FTS on và 13.198 s khi FTS off. Mức chênh optimize theo FTS thay đổi mạnh giữa hai cặp (0.481 s so với 5.375 s), nên không dùng các single-sample differences này để khẳng định một cost partition; cache/order/interactions chưa được triệt tiêu bằng repetitions/randomization. FLAT cũng thay đổi retrieval semantics, chưa có recall comparison.

**Diễn giải an toàn:** FTS write/reduce là ứng viên rõ cho latency và peak memory; HNSW optimize là ứng viên rõ cho optimize latency. Bảng ghi destination storage bytes; source bytes của native document payload chưa có trong arm receipt này và không được suy ra từ storage size. Vẫn cần source instrumentation để quyết định implementation cụ thể. Không có size-scaling series cho optimize memory: các arms đều cùng cardinality, nên mức tăng peak của FTS không chứng minh memory tăng tuyến tính theo collection size.

## Native source recovery và phần bị chặn

- Tag `zvec v0.8.0`: commit `7b7532784a781e20541b4e315919e6abc6ff0ecb`, tree `727dad7e2aaecc0678f164fe212421df9d286f64`; 1,597 root blobs, 16 direct gitlink commits và exact direct submodule payload. Exact tag source khác với historical modified checkout; không dùng Gemma hoặc source snapshot cũ làm đại diện.
- Frozen internal profile: [`native-optimize-profile-v1-plan.json`](../../.tmp/indexing-perf-20261127/native-optimize-profile-v1-plan.json), SHA-256 `57276b910969c403d2260da0382201ccf507cb58483ea46899e85603abbac327`; diagnostic source patch `6fc3148425bf33999b9914838a154e3f9ffb08e7eef008768ccb9602456a5aea`. Runtime/workload giữ exact main/Potion, CLI args, concurrency 2, batch 256 và model hashes của v6; mọi phase dùng wall timers riêng với parent/child overlap được giữ tách biệt.
- CMake diagnostic build dùng pinned bundled dependencies, `-j1` và cgroup giữ nguyên. Configure/build fixes chỉ có trong disposable source/build dưới `.tmp`. Arrow/Parquet build xong; build dừng tại zvec Ailego `[164/1085]` khi disk available `10,988,679,168 B` thấp hơn frozen abort threshold `11,005,853,696 B`; hard floor `10,737,418,240 B` vẫn còn. Cgroup build peak `889,970,688 B`, swap 0, không OOM. Build directory `939,370,985 B`; không có `libzvec_c_api.so`, không có phase timing receipt.
- Guard receipt: `.tmp/indexing-perf-20261127/native-build-v1/build-scope-attempt-3.log` SHA-256 `93203ac9602bce84dce546bacfd1d3871bac66b2da64cb45d11d9e51784b3a72`; CMake output `build.log` SHA-256 `5f99a05b64e987c80e442372ee7e063df75456b3ffe67479c9d0a31444c7b470`. Post-stop disk snapshot recorded in the receipt: 10,883,842,048 B free, chỉ 146,423,808 B trên floor. Không tự retry, xóa partial output hoặc đổi dependency/build config.
- Lifecycle raw small receipts đã được copy vào `.tmp/indexing-perf-20261127/receipts/`; `artifact-copy-manifest.json` SHA-256 `de4fb309c90c09687843e7912acbb830d4911dd6021e463ed0960e5d45f7571d`. Large historical input/source copies không được nhân bản vào workspace khi disk còn sát floor.

## Hướng xử lý theo ưu tiên

1. **Giữ candidate cgroup sizing để review; chưa gộp.** Hoàn thành full-sized matched runtime comparison trước khi tuyên bố speed/RSS benefit. So cùng main/Potion/workload, server mode nếu so với v6 arm A; giữ concurrency, batch, chunking, hard caps, bytes/cardinality/quality; đo cả process thread count và wall/CPU/peak+idle RSS/PSS/anon/swap.
2. **Khi có disk headroom và authorization cho một campaign mới**, build đúng frozen exact zvec v0.8.0 dependency set, không gọi đó là retry của attempt bị guard từ chối. Internal spans phải phân biệt `ReduceScalar`, `ReduceVectorIndex`, `ReduceFts`, FTS feed/reduce/flush/close, vector merge/flush, output reopen/manifest publish/retire. Dùng `CollectionImpl::optimize.total` làm elapsed; parent/child timers và process CPU không cộng thành wall share.
3. **Ưu tiên FTS write/peak investigation trước thay đổi write batching:** đo fragment text projection, postings feed/reduce, RocksDB flush/close và peak owner. Thử bounded staging chỉ sau allocation/profile chứng minh materialization là peak owner; preserve per-file atomic replace/recovery invariants.
4. **Định lượng HNSW optimize riêng** trong native profile; chỉ sau đó xem task scheduling/vector build path. Không đổi `IndexParams::hnsw`, concurrency hay vector quality theo ablation FTS/FLAT.
5. **Allocator:** không trim trong generic close. Nếu theo đuổi, thử candidate sau successful write-store close hoặc idle boundary, đo trim wall + request latency/reallocation impact trong same server; preserve live model/collection allocations.
6. **Thread attribution:** thêm thread names/stack label snapshots trước native init, sau collection open, close, shutdown; so với source-declared query/optimize, RocksDB LOW/HIGH pools và other runtimes. Số 26 không gán hoàn toàn cho RocksDB.

## Phạm vi chưa kết luận

- Internal FTS-vs-HNSW optimize wall split; attribution của 26 OS threads; full-size cgroup candidate speed/RSS delta; effect của `malloc_trim` lên future search latency; owner allocation stacks và Proxima/RocksDB/HNSW live-vs-free memory.
- Những điểm này là **chưa đo**, không phải native-source blocker nữa. Chỉ internal phase profile bị block bởi disk guard trên attempt đã frozen; phần tiếp theo cần headroom vượt floor và campaign approval mới.


## FTS memory attribution follow-up — source and receipt cross-check

### What the existing FTS-on/off evidence localizes

The four v2 API arms have the same 29,335-document payload digest and preserve identical text/vector input. The FTS-on cgroup high-water increases by `832,798,720 B` in the HNSW pair and `838,717,440 B` in the FLAT pair. Process `Pss_Anon` peak increases by `663,992 KiB` and `680,844 KiB`, while `Pss_File` peak stays near 84–85 MiB in all arms. Cgroup sampled `memory.stat.anon` maximum is about `680 MB` higher in the HNSW pair and `697 MB` higher in the FLAT pair. Those are different maxima at different sample times; do not sum anon and file maxima.

The one-second trace shows FTS-HNSW cgroup current/anon rising from about `741/691 MB` at 8.1 s to `1,086/956 MB` at 12.2 s, near the measured upsert end. It then reaches the arm's `1.259 GB` high-water during optimize; the FTS-FLAT arm shows the same pattern with its longer upsert and a `1.266 GB` high-water during optimize. Stage alignment is approximate because the sample stream lacks explicit operation event timestamps. Destination storage grows by only `51,073,594 B` when FTS is enabled in either pair. All arms sampled 27 threads, so a changed thread count does not explain this delta.

This localizes most of the extra resident footprint to anonymous memory in the FTS-enabled native write/seal path, with a smaller cgroup file-backed/page-cache component. It does **not** yet identify which allocator or RocksDB CF owns each byte. The API ablation had no `mallinfo2` or RocksDB property counters.

### Effective FTS write-buffer setting, rechecked

The raw RocksDB 8.1.1 `ColumnFamilyOptions` field default is indeed 64 MiB with two buffers. That is **not** the effective zvec FTS setting: `RocksdbContext::prepare_options()` unconditionally calls `OptimizeLevelStyleCompaction()`; its default budget is 512 MiB and it sets `write_buffer_size=budget/4=128 MiB`, `max_write_buffer_number=6`. zvec then changes the size to 8 MiB only if the database-wide merge operator is non-null. FTS passes that argument as null and puts its merge operators in the per-CF map. The actual FTS `OPTIONS-000019` writer and `OPTIONS-000038` reducer files also record 128 MiB and six. So 64 MiB is a potential intermediate diagnostic arm, not the current baseline. A future ablation should compare the effective 128 MiB default with 8 MiB; include 64 MiB only if a middle point is needed to choose the trade-off.

### Strongest implementation-level cause to verify

The native source and the arm's actual RocksDB OPTIONS files expose a substantial per-CF memtable envelope:

- [`RocksdbContext::prepare_options`](../../.tmp/indexing-perf-20261127/native-v0.8.0-profile-src/src/db/common/rocksdb_context.cc#L244) calls `IncreaseParallelism()` and `OptimizeLevelStyleCompaction()`; the latter uses RocksDB 8.1.1's default 512 MiB budget, producing `write_buffer_size=128 MiB` and `max_write_buffer_number=6` per CF. zvec later sets 8 MiB only when the **global** `merge_op` is non-null ([same file](../../.tmp/indexing-perf-20261127/native-v0.8.0-profile-src/src/db/common/rocksdb_context.cc#L271)).
- Mutable FTS creation passes `merge_op=nullptr` and supplies postings/max-TF operators only through `per_cf_merge_ops` ([`FtsIndexer::open`](../../.tmp/indexing-perf-20261127/native-v0.8.0-profile-src/src/db/index/column/fts_column/fts_indexer.cc#L45)). Per-CF operators are attached after the database options were prepared, so they do not select the 8 MiB branch. `db_write_buffer_size` is 0 and `write_buffer_manager` is null; the native `MemoryLimitPool` therefore gives these RocksDB memtables no shared process-wide budget.
- The v2 output's empty mutable-writer FTS DB (`index/1/fts.2.rocksdb/OPTIONS-000019`) records the full mutable CF layout with 128 MiB and six buffers per CF; this corroborates the configured policy, while the populated sealed segment has a reduced CF set; its SHA-256 is `68f3b5606ea7c50bad88271e8c3546f694184de867d92441c3b919f0facdb70b`. The immutable reducer destination (`index/0/fts.2.rocksdb/OPTIONS-000038`) records the same settings; SHA-256 `137f2f5a4b16503db82c70bb8d761903221f51139203ef414575d81464ed4793`. This is runtime option evidence, not a measurement that all buffers were resident.
- A mutable FTS field writes postings, positions, TF, max-TF and document-length CFs per document ([`FtsColumnIndexer::insert`](../../.tmp/indexing-perf-20261127/native-v0.8.0-profile-src/src/db/index/column/fts_column/fts_column_indexer.cc#L620)). Five per-document CFs at the configured 128 MiB × six buffers permit a **nominal 3.75 GiB** aggregate envelope before flush behavior; the reduced postings/positions/stat CFs also have large independent envelopes. These are thresholds/capacity, not reservations or actual allocation measurements.

**Assessment:** this is the strongest experimentally supported root-cause candidate for the roughly 0.83 GB FTS delta. It matches (a) the measured anonymous-memory increase, (b) growth during FTS-enabled upserts, (c) OPTIONS settings on the actual scratch DB, and (d) absence of a shared RocksDB memory budget. The exact live memtable occupancy at the peak is still unmeasured, so this remains `high-confidence hypothesis`, not confirmed byte ownership.

### Other proposed owners, checked against source

| Hypothesis | Evidence and current assessment |
|---|---|
| Tokenization / inverted-index construction | `SegmentImpl::internal_insert` writes the forward representation then invokes FTS on the same `Doc`; FTS reads a `std::string` value by copy. Jieba creates a words vector, copies word strings to a token vector, and `FtsColumnIndexer::insert` keeps tokens while aggregating copied term strings/positions into an unordered map and a cross-CF `WriteBatch`. This proves overlapping transient representations and allocation churn, not their contribution to 0.83 GB. Source: [`segment.cc`](../../.tmp/indexing-perf-20261127/native-v0.8.0-profile-src/src/db/index/segment/segment.cc#L944), [`jieba_tokenizer.cc`](../../.tmp/indexing-perf-20261127/native-v0.8.0-profile-src/src/db/index/column/fts_column/tokenizer/jieba_tokenizer.cc#L183), [`fts_column_indexer.cc`](../../.tmp/indexing-perf-20261127/native-v0.8.0-profile-src/src/db/index/column/fts_column/fts_column_indexer.cc#L620). |
| FTS compaction workspace | Seal converts doc lengths into a 4-byte-per-doc vector and keeps buffers for the current term; `FtsRocksdbReducer` scans/merges postings term-by-term and writes each term immediately. This does not show a full-corpus postings copy. Current-term size and destination memtable occupancy remain unmeasured. [`convert_postings_to_bitpacked`](../../.tmp/indexing-perf-20261127/native-v0.8.0-profile-src/src/db/index/column/fts_column/fts_column_indexer.cc#L781), [`FtsRocksdbReducer`](../../.tmp/indexing-perf-20261127/native-v0.8.0-profile-src/src/db/index/column/fts_column/fts_rocksdb_reducer.cc#L232). |
| Block cache | RocksDB maps the null BlockBasedTable cache to its own default small cache; `OPTIONS` has `no_block_cache=false`. This cache is outside `MemoryLimitPool` but is too small by itself to explain the observed increment. Actual cache usage was not captured. |
| Thread-local / worker allocation | All four arms had 27 threads and broadly similar mapped-file PSS. This weakens a thread-count explanation; per-thread native buffers/allocator ownership were not traced. |
| Allocator retention | V6 `mallinfo2` is process-wide, not FTS-isolated. At fragment optimize, `uordblks` fell about 310 MB while `fordblks` rose about 443 MB; at exit free arena was about 894 MB. This proves aggregate allocator turnover/retention in the combined FTS/HNSW run, not that the v2 FTS delta belongs to allocator retention. |

No FTS field or searchable content was removed. The existing FTS-off arms remain diagnostics only, not a product candidate.

### Next verification and candidate

Add source instrumentation for RocksDB per-CF `rocksdb.cur-size-active-mem-table`, `rocksdb.cur-size-all-mem-tables`, `rocksdb.size-all-mem-tables`, `rocksdb.estimate-table-readers-mem`, and block-cache usage/capacity, sampled at FTS upsert, seal conversion, `ReduceFts`, flush and close. Pair that with cgroup anon/file and allocator counters. RocksDB 8.1.1 exposes these properties in its pinned `DB` API; the v2 receipts do not record them.

If those counters show memtables own the growth, the first scratch candidate is to bound FTS CF buffers explicitly (starting with the existing 8 MiB convention used by other merge-operator contexts) or use a shared FTS `WriteBufferManager`. Keep FTS contents, tokenizer, postings and positions unchanged. Measure write stalls, flush/compaction I/O, end-to-end wall, memory, and exact lexical result parity. **At this initial snapshot**, this native policy candidate had not been built or tested; the current build was blocked by disk headroom.

## Mission resume: workspace, runtime and disk recheck

- Main is still at `7a2d1baf04f7cd39c7a49b1638272651e63dcd6d`; cgroup sizing edits and reports are uncommitted. The approved experiment worktree `/tmp/zvec-grep-indexing-perf-20261127` is on the same base and has the same cgroup source diff; the separate RAG worktree remains untouched. No FTS/native source has been changed in the product worktree.
- Baseline v6 runtime copies remain provenance-identical: `runtime/bin/zg` hashes to `3f0cabec…` and `runtime/lib/libzvec_c_api.so` hashes to `5093c7d7…`. Before cleanup, the task Cargo target contained byte-identical copies. The owner approved removing that 1,260,974,080 B allocated cache; exact runtime copies and receipts remain. The previous cgroup candidate executable is not present under the earlier `.tmp/indexing-perf-20261127/candidate-bundle` path; rebuild/copy it before full-size candidate qualification.
- The provenance-verified profile source (instrumentation/build-only patches), exact dependency pins and source ledgers remain in workspace `.tmp`; the pristine source copy remains at `/tmp/zvec-grep-indexing-perf-task-20261127/native-v0.8.0-source` unchanged. Native build output remains partial at 939,979,212 B. The latest `/home` free-space check after cleanup was 11,834,540,032 B, 1,097,121,792 B above the unchanged hard floor of 10,737,418,240 B and 828,686,336 B above the previous build's guard threshold of 11,005,853,696 B. The previous build reached Ninja step 164/1085 before the guard fired. Only the owner-approved task Cargo target cache was removed; frozen receipts, model, indexes, runtime bundle and partial native build remain. No new build has been started.
- `/tmp` currently has 3,819,769,856 B free, but this campaign continues to keep new outputs under workspace `.tmp`. `/dev/shm` has free space but is RAM-backed and was not used.


## Root-cause disposition for the 830 MB FTS increase

**Strongest experimentally supported cause: unbudgeted RocksDB FTS memtable working set.** Source and effective `OPTIONS` establish a large per-CF envelope; the FTS-on ablation's incremental anonymous RSS and growth during upsert are consistent with that envelope being partially occupied. Actual live bytes per CF were not recorded, so this does not yet close byte ownership.

A likely native implementation mismatch is that the 8 MiB write-buffer override is selected by a non-null **database-wide** merge operator, while FTS passes merge operators only in the **per-CF** map. `RocksdbContext::create_opts_` is `rocksdb::Options`; its unconditional `OptimizeLevelStyleCompaction()` uses the pinned RocksDB 8.1.1 default 512 MiB memtable budget, setting 128 MiB per CF and max six buffers. FTS's per-CF operators are attached only after those database options have been prepared. The persisted runtime OPTIONS files confirm 128 MiB / six for the FTS CFs. RocksDB also has `db_write_buffer_size=0` and `write_buffer_manager=nullptr`; zvec's Proxima `MemoryLimitPool` cannot cap these memtables.

That yields up to 3.75 GiB of nominal write-buffer capacity for the five per-document CFs of one mutable FTS field. The observed FTS-on process anon increment is about 648–665 MiB; the cgroup high-water increment is about 833–839 MB. The scale is consistent with partially filled FTS memtables, plus per-document token/write-batch working sets and allocator reuse. It is not a measured occupancy, and RocksDB flushes/immutable memtables can make actual memory lower or transiently differ from this product-of-settings envelope.

Text duplication is a source-confirmed contributor candidate: `memory_store_->insert(doc)` runs before `insert_fts_indexer(doc)` on the same native `Doc`; reading the FTS string returns a copy; Jieba retains `cppjieba::Word` strings while copying them to `Token`; and `insert` retains those tokens while building a term-to-positions map and RocksDB `WriteBatch`. These copies coexist within a document's insertion. The control arms show the resulting FTS path's total memory cost, but no counter assigns bytes to each copy. The source does not justify attributing 830 MB to tokenizer vectors alone.

The optimize path also has temporary memory, but is less likely to be the entire delta: current source streams FTS reduction by term and keeps a doc-length vector plus the current term's posting buffers. The cgroup trace reaches its peak during optimize after memory has already grown substantially through FTS-enabled upsert. Actual destination memtable occupancy during `ReduceFts` is unknown.

No evidence currently assigns the 830 MB primarily to block cache, thread stacks or thread-local tokenizers: block cache is a default 8 MiB per context; all four API arms had the same 27 threads; the active Jieba/lowercase path does not use the stemmer or standard-tokenizer TLS caches. Allocator retention is measured in the separate v6 combined run, but its process-global `mallinfo2` counters cannot attribute this FTS-on/off delta.

**Next candidate:** keep all FTS fields, content and query behavior, but cap FTS CF write buffers explicitly (first diagnostic value: 8 MiB, matching zvec's existing non-null-global-merge path), with `WriteBufferManager` as an alternative if shared cross-CF control is needed. The profile should record per-CF RocksDB memtable/table-reader/block-cache properties and RSS/cgroup anon/file at upsert, seal conversion, each FTS reducer phase, flush, optimize and close. Then compare the 8 MiB candidate for end-to-end wall/CPU/I/O, peak and idle memory, index bytes and exact lexical query parity. No product/default policy has changed; the diagnostic-only buffer override exists only in the scratch profile source and has not been built.

## 2026-11-28 continuation

### Cgroup-aware sizing candidate

The isolated candidate worktree is still based on canonical `main` `7a2d1baf04f7cd39c7a49b1638272651e63dcd6`; the candidate changes remain uncommitted and are not in the main worktree. It now fails early before native initialization if the effective memory cap is below 125 MiB, because zvec 0.8.0 rejects an 80% budget below 100 MiB. Its cgroup resolver also aggregates across all matching v1/v2 mounts rather than trusting the first mount, and checked CPU-list range arithmetic no longer overflows.

Ten module tests passed with the actual pinned `zvec_rust` 0.8.0 `ConfigBuilder` artifact and Rust 1.98.0: nested v2 ancestor limits, cpuset/quota intersection, non-root namespace mount mapping and escaped mountpoint, duplicate/unreadable v2 mounts, v1 controllers, hybrid limits, malformed/unlimited values, no-limit fallback, the 125 MiB boundary, and CPU-list overflow. The harness and binary are under `.tmp/indexing-perf-20261127/`.

A separate scoped runtime probe passed under `MemoryMax=3,758,096,384`, `MemorySwapMax=0`, `CPUQuota=200%`, `TasksMax=256`: the candidate derived `memory_limit_bytes=3,006,477,107` and two workers per pool; native initialize/shutdown succeeded; process thread count after init was 6; GNU time reported 35,680 KiB maximum RSS and zero swap. That RSS value belongs to the timed invocation, not a dedicated PID `smaps_rollup` sample. No collection, model, search or indexing ran. Receipt: `.tmp/indexing-perf-20261127/receipts/cgroup-runtime-qual-v2/`.

This qualifies config resolution and native acceptance in the tested scope only. Full indexed-workload speed, peak/idle PSS and collection-open thread behavior remain unqualified; no candidate `zg` binary is available, and no Cargo build was attempted while disk headroom was limited.

### Native FTS profiling build

The scratch profile source now contains per-CF RocksDB properties (`active/current/all memtables`, immutable memtable count, table-reader estimate, block-cache properties, flush/compaction state), process-wide glibc `mallinfo2`, phase samples at upsert/seal/conversion/`ReduceFts`/flush/close/`CompactRange`, and a scratch-only FTS write-buffer override. The override is absent by default and only applies where the per-CF merge-operator map identifies an FTS context. No product/native runtime file was changed.

Versioned plans, patches and receipts are preserved under `.tmp/indexing-perf-20261127/receipts/native-ftsmem-build-v2` through `build-v4`:

- The v2 incremental build stopped after 268 completed actions on a pinned RocksDB 8.1.1 header using `uint64_t` without including `<cstdint>` (`blob_file_meta.h`). It ran 285.97 s, peaked at 884,232 KiB RSS, and did not reach the disk guard.
- The v3 build profile added that explicit include and passed a syntax-only check. The full build then stopped at 205/626 actions on a second missing `<cstdint>` in `include/rocksdb/trace_record_result.h`; it ran 607.42 s, peaked at 810,568 KiB RSS, and did not reach the guard.
- The v4 profile added both includes; both exact compile-command syntax checks passed. The build then exposed a third missing `<cstdint>` in `include/rocksdb/trace_record.h`, with dependent `uint32_t`/`uint64_t` declarations failing in `trace_record.cc`. The v4 build ran 17.50 s, peaked at 810,084 KiB RSS, and did not hit the disk guard. I added the third explicit include to the scratch profile source after that receipt; this newest source state has not been built or tested.

These are diagnostic-build compatibility defects in the restored upstream dependency sources under GCC 16.2.1, not engine runtime defects. The source edits are confined to `.tmp`; pristine v0.8.0 source and all prior plans/receipts remain untouched. No diagnostic `libzvec_c_api.so` has been produced yet.

### Disk operation block

Immediately after the v4 build, the guard sampler still saw `11,694,624,768 B` free on `/home`, above the `11,005,853,696 B` abort guard and `10,737,418,240 B` hard floor. A later `df` showed `6,355,197,952 B`, then `5,811,957,760 B`; the native build tree grew only to `1,221,652,480 B`, so the multi-gigabyte change is not accounted for by this build. The responsible writer is unverified; I did not inspect or signal external processes, delete artifacts, or lower the floor.

The owner selected restoring `/home` space. Available space has since recovered: the latest post-test read-only `df -B1 /home` check reports 13,959,921,664 bytes, which is 2,954,067,968 bytes above the unchanged build guard and 3,222,503,424 bytes above the 10 GiB hard floor. A guarded native retry can proceed; continue sampling because available space is changing independently of this task. The next build must use a new frozen run contract; v1-v4 plans and outcomes remain unchanged.

### Allocator-reclaim boundary from engine call sites

Source inspection confirms `IndexStore::close()` is not an idle-only hook. With the default `EngineService` configuration, `read_sessions` starts as `None`; indexed context and symbol-lookup requests open an uncached `ReadSessionLease`, run the query, and call `IndexStore::close()` before returning. Therefore a `malloc_trim(0)` in generic `IndexStore::close()` would run on ordinary query completion, making it a high-risk latency regression point. Read-only close drops the lease; the last `Arc<SharedStore>` release drops Rust `Collection` values, whose destructor calls native `zvec_collection_close`.

When the optional read-session cache is enabled, it retains a native read session for 60 seconds and reaps it only after the session is idle and has no outstanding lease. `EngineService::close()` also closes that cache and the model manager, but does not call `zvec_shutdown()`. These are separate lifetimes: a future reclaim experiment should target a proven idle/eviction boundary, record whether models or other workspaces remain live, and measure the next cold/warm query and indexing cost. The existing 139.8 MiB `malloc_trim` observation does not qualify a trim at the request-level close boundary.

### Source-only continuation: FTS baseline and engine-side materialization

The current FTS RocksDB baseline was rechecked against both the pinned source and persisted `OPTIONS` from the original native runtime. RocksDB 8.1.1's `OptimizeLevelStyleCompaction()` default budget is 512 MiB; its implementation sets `write_buffer_size=128 MiB` and `max_write_buffer_number=6`. `RocksdbContext::prepare_options()` calls this unconditionally before the database-wide merge-operator branch. FTS passes a null database-wide operator and supplies its operators per column family, so the later 8 MiB branch does not run. The mutable-writer and reducer `OPTIONS` files both persist 134,217,728 bytes and six buffers. The earlier 64 MiB claim based on raw RocksDB field defaults was incorrect; the controlled comparison must use current 128 MiB against the explicit 8 MiB scratch arm. No 64 MiB arm is needed for this decision.

For one FTS field, the six named ingest column families have a nominal configured capacity of 4.5 GiB at 128 MiB per CF (288 MiB at 8 MiB); the three named reducer column families have 2.25 GiB (144 MiB). These are maxima implied by options, not allocations or expected RSS. The ingest ceiling exceeds the unchanged 3.5 GiB cgroup cap, which makes observed per-CF occupancy, flush behavior and memory events essential; the cap must not be relaxed to complete an arm.

The engine also has a separate, source-confirmed per-file materialization window: `Fragments::prepare()` builds every replacement `Doc` for the file before `replace_file()` deletes old rows, preserving the encode-before-delete contract. `write_docs()` then submits references in chunks of 1,024, but this only bounds each FFI upsert call; it does not bound the already-materialized `BTreeMap<String, Vec<Doc>>`. The input `IndexedFragment` entries remain live while their FTS strings are copied into the native `Doc`, so these representations overlap until the replacement path returns. This makes temporary engine-side memory scale with the largest file's fragment/text payload, distinct from native memtable accumulation across the indexing pass. Its byte contribution has not been measured. Any candidate must preserve validation-before-delete, failed-replacement behavior and publication semantics; source inspection alone does not justify changing that ordering.

The exact engine lexical-query path for a parity check is `index_text(query)` -> `fts_query_expression(...)` -> `Fts::set_query_string(...)` -> `SearchQuery::fts("text", ...)`. The existing diagnostic example also exercises `set_match_string`, but that is not the engine path and must not be used to qualify FTS buffer settings. The next controlled native comparison is two fresh repeats each at 128 MiB and 8 MiB, balanced as `8,128,128,8`, using one exact diagnostic library, the frozen 29,335-document payload, unchanged FTS/HNSW/schema/config/cgroup limits, per-CF memtable telemetry and top-k PK/score parity in a separate read-only scope.

The preserved baseline runtime bundle's `libzvec_c_api.so` hash is `5093c7d722304b0efaa7425f206456ca902dc377d5a0ae8056f1c5c010fe763e`. Its dynamic dependencies include glibc `libc.so.6` and no dynamically linked jemalloc/tcmalloc; the ELF imports glibc `malloc`, `calloc`, `realloc`, `free`, `malloc_usable_size` and `malloc_trim`. This supports `mallinfo2` as a useful process-wide view of ordinary glibc allocations for this artifact, but does not assign bytes to owners or rule out custom/static pools and direct mappings. `heaptrack`, Valgrind, `perf`, `bpftrace`, `ltrace` and `pprof` are not available in the current PATH, so no allocation-stack profile has been produced. Per-CF RocksDB properties plus allocator/OS counters remain the available attribution path unless tooling is provisioned.

### Owned projection payload candidate

In the isolated `codex/indexing-perf-candidate-20261127` worktree, `IndexStorage::replace_file` now accepts an owned `Vec<IndexedFragment>`. The production caller moves that vector through `IndexStore::replace_file_with_graph_owned` into `Fragments::prepare`, which consumes entries one at a time. Once each native `Doc` has copied the searchable string and encoded the FP32 embedding as FP16, the source `String` and `Vec<f32>` can be dropped instead of remaining live beside every prepared `Doc` until all projections are written. The existing borrowed `IndexStore::replace_file_with_graph` remains as a compatibility wrapper for current internal callers/tests.

This preserves the current ordering: validation and full projection encoding still complete before old rows are deleted; publication markers and native write order are unchanged. It does not stream the `Doc` vector or reduce per-file native-Doc materialization, so it only targets duplicate input-payload lifetime. The candidate is source-compiled by the test build, but it has not been measured against an engine indexing workload; allocator reuse can make logical freed bytes differ from RSS reduction.

The first candidate verification used the preserved zvec library SHA `5093c7d7…fe763e` and exact Potion-runtime ONNX Runtime 1.21.0 SHA `3c8181b3…3420d`. It ran under `MemoryMax=3,758,096,384`, `MemorySwapMax=0`, `CPUQuota=200%`, `TasksMax=256`, Cargo jobs 2 and test threads 2. Results: **784 passed / 11 failed / 28 ignored**. All candidate-affected groups passed: 193 storage tests, 43 indexing-pipeline tests and 10 cgroup-resource tests. Nine `path_search` tests failed because `TMPDIR` was the main worktree's `.tmp`; fixture directories were nested below the workspace, and `find_nearest_workspace()` resolved that ancestor workspace, returning main-repository paths instead of isolated fixture paths. Two authorization tests failed with `ENOENT` in child-process grant setup; their cause is not established. These failures are recorded separately and are not reported as candidate regressions. The full suite receipt/log is under `.tmp/indexing-perf-20261127/receipts/owned-projection-test-v1/`.

This is only a memory-lifetime candidate. No end-to-end speed or peak-memory improvement is claimed until the same-workload candidate comparison and allocator/OS measurements run.

The latest read-only `df -B1 /home` check reports 13,959,921,664 bytes available, 2,954,067,968 bytes above the frozen build guard and 3,222,503,424 bytes above the 10 GiB hard floor. No disk threshold was changed and no unrelated artifact was removed.

### Native profile v2 addendum — 2026-11-28

The v7 build runner exited at the disk guard but failed to contain Ninja; the
process continued to action 1009/1082 and then exposed two missing direct
`<cstdint>` includes in the diagnostic-only RocksDB checkpoint and Zvec WAL
headers. The v8 contract was never launched and is preserved as superseded.
Resume v9 fixed process-group supervision and reached a second source error;
resume v10 built the 45,077,040-byte C API library in 149.033 seconds. The
v10 artifact SHA is `8a23cd71c211a8d7f53abe0295e684a6ee933e18e62bd4ec3daebd33a90e4401`.
`ldd -r` passed, and its 376 dynamic exports match the preserved baseline
library. Each resume contract and outcome is under
`.tmp/indexing-perf-20261127/receipts/`; v7–v9 limitations remain recorded.

The first internal profile used the canonical-main `zg` binary, Potion CPU,
the frozen v6 corpus, and only the diagnostic native library override. It
completed with 1,495 files and 23,587 entities indexed, no failed files, and
ready status. Indexed source bytes were 19,367,901; reported storage bytes were
168,899,639. Cgroup peak was 1,274,011,648 bytes, with no swap or OOM.
Engine elapsed was 36.683 s; the scan/prepare/embedding/commit/optimize counters
were 0.047/2.067/13.559/12.340/19.728 s. Embedding and commit values are
accumulated task durations that overlap, so those counters are not elapsed-time
shares and must not be added.

For the fragment collection, `CollectionImpl::optimize` took 18.605 seconds.
The serial `CreateVectorIndexTask` took 14.835 seconds; `vector.indexer.merge`
took 14.833 seconds. This profile’s main fragment task did not run meaningful
`ReduceFts`; it built the vector index for a single segment. FTS sealing and
postings conversion sit inside the 3.755-second `seal_snapshot` interval and
still lack a dedicated timer. The main optimize latency is HNSW/Proxima
dominated for this corpus, not a general claim for multi-segment compaction.

The current FTS writer options were directly logged as 134,217,728 bytes per
write buffer, six buffers, no DB-wide write-buffer size and no
`WriteBufferManager`. At a simultaneous seven-column-family sample, RocksDB
reported 473,152,733 bytes of memtables. `mallinfo2` reached 692,384,016 bytes
of live allocator blocks during upsert; after FTS close it reported
789,596,144 bytes of free arena. This confirms that RocksDB memtable occupancy
and allocator retention account for a substantial part of FTS’s memory cost.
The remaining share of the prior ~0.83 GB peak, per-document tokenization
churn, and a clean 8 MiB versus 128 MiB trade-off remain to be measured.

Timing aggregation needs one correction: `IndexStore::optimize_dirty()` runs
directories, entities, and files optimizations in separate scoped threads.
Their wall durations overlap; the files path at 1.122 seconds is the critical
path, not the sum of their three phase values. Do not sum process-wide
`std::clock()` deltas across those threads.

The cgroup-sizing candidate remains partially qualified. The prior init-only
receipt and parser tests do not establish indexing improvement or isolate
worker-count versus memory-budget effects. The owned-projection candidate also
remains unmeasured end-to-end.

Test-harness incident: the earlier full test run placed `TMPDIR` under the
repository, so authorization fixtures resolved to the real repository root.
The two failed authorization tests may have written `.zvec-grep/authorization.json`;
no pre-test copy exists. The owner asked to keep that file untouched, and it
was not read, restored, removed, or rewritten. The nine path-search failures
share the same fixture-root contamination. No rerun has been performed.

At this addendum, `/home` had 13,768,822,784 bytes free. Guard and hard-floor
values remain unchanged. The next experiment is a preregistered, balanced
8/128 MiB FTS-buffer A/B with lexical-result parity; candidate memory and
cgroup qualification follow independently.

## Continuation addendum — 2026-11-28

This addendum updates the pending items above. It does not rewrite any frozen
plan, prior outcome, or historical measurement. Current campaign state is
`PARTIAL`; only the scratch FTS experiments and the init-only host qualification
were completed in this continuation. No production runtime, index, native
library, model, gold data, or source default was changed.

### FTS write-buffer experiments

The diagnostic source, binary, Potion CPU model, dataset, cgroup envelope, and
index path are pinned in `receipts/fts-buffer-ab-v1/plan.json` and
`receipts/fts-buffer-ab-v2/plan.json`. The direct indexing workload was 1,495
files, 23,587 entities, and 19,367,901 indexed source bytes. Each run completed
with identical file/entity/source cardinality. Index storage stayed around
168.9–169.3 MB across settings.

| Experiment | FTS write buffer | Mean client wall | Mean cgroup peak | Mean process anonymous PSS | Mean cgroup CPU |
|---|---:|---:|---:|---:|---:|
| v1, balanced 8/128/128/8 MiB | 8 MiB | 57.44 s | 1,108,396,032 B (1,057 MiB) | 779,406 KiB (761 MiB) | 106.35 s |
| v1, balanced 8/128/128/8 MiB | 128 MiB | 39.93 s | 1,336,025,088 B (1,274 MiB) | 973,336 KiB (950 MiB) | 57.11 s |
| v2, balanced 128/32/32/128 MiB | 32 MiB | 53.20 s | 943,122,432 B (899 MiB) | 677,986 KiB (662 MiB) | 82.81 s |
| v2, balanced 128/32/32/128 MiB | 128 MiB | 57.37 s | 1,290,106,880 B (1,230 MiB) | 992,286 KiB (969 MiB) | 85.35 s |

The v1 8 MiB arm used about 49 CPU-seconds more than 128 MiB on average,
showed up to four simultaneous flushes and four compactions in sampled FTS
upsert checkpoints (versus two flushes and no compaction at 128 MiB), and took
30.5% longer. It is a memory-saving but speed-negative setting on this fixture.
The v2 32 MiB arm reduced mean cgroup peak by 346,984,448 bytes (331 MiB) and
mean process anonymous PSS by 314,300 KiB (307 MiB) relative to its same-session
128 MiB controls. It also reduced the simultaneous seven-CF current memtable
sample by about 306 million bytes and peak `mallinfo2.uordblks` by about 291
million bytes. The two v2 paired timing comparisons point in opposite
directions (32 MiB was 4% slower in the first pair and 18% faster in the
second); **do not claim a speedup or speed regression from that timing**. The
large reduction in measured memory was consistent across both repetitions.

In v2, the sampled maxima for concurrent flushes/compactions were two/one at
32 MiB and two/zero at 128 MiB. After FTS close, `mallinfo2` showed only about
68–69 MB in `uordblks`, while `fordblks` remained about 502 MB at 32 MiB and
814 MB at 128 MiB. This is source/runtime evidence for allocator-retained free
arena after native FTS allocations are released; it is not proof that every
free byte remained resident. At the end of these direct runs the indexing
process had exited, so the roughly 187–209 MB final cgroup current value (about
11 MB anonymous and 170–193 MB file charged) is **not** a daemon idle-memory
measurement.

All eight frozen lexical queries had exact ordered top-10 identity, score, and
trace parity across each experiment's arms; none was empty. This does not
qualify gold recall, semantic retrieval, or general lexical quality. v1's query
runner raised an `AttributeError` only in its final summary printer after all
32 query subprocesses had succeeded and `outcome.json` had been written. The v2
runner fixes that reporting bug and exits successfully. Both facts are preserved
in the receipts.

The confirmed native default remains 128 MiB per CF with six write buffers,
zero database-wide write buffer, and no `WriteBufferManager`. FTS uses per-CF
merge operators, so the native `prepare_options()` database-wide merge branch
that sets 8 MiB does not apply. The 8/32/128 MiB values were diagnostic overrides
in a patched library only. No product FTS setting was changed. A production
32 MiB policy would need an approved, supported native configuration path; do
not maintain or ship a native fork based only on this diagnostic A/B.

Evidence and hashes:

- v1: `receipts/fts-buffer-ab-v1/plan.json` SHA-256
  `b9bbd7d3e0fc8115e739a5b0d48ef5dd0e5029373702eaaa764fd0b1c59fccf9`; outcome
  SHA-256 `a8bab93ce309f373c65d9b69a46eac2492a0afda46802c6e8a5fdb6aca0f729c`;
  analysis `fts-buffer-ab-v1/analysis-v1.json` SHA-256
  `4e73258a2daee4905ee346939e81c72742215e50a5d8716cd5d0409a02a8a2cb`.
- v2: `receipts/fts-buffer-ab-v2/plan.json` SHA-256
  `115963892c661d297f4f3ba046219290080bf6a6f8d69e32e8e3651b22d0bcb2`;
  outcome SHA-256 `02ce30decdb1d4fa144b28da72e6107d374335ef53a7d309216e070768c9e448`;
  analysis `fts-buffer-ab-v2/analysis-v1.json` SHA-256
  `8108469d0092a486319bd470e40fca9c38f3c9d5c4d1c91745944bd9adc87f70`.
- Eight completed task-owned scratch index trees were content-hashed before
  removal. The manifest is
  `receipts/fts-index-artifact-manifest-v1.json` (SHA-256
  `8f2569e815873da4c434f7630ef8e929eda13c7fe5b60f87443f6e83dd061638`); the
  cleanup receipt is `receipts/fts-index-artifact-cleanup-v1.json` (SHA-256
  `5b5ef14fb8558c4930cedeff4a19d97340b8bc884d83bcc5cf85837cec754f36`). Source
  hardlink workspaces and raw logs/results remain. All eight scratch roots were
  checked to contain no `authorization.json`; the main workspace authorization
  file was not read or changed.

### Cgroup sizing and native lifecycle

Source inspection of the pinned Zvec 0.8.0 diagnostic source confirms that
`CgroupUtil` opens `/sys/fs/cgroup/cpu.max` and `/sys/fs/cgroup/memory.max`
directly. If those mount-root files do not expose a finite limit, CPU falls back
to `sysconf(_SC_NPROCESSORS_ONLN)` and memory to physical RAM. It does not
resolve `/proc/self/cgroup` membership or walk limiting ancestors. In the
observed nested 2-CPU/3.5-GiB scope, this explains why baseline native defaults
can select host-scale resource values. The isolated engine candidate resolves
membership/mounts, takes strict ancestor limits, and passes the 80% native soft
cache budget plus the effective worker count.

A direct host run of the exact isolated candidate probe (not the current main
worktree copy) observed cgroup-v2 membership with unlimited `memory.max` and
`cpu.max`, cpuset/affinity 0–19, `memory_limit_bytes=0`, and 20 workers per pool.
Native initialize/shutdown succeeded in 0.32 s, with 42 process threads and
29,100 KiB maximum RSS. This is a real unlimited host-session observation, not a
process outside cgroups and not an indexing run. The 42 threads match source:
20 query workers + 20 optimize workers + the shared-cache evictor + the probe
thread. In the earlier constrained init receipt, two workers/pool yielded six
process threads. The host probe outcome is
`receipts/cgroup-host-runtime-qual-v2/outcome.json` (SHA-256
`a9b7f8b7c293551f66c0f6dbf5e7867d6facb018d2498a57c2a2f74bd949ce29`).

`GlobalResource::initialize()` creates process-global query and optimize pools
and initializes `MemoryLimitPool`. Source callsites charge selected vector page
table/buffer and external-cache allocations to that pool; FTS RocksDB memtables
and ordinary process allocations are outside that accounting. It is a soft
cache budget, not a total RSS cap. `zvec_shutdown()` currently only clears the
initialized flag; the C API says finalization may be added later, while the Rust
wrapper documentation says shutdown releases all resources. Global pools and
the singleton memory pool therefore remain process-lifetime resources. The
engine has no `zvec_rust::shutdown()` call, which is consistent with its
process-resident service lifecycle; it would be incorrect to add shutdown at
each collection close.

The source evidence for this section is in the pinned profile tree under
`.tmp/indexing-perf-20261127/native-v0.8.0-profile-src/` and the exact
candidate source snapshot in `/tmp/zvec-grep-indexing-perf-20261127/`. The
candidate resource-module/init-caller hashes differ between that isolated
worktree and the dirty main-worktree copy. Only the isolated candidate snapshot
matches the runtime probe receipt. Neither copy has completed an indexing A/B
for worker-count or memory-budget effects.

### Engine candidate and remaining blockers

The isolated owned-projection candidate passes all affected groups in the
preserved test receipt: 193 storage, 43 indexing-pipeline, and 10 cgroup
resource tests. The previous full suite recorded 784 passed, 11 failed, and 28
ignored; the 11 failures were the known `TMPDIR` fixture-root contamination
(9 path-search tests) plus two authorization-fixture `ENOENT`s. No rerun was
performed, and `.zvec-grep/authorization.json` remains untouched. The candidate
changes the production pipeline contract internally to move the per-file
`Vec<IndexedFragment>` into `Fragments::prepare()`, which drops each FTS string
and FP32 vector as its native `Doc` is constructed. Validation and full
projection encoding still precede deletion/publication, so the existing
validate-before-delete ordering is preserved. The complete candidate source
hash set is in `receipts/owned-projection-test-v1/plan.json`. It has not been
measured end-to-end; its expected RSS benefit remains unverified and it does
not remove whole-file `Doc` materialization.

The prior native profile remains the speed reference: fragment optimize was
18.605 s with a serial 14.835 s `CreateVectorIndexTask`/Proxima merge on a
single-segment workload. Do not generalize that timing to multi-segment FTS
reduction. `malloc_trim(0)` previously reclaimed about 139.8 MiB in one
observation, but generic `IndexStore::close()` is used on ordinary query
completion, so trim-on-close is not qualified and could add request latency.

A candidate release-build plan was frozen at
`receipts/engine-candidate-build-v1/plan.json` (SHA-256
`e9b44dfe5473a2fc4a46330d70762ef9bd28009385986cd86f9be316caa8f2af`) but was
**never executed**. Its watcher reads Cargo output through a blocking pipe and
must be replaced by a file-backed/nonblocking disk sampler in a new plan; do
not run the frozen v1 plan. The candidate CLI, integrated baseline comparison,
repeated multi-workspace operations, model-eviction PSS, and post-eviction
search/index latency are all pending.

At the latest pre-documentation `df` sample, `/home` had `5,666,230,272` bytes
free. The immutable hard floor is `10,737,418,240` bytes and the abort guard is
`11,005,853,696` bytes; the floor is currently breached. Free space fell from
`12,995,420,160` bytes just after scratch-index cleanup without any campaign
build or indexing run to account for that decline. The writer is unverified and
was not inspected or signaled. For the planned release target (2.0 GB upper
budget) plus one scratch index (~169 MB) and the unchanged abort guard, restore
at least 13.5 GB free before preparing a new guarded build contract.

The 0.9-GiB idle-PSS daemon observation and the separate near-4-GiB-with-swap
observation still have different runtime identities. This campaign has not
reproduced either lifecycle in a matched baseline/candidate run. Do not assign
them a common cause from the current evidence.
