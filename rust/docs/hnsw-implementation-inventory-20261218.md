# HNSW implementation inventory — 2026-12-18

## Mục đích và phạm vi

Tài liệu này kiểm kê implementation HNSW trong `core/algorithm/hnsw/` và các boundary liên quan của repository `zvec-exp-parse`. Nội dung được tổng hợp từ frozen source snapshot đã audit, kết hợp bằng chứng lịch sử có ghi rõ nguồn. Đây là tài liệu inventory/review, không phải thay đổi production source hay patch series.

- Repository: `/home/masis/src/zvec-exp-parse`
- Branch / HEAD tại thời điểm audit: `exp/parse-20261214` / `474bb4c8f66cb02103bcfcc2d801c2eca4e35af9`
- Native upstream pin: `8f6d600db769dcabf92f7af11a8242453b7ae5bf`
- Patch series: 84 patch files trong `native/patches/`, đến `0088-hnsw-bulk-builder-t0-profile.patch` (untracked tại thời điểm audit)
- Frozen review source: `/tmp/opencode/audit-hnsw/frozen/src`, khớp byte-for-byte với `rebuild-source/src` tại thời điểm chụp
- Không có test tree trong frozen snapshot; kết quả test/sanitizer được trích từ historical receipts và không được chạy lại trong lần inventory này
- Không bao gồm các biến thể riêng `hnsw_rabitq`, `hnsw_sparse`, hoặc các index khác như Flat, IVF, DiskAnn, Vamana

## Tóm tắt kiến trúc

```text
Rust/C API / DB layer
        │
        ▼
HNSWIndex (core/interface/indexes/hnsw_index.cc)
  ├─ HNSWIndexParam / HNSWQueryParam
  ├─ create_streamer / merge / _prepare_for_search
  ▼
HnswStreamer (hnsw_streamer.cc, hnsw_streamer_bulk.cc)
  ├─ entity lifecycle: open / flush / close / dump / clone
  ├─ HnswAlgorithm (incremental add + query)
  └─ HnswBulkGraphBuilder (offline bulk graph construction)
        │
        ▼
HnswStreamerEntity (+ storage-mode subclasses)
  ├─ Mmap / BufferPool / Contiguous / External
  ├─ chunk storage + neighbor access + locking
  ▼
ChunkBroker + persisted HNSW graph chunks

Query support:
  HnswContext + HnswAlgorithm + HnswDistCalculator
  VisitFilter (Bloom / BitMap / ByteMap) + BlockHeap
```

## 1. Inventory file và module

### 1.1 Interface và boundary

| File | Vai trò |
|---|---|
| `core/interface/indexes/hnsw_index.cc` | `HNSWIndex`: tạo streamer, search, merge, bulk eligibility/fallback, `_prepare_for_search` |
| `include/zvec/core/interface/index_param.h` | `HNSWIndexParam`, `HNSWQueryParam`, các default field |
| `include/zvec/core/interface/constants.h` | `kDefaultHnswEfConstruction=500`, `kDefaultHnswNeighborCnt=50`, `kDefaultHnswEfSearch=300`, prefetch defaults |
| `include/zvec/db/index_params.h` | DB-level `HnswIndexParams` (chỉ có `m`, `ef_construction`; không có bulk flag) |
| `include/zvec/db/query_params.h` | DB query params, `ef_search` |
| `db/index/column/vector_column/engine_helper.hpp` | Nối query param vào engine context, default HNSW query settings |
| `db/index/column/vector_column/vector_column_indexer.cc` | Forward merge xuống index HNSW |
| `db/index/segment/segment_helper.cc` | Đường ingestion/segment sang index |
| `db/collection.cc` | Optimize/seal, fresh-staging publication, rollover coordination |
| `db/index/common/manifest/manifest_codec.cc` | Encode/decode persisted index metadata (`EncodeHnsw`/`DecodeHnsw`; không serialize `enable_bulk_build`) |
| `binding/c/c_api.cc` | C API đặt HNSW `m`/`ef_construction`, query `ef_search`; không expose bulk toggle |
| `core/interface/index_param.cc` | JSON serialize/deserialize của core `HNSWIndexParam` |
| `core/interface/index.cc` | Generic merge fallback path |

### 1.2 Streamer, context, algorithm

| File | Dòng | Vai trò |
|---|---:|---|
| `hnsw_streamer.h` | 331 | `HnswStreamer`: lifecycle, context/algorithm/entity setup, merge entry |
| `hnsw_streamer.cc` | 1.253 | Chọn storage-mode entity, open/close/flush/dump, context binding, distance space |
| `hnsw_streamer_bulk.cc` | 142 | Bulk build orchestration, layout/eligibility validation |
| `hnsw_context.h` | 705 | `HnswContext`: query state, scratch, top-k, visit filter, level/entry state |
| `hnsw_context.cc` | 319 | Khởi tạo/update context, probability update, visit filter reinit |
| `hnsw_algorithm.h` | 207 | `HnswAlgorithmBase`, `HnswAlgorithm`, RNG level generation |
| `hnsw_algorithm.cc` | 1.271 | Add/update neighbor links, search traversal, pruned/dual-heap paths, locking |
| `hnsw_dist_calculator.h` | 321 | Distance functions cho metric/vector type |
| `hnsw_params.h` | 122 | Proxima-style parameter names cho builder/searcher/streamer/reducer |

### 1.3 Entity, graph format, chunk storage

| File | Dòng | Vai trò |
|---|---:|---|
| `hnsw_entity.h` | 607 | `HNSWHeader`, `GraphHeader`, `HnswHeader`, `NeighborsHeader`, `NeighborsT`, metadata bitfields, `HnswEntity` |
| `hnsw_entity.cc` | 367 | Implement graph/entity base methods |
| `hnsw_streamer_entity.h` | 1.284 | Entity cơ sở + 4 subclass storage mode: Mmap, BufferPool, Contiguous, External |
| `hnsw_streamer_entity.cc` | 1.279 | Chunk allocation/open/flush, neighbor/vector/key reads, locking, clone, abnormal-close doc-count repair |
| `hnsw_chunk.h` | 153 | `ChunkBroker`, chunk type enum, segment metadata |
| `hnsw_chunk.cc` | 219 | Chunk open/alloc/load/flush/CRC |
| `hnsw_index_hash.h` | 226 | Hash/key mapping helpers |
| `hnsw_index_provider.h` | 133 | Provider abstraction lấy dữ liệu nguồn cho bulk build |

Tổng cộng 25 file trong `core/algorithm/hnsw/`: **10.485 dòng**.

### 1.4 Bulk graph builder

| File | Dòng | Vai trò |
|---|---:|---|
| `hnsw_bulk_graph_builder.h` | 74 | Public bulk-builder interface |
| `hnsw_bulk_graph_builder_impl.h` | 244 | Shared constants/structs (`Candidate`, `IdSet`, `Scratch`, `Counts`), degree budget, parallel helpers |
| `hnsw_bulk_graph_builder.cc` | 377 | Orchestration: ensure vectors, build L0/upper, reachability repair, L0 repair, stats/log |
| `hnsw_bulk_graph_level0.cc` | 369 | Medoid cells, candidate gather/cap, pruning, relaxed fill, global links, parallel writes |
| `hnsw_bulk_graph_upper.cc` | 200 | Upper-level sampling, candidate pool, pruning, fill, upper repair |

### 1.5 Query utilities và diagnostics

| File | Vai trò |
|---|---|
| `core/utility/visit_filter.h` | `VisitBloomFilter`, `VisitBitMap`, `VisitByteMap`, `VisitFilter`, `test_and_set`, epoch clear, bounded Bloom hash-offset init |
| `core/utility/block_heap.cc/.h` | Top-k heap, AVX2/scalar filtering, `nth_element` + sort, tail merge |
| `core/utility/buffer_storage.cc` | BufferPool pin/read/eviction, borrowed batch reads |
| `hnsw_t0.h` | T0-only stage/counter instrumentation; compile-time no-op nếu không bật `ZVEC_HNSW_T0` |

## 2. Data model và persistence

### 2.1 Graph metadata

- `GraphHeader`: `doc_count`, `vector_size`, `node_size`, `l0_neighbor_count`, `prune_type`, `prune_neighbor_count`, `ef_construction`, `min_neighbor_count`, `options`.
- `HnswHeader`: `upper_neighbor_count`, `scaling_factor`, `max_level`, `entry_point`, `revision`.
- `HNSWHeader`: gồm `GraphHeader + HnswHeader`.
- Chunk types trong `ChunkBroker`:
  - `CHUNK_TYPE_HEADER = 1`
  - `CHUNK_TYPE_META = 2`
  - `CHUNK_TYPE_NODE = 3`
  - `CHUNK_TYPE_UPPER_NEIGHBOR = 4`
  - `CHUNK_TYPE_NEIGHBOR_INDEX = 5`
  - `CHUNK_TYPE_SPARSE_NODE = 6`
  - `CHUNK_TYPE_NEIGHBOR_DIST = 7`
- Segment ID format: `HnswT{type}S{seq}`.

### 2.2 Neighbor representation

- Level 0 neighbor layout dùng metadata `GraphNeighborMeta`: **48-bit offset + 16-bit neighbor count**.
- Upper neighbor layout dùng `HnswNeighborMeta`: **48-bit offset + 16-bit level**.
- `NeighborsT<MemBlockType>` cho phép specialization compile-time theo storage mode:
  - `MmapMemoryBlock`: pointer-based read, không construct `IndexStorage::MemoryBlock`.
  - `BufferPoolMemoryBlock`: borrowed/pinned batch read qua BufferPool.

### 2.3 Storage modes

| Mode | Entity class | Đặc điểm |
|---|---|---|
| `kMmap` | `HnswMmapStreamerEntity` | mmap chunk, fast pointer read |
| `kBufferPool` | `HnswBufferPoolStreamerEntity` | paged/cache reads, borrowed batch pinning, single-node query path |
| `kContiguous` | `HnswContiguousStreamerEntity` | build contiguous memory từ node chunks; query fast path dùng chung logic với mmap |
| `kExternal` | `HnswExternalStreamerEntity` | vector prefix được tách external; external vector path |

### 2.4 Persistence và lifecycle

- Snapshot không thay đổi persisted graph format so với baseline; bulk build ghi đè/ghi trực tiếp lên entity output.
- Không có completion marker cho bulk build; `open()` sửa `doc_cnt` theo chunk geometry nếu mismatch.
- `check_hnsw_index` kiểm tra metadata/entry point/chunk tồn tại nhưng không kiểm tra đầy đủ reachability/adjacency completeness.
- Publication qua temporary segment + fresh staging giảm thiểu exposure; abnormal-close/mid-build crash vẫn là residual risk.
- Copies/clones chia sẻ chunk arrays/read-only state với lock/atomic ready-count bảo vệ.

## 3. Parameters và hằng số

### 3.1 Params chính

| Tham số | Mặc định | Nơi đặt |
|---|---:|---|
| `m` | 50 | `HNSWIndexParam` |
| `ef_construction` | 500 | `HNSWIndexParam` |
| `ef_search` | 300 | `HNSWQueryParam` |
| `prefetch_offset` | 8 | `HNSWQueryParam` |
| `prefetch_lines` | 0 | `HNSWQueryParam` |
| `use_contiguous_memory` | `false` | `HNSWIndexParam` |
| `enable_bulk_build` | `false` | core `HNSWIndexParam`; env `ZVEC_HNSW_BULK_BUILD` override |
| `scaling_factor` | 50 | streamer/entity upper-level sampling |

### 3.2 Bulk builder constants/ngưỡng

- Medoid cell: **128 node/cell**, tối đa **512 cell**, **8 probe**.
- Candidate caps: `kGraphCandidateCap = 2048`; upper exact cap **4096**, large-sample cap **1024**.
- Degree budgets derived từ M:
  - Local target: `upper_max_neighbors * 24 / 25`
  - Global links: `max(1, upper_max_neighbors / 12)`
  - Với M=50: L0 **48 local + 4 global**, upper **46 local + 4 global**.
- Relaxed diversity fill: alpha **0.5** và **0.25**.
- Query frontier batch: **4 node** trong mmap/contiguous fast path.
- `VisitByteMap::clear()` là epoch bump.
- Bloom hash-offset retry giới hạn **32 lần**.

### 3.3 Config reachability

- Core C++ params/JSON có `enable_bulk_build`.
- DB `HnswIndexParams`, manifest codec, C API, safe Rust API **không có** bulk toggle.
- Production Rust path (`zg-engine`) hiện tạo HNSW với `m=50`, `ef_construction=500`.
- Production Rust query (`embedding_query`) không set HNSW query params → rơi về `ef_search=300`.

## 4. Luồng thực thi chính

### 4.1 Merge / bulk build

```text
HNSWIndex::merge
  ├─ enable_bulk_build? (param hoặc env)
  │    false ──► Index::merge generic fallback
  ├─ kiểm tra storage/metric/layout/no quantizer
  │    không đạt ──► fallback
  └─ HnswStreamer::bulk_build_from_providers
       ├─ kiểm tra output rỗng, layout, provider, doc limit
       ├─ Add vectors/levels (giữ graph=0)
       ├─ HnswBulkGraphBuilder::Build
       │    ├─ ensure vectors
       │    ├─ Level 0:
       │    │    medoid assignment → candidate gather/cap
       │    │    prune + diversity fill → global links
       │    │    parallel neighbor writes
       │    ├─ Upper levels:
       │    │    sample → candidates → prune/fill
       │    ├─ reachability repair (seeded BFS, tối đa 4 pass)
       │    ├─ per-level repair
       │    └─ stats/log
       └─ NotImplemented? ──► Index::merge fallback
```

- Một số shortcut xây dựng đã thử và bị reject vì recall gate: random cap 512/768, exact-sort prefix 512, stratified cap 512, exact Cauchy-bound pruning (0 certified skips), bỏ global links, budget quá aggressive.
- Topology reuse từ source graph chưa được implement/pursue vì 13 provider trong E2E thực tế đều `graph=0`.

### 4.2 Query

```text
Prepare:
  HNSWIndex::_prepare_for_search
    ├─ validate ef_search 1..2048
    ├─ set group/topk/filter/fetch_vector
    └─ streamer create_context → HnswContext

Search:
  HnswAlgorithm::search
    ├─ entry-point/upper-level traversal
    ├─ filter active hoặc upper level?
    │    ├─ có filter / dual-heap path
    │    └─ xem xét entry expansion / dual heap
    └─ level-0 fast paths:
         ├─ mmap/contiguous:
         │    fast_search_neighbors + frontier batch ≤4
         │    fused test_and_set + batch_dist + BlockHeap push
         ├─ BufferPool:
         │    fast_search_neighbors_buffer (1 node/iteration)
         └─ fallback / filtered:
              dual_heap_search_neighbors (1 node/iteration)
```

- Fast path dùng context-owned scratch và batch distance để giảm số batch call.
- Filtered query và upper-level traversal vẫn dùng dual-heap path với visited check riêng.

### 4.3 Persistence / open / clone

- `HnswStreamer::open`: mở `ChunkBroker`, chọn entity type, load header/chunks, khởi tạo algorithm/context bindings.
- `flush`: ghi header/neighbor/dirty state qua chunk broker.
- `dump`: xuất graph state/segments.
- `clone`: clone entity/context state; chunk arrays được chia sẻ an toàn giữa bản gốc/clone.
- `cleanup`/close dọn storage resources; abnormal-close sửa doc count theo geometry.

## 5. Concurrency và safety inventory

### Cơ chế đang có

- Atomic ready-count/pointer publication cho chunk arrays.
- Per-stripe `std::shared_mutex` cho adjacency read/write.
- Mutex bảo vệ header flush, entry-point update, chunk state.
- BufferPool page pinning với borrowed immutable reads; scratch per-thread/per-context.
- Fused `VisitFilter::test_and_set` cho Bloom/BitMap/ByteMap.
- Epoch bump cho `VisitByteMap::clear`.
- Context clone/copy ownership cho search state.
- RNG `mt_` seed clock mặc định; test seed qua `ZVEC_HNSW_TEST_SEED` để deterministic replay.
- `get_random_level()` có mutex/spin lock — bị gọi per-document trong bulk loop dù bulk ingestion single-threaded.

### Đã fix trong snapshot

- `HnswContext::update_visit_filter_param`: cập nhật `negative_probability_` trước khi reinit visited filter.
- Bloom hash-offset init: bounded retry thay vì vòng lặp vô hạn trên graph nhỏ/rỗng.

### Residual risk đã ghi nhận

- Không có bulk-build completion marker/open-time graph completeness validation.
- Bằng chứng recall/p95 chủ yếu từ synthetic 65.536-vector corpus, seed 42, exact top-100; E2E thực tế chỉ smoke query hits.
- Production default `ef_search=300` chưa được đo tương đương các benchmark ef 50/100/200/500.
- BufferPool/filtered/upper path chưa có frontier batching; tác động latency chưa được đo trong snapshot.
- T0 counters chỉ là diagnostic/structural metrics, không phải clean wall-clock attribution; bản thân T0 scope thêm overhead.
- Sanitizer/ASan không được chạy lại trong audit này; kết luận TSan/fault-injection dựa trên historical receipts.

## 6. Checklist trạng thái

Nhãn bằng chứng:

- **Source-confirmed**: đọc trực tiếp trong frozen source.
- **Historical receipt**: có receipt lịch sử nhưng không chạy lại trong lần inventory này.
- **Unverified**: cơ chế/rủi ro đã thấy trong source nhưng tác động chưa được đo.
- **Rejected / Frozen**: đã thử hoặc kết luận không nên tiếp tục ở thời điểm audit.

| Hạng mục | Trạng thái | Bằng chứng / ghi chú |
|---|---|---|
| Bulk builder offline, default-off, generic fallback | Source-confirmed | `HNSWIndex::merge`, `HnswStreamer::bulk_build_from_providers` |
| M-derived degree budget (48+4 L0, 46+4 upper tại M=50) | Source-confirmed | `hnsw_bulk_graph_builder_impl.h` |
| Diversity-aware relaxed fill L0/upper | Source-confirmed | `hnsw_bulk_graph_level0.cc`, `hnsw_bulk_graph_upper.cc` |
| Fused visit `test_and_set` | Source-confirmed | `visit_filter.h`, `hnsw_algorithm.cc` |
| Frontier batch 4 cho mmap/contiguous fast path | Source-confirmed | `hnsw_algorithm.cc` |
| Context probability update fix | Source-confirmed / Historical receipt | Patch `0066`, `hnsw_context.cc`; gtest lịch sử 5/5 |
| Bounded Bloom hash-offset retry | Source-confirmed / Historical receipt | Patch `0069`, `visit_filter.h` |
| Chunk/neighbor concurrency hardening | Source-confirmed / Historical receipt | Atomic ready counts, striped locks; TSan lịch sử 0 cảnh báo trên các case đã chạy |
| BufferPool borrowed batch reads | Source-confirmed | `buffer_storage.cc`, `hnsw_streamer_entity.h` |
| T0 diagnostic hooks no-op khi không bật compile flag | Source-confirmed | `hnsw_t0.h` |
| Bulk toggle chỉ qua native param/env, không có DB/C/Rust config | Source-confirmed | DB params, manifest codec, C API, Rust API không có field |
| Bulk build không có persisted completion marker | Source-confirmed | Ghi trực tiếp output entity; open chỉ reconcile `doc_count` |
| Open-time graph completeness validation chưa có | Source-confirmed | `check_hnsw_index` không kiểm tra đầy đủ adjacency/reachability |
| Production query path dùng default `ef_search=300`, khác benchmark ef 50–500 | Source-confirmed | `embedding_query` không gọi `set_hnsw_params` |
| BufferPool/filtered/upper path thiếu frontier batching | Source-confirmed / Unverified impact | `fast_search_neighbors_buffer`, `dual_heap_search_neighbors` |
| Validated recall/p95 trên nhiều corpus thực tế | Unverified / thiếu bằng chứng | Chỉ có synthetic fixed corpus và smoke E2E |
| Mid-build crash/reopen validation ở mọi phase | Unverified / thiếu bằng chứng | Fresh-staging giảm thiểu nhưng không thay thế fault injection giữa các phase graph write |
| Per-document RNG mutex trong bulk loop | Source-confirmed | `get_random_level()` acquisition trong bulk ingestion single-threaded |
| BlockHeap tail-merge invariant | Source-confirmed review, không có sanitizer proof | Isolated diagnostic không reproduce lỗi; ASan không đủ tin cậy |
| Random reservoir cap 512/768 | Rejected | Recall gate fail |
| Exact-sort prefix 512 | Rejected | Recall gate fail |
| Stratified cap 512 | Rejected | Recall gate fail |
| Exact Cauchy-bound pruning | Rejected | 0 certified skips trên workload đã test |
| Bỏ random global links | Rejected | Recall gate fail |
| Aggressive local budget | Rejected | Recall gate fail |
| Topology reuse từ source HNSW graphs | Frozen / chưa có workload | 13 provider thực tế đều `graph=0`; chưa chứng minh lợi ích |
| Broad bulk-algorithm/pruning/topology research | Frozen | Freeze cho đến khi có multi-generation compaction corpus với graph-bearing HNSW providers |

## 7. Historical validation snapshot

Các mốc dưới đây là historical receipts, không phải kết quả chạy lại trong lần inventory này:

- Final6 release SDK SHA-256: `bba79b3fffbee7496997e816c8fbb36dbf9c085b95c2613a93ae4d0c4ba951b5`.
- Final6 TSan SDK SHA-256: `88a80a691b2f60be36336dfda8952aa54181c935371504aada66c19edd619f1f`.
- C API/fault/publish suite final6: 85/85 fallback và 85/85 bulk-enabled.
- TSan final6: 0 warnings trên các bulk-build và concurrent-query cases đã chạy.
- Context regression tests: 5/5 pass trong historical receipt.
- Full-pipeline HIS_EMR E2E: 13.911 files / 398.412 entities / 0 failed; query smoke hits=10, empty=0. Đây là smoke-level query evidence, không phải recall/p95 gate.
- Synthetic recall benchmark: 65.536 vectors FP16 cosine 256d, seed 42, exact top-100.

## 8. Kết luận inventory

1. Implementation HNSW hiện tại có nền tảng concurrency/persistence khá vững cho workload hẹp dense FP16 cosine 256d, M=50, efConstruction=500.
2. Bulk construction đã được chứng minh trên synthetic workload và historical E2E, nhưng production exposure còn thiếu: config không đến được DB/Rust API, không có completion marker, và validation thực tế chưa rộng.
3. Các cơ chế query optimization đã có (M-derived degree, relaxed fill, fused visited, frontier batch) cho thấy cải thiện thực nghiệm trên workload cố định, nhưng chưa chứng minh general production recall/p95, đặc biệt ở default `ef_search=300`.
4. Hướng research bulk construction/topology reuse hiện không còn justified trên dữ liệu hiện có; nên freeze broad research và chỉ mở lại nếu có corpus multi-generation compaction thực tế với graph-bearing HNSW providers.
