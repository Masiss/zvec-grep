# Handoff — canonical storage fingerprint 4B

**Ngày cập nhật:** 2026-12-09  
**Trạng thái:** `PARTIAL` — implementation và build có trong working tree, nhưng native-write correctness gate chưa đạt. Không coi là hoàn tất hoặc sẵn sàng merge.  
**Yêu cầu được chốt:** 4B — canonical storage fingerprint; không benchmark, không chạy Ricons, không đổi metric, không triển khai quantization, không mở lại GC design.

## 1. Quyết định và phạm vi

Lưu `input_vector_fingerprint`, `canonical_vector_fingerprint`, và `fingerprint_version` cùng fragment document/vector. Canonical digest phải được tạo tại native boundary từ prepared bytes dành cho storage; native verification đối chiếu canonical representation, không băm vector cosine đã denormalize sau fetch. Dùng row metadata và `FileIndexStatus::Indexed` làm file completion gate thay reconciliation sidecar riêng. Giữ workspace manifest, generation publication, fragment-level delta và maintenance planner. Dùng index schema version mới/rebuild tương thích; không duy trì dual-write lâu dài.

“Cùng document operation” chỉ có nghĩa metadata và vector cùng đi qua một document/upsert logic. Forward row và vector index vẫn là các component native riêng; đây **không** phải cam kết atomic transaction vật lý toàn bộ collection.

## 2. Những phần đã sửa trong working tree

### Native boundary

- `src/core/interface/index.cc`: `Index::prepare_dense_add` dùng representation từ đúng nhánh native hiện có: quantizer nếu được cấu hình, nếu không thì `reformer_->convert`, hoặc bytes input khi không cần transform. Fingerprint SHA-256 lấy từ `storage_data` sau transform; cùng prepared data/meta được chuyển cho `add_prepared_dense`.
- `src/db/index/segment/segment.cc`: thêm bước chuẩn bị/kiểm tra metadata trước WAL và ghi forward row; đường kiểm chứng yêu cầu version được hỗ trợ, input digest đủ 32 bytes, và stored digest bằng digest canonical do native vector index trả ra. Không thêm normalization riêng trong Rust/model-specific logic.
- C API/CMake/export symbols được cập nhật để expose native integrity/prepared-vector boundary; native target `zvec_c_api` đã build.

### Rust indexing/storage

- Fragment schema bổ sung binary `input_vector_fingerprint`, binary `canonical_vector_fingerprint`, và `Uint32 fingerprint_version`.
- Row preparation ghi input fingerprint cùng fragment identity/owner; reusable-vector read lấy metadata theo file, kiểm tra `Indexed` completion gate, owner, model/input fingerprint, version, canonical fingerprint, và vector readback. Sai/mất dữ liệu phải fail closed, không cấp quyền reuse.
- Pipeline/store bỏ reconciliation sidecar khỏi đường reuse; row metadata là nguồn xác thực vectors. Thứ tự completion vẫn để `Indexed` sau khi mutation/publish cần thiết hoàn thành.
- `CURRENT_INDEX_VERSION` được nâng từ `3` lên `5`; workspace manifest và generation publication vẫn giữ nguyên.
- Thêm/điều chỉnh test cho schema/row metadata, completion gate, retry, same-schema optimize/GC, và WAL recovery.

### Các đường đã giữ nguyên theo yêu cầu

- Workspace manifest và generation publication.
- Fragment-level delta và maintenance planner.
- GC design hiện tại; không đổi metric hoặc thêm quantization.
- Không xóa hay sửa source Ricons.

## 3. Đo đạc và bằng chứng đã có

### Native representation matrix — kết quả lịch sử, không phải benchmark

Artifact gốc: `/home/masis/.cache/zvec-grep/bounded-streaming-20261209/readback-row-prototype/RESULTS.md` và `native-roundtrip-matrix.log`.

- Kích thước vector: **256, 384, 512, 768, 1,024, 2,560**.
- Metric: **Cosine, IP, L2**; vector tổng hợp unit-normalized và non-unit; flush → close → reopen → fetch.
- Metadata binary tồn tại qua 18 schema được thử.
- Cosine unit vectors: fingerprint khớp **6/6**.
- Cosine non-unit: chỉ khớp **1/6**; sai ở **256, 384, 768, 1,024, 2,560**.
- IP/L2: fingerprint trước write khớp vector sau reopen **24/24** tổng hợp.
- Matrix này chứng minh không được dùng hash của FP16 input làm stored-vector fingerprint tổng quát; nó **không** chứng minh performance hay output của mọi model/backend.
- SHA-256 log matrix lịch sử: `6c96bc70c2389e4b30aef5b7662723ce7fa74a13097d726d2d16b79e3ee5f74c`.

### Dung lượng — ước tính logic, không đo thực tế

Hai digest 32-byte cộng `Uint32` version tương đương tối thiểu **68 byte logical payload/row** trước Arrow/native metadata, alignment, WAL, index và compression overhead. Với 732,907 rows, phép nhân payload đơn thuần là **49,837,676 bytes (~47.5 MiB)**. Đây **không** phải dung lượng file/segment đã đo. Không có phép đo disk delta, WAL, read/write bytes, RSS, latency hay throughput trong task này.

### Verification của implementation hiện tại

- `cmake --build .local/native/zvec-native-build --target zvec_c_api -j2`: **PASS**.
- `cargo test --manifest-path rust/Cargo.toml -p zg-engine --no-run`: **PASS**, build được unit và integration test binaries.
- `cargo fmt --manifest-path rust/Cargo.toml --all -- --check`: **PASS**.
- `git diff --check`: **PASS**.
- Test `storage::fragments::tests::native_row_fingerprints_are_atomic_and_checked_against_canonical_bytes`: **FAIL**. Ngay sau upsert, fetch metadata trả `canonical_vector_fingerprint` null. Do đó acceptance correctness chưa đạt.
- Collection schema introspection trong test xác nhận field có mặt. Probe tạm thời đặt early error trong `prepare_doc_fingerprint` không làm upsert thất bại; probe đã được gỡ. Bằng chứng hiện tại cho thấy hook chưa có hiệu lực trên write path thử nghiệm (cần phân biệt dispatch/segment schema/runtime linkage), nhưng nguyên nhân gốc **chưa xác định**.
- Vì test đầu tiên fail, các test tiếp theo cho matrix implementation, completion gate/retry, optimize/GC và WAL recovery chưa được chạy xác nhận trong lượt này. Chúng chỉ được compile bởi `--no-run`.
- Không chạy full test suite, benchmark, Ricons, hoặc test production corpus.

## 4. Build/source identity

- Root branch: `main`.
- Root HEAD: `8af37aa52ebe4715532a1f478c98f6ababf96835`.
- Native source HEAD: `8f6d600db769dcabf92f7af11a8242453b7ae5bf`.
- Cả root/native worktree còn nhiều thay đổi chưa commit; không được xem HEAD như chứa implementation. Các thay đổi tồn tại trên working tree; một số file có chỉnh sửa khác từ trước task này và đã được giữ nguyên.
- Native library vừa build: `/home/masis/src/zvec-grep/.local/native/zvec-native-build/lib/libzvec_c_api.so` — SHA-256 `a1b6d7adfb799085f4fce19297ca4aa37f1e0fe3c999e9a4bd7cbbbf8f76996e`.
- Engine test binary đã compile: `/home/masis/.cache/zvec-grep/rust-target-recovered-20261105/debug/deps/zg_engine-6342976ce84f72f0` — SHA-256 `7a62f76068f0e64e8a163004c5289e7ba584bb229e0cccdd91ce1e966de018a4`.
- Historical prototype identity/hashes vẫn ở `source-identity.txt` và `test-binary.sha256` trong artifact root nêu trên; không ghi đè chúng bằng identity của implementation mới.

## 5. Việc tiếp theo được phép trong scope này

1. Trace vì sao upsert không lưu canonical metadata dù field có trong collection schema; kiểm tra schema snapshot ở `SegmentImpl`, native dispatch từ `CollectionImpl::handle_upsert`, và thực tế runtime library được test binary load.
2. Sửa trong native boundary đã chọn (không thêm Rust normalization/model-specific logic), rồi chạy lại focused native row test cho đến khi canonical fingerprint hiện diện và native verify chấp nhận đúng bytes.
3. Chạy riêng các correctness tests đã thêm: `native_canonical_fingerprint_matrix_survives_flush_reopen`, `reusable_rows_are_hidden_until_the_indexed_completion_marker_is_published`, `committed_rows_are_searchable_before_optimize_and_optimize_preserves_results`, `first_search_recovers_interrupted_incremental_wal`; bổ sung xác nhận partial write/retry nếu test hiện tại chưa inject failure như yêu cầu.
4. Chỉ sau khi các gate correctness trên đạt mới đánh giá task đã hoàn tất. Không chạy benchmark hoặc Ricons trong bước này.

## 6. Document liên quan

- Prototype và số liệu representation: `/home/masis/.cache/zvec-grep/bounded-streaming-20261209/readback-row-prototype/RESULTS.md`.
- Matrix thô: `/home/masis/.cache/zvec-grep/bounded-streaming-20261209/readback-row-prototype/native-roundtrip-matrix.log`.
- Handoff này ghi trạng thái implementation mới, supersede mọi “Next gate” lịch sử nói rằng quyết định 4B chưa được chọn, nhưng **không** thay đổi kết quả prototype đã đo.
- Không cập nhật benchmark register/history có sẵn khác vì chúng chứa thay đổi ngoài phạm vi/đang được người dùng sửa.

---

**Handoff status: PARTIAL.** Dừng trước merge/commit; không được xóa sidecar artifacts lịch sử hay ghi đè các thay đổi working-tree không thuộc task.