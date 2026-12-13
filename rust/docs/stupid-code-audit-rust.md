# Code "ngu" trong Rust của zvec-grep: danh mục + cách làm đơn giản hơn

**Phạm vi:** `rust/crates/` tại HEAD `bc63de96` (mọi trích dẫn đã kiểm lại là vẫn đúng tại `f2fa677a` khi sửa).

> **Trạng thái sửa (2026-12-13):** đã sửa các mục 1, 2, 3, 6, 8, 9, 10, 11, 12; mục 5 sửa một phần (xem ghi chú trong mục); mục 7 sửa phần comparator/dedupe (clone ở dispatch giữ lại có lý do — xem ghi chú); tầng 3 đã hoàn thành trong các đợt tách cơ học ngày 2026-12-13 (xem đoạn trạng thái cuối mục Tầng 3). Các chỗ tài liệu gốc sai đã sửa trực tiếp tại mục tương ứng và đánh dấu “(đã sửa)”.  Chỉ liệt kê những chỗ có bằng chứng đọc trực tiếp trong code; xếp theo tỉ lệ (bằng chứng × tác động) / rủi ro. Cuối tài liệu có mục **không ngu** — những chỗ trông lãng phí nhưng thực ra là đánh đổi có chủ đích, để tránh "tối ưu" nhầm.

Tiêu chí "code ngu": code chạy đúng nhưng được thiết kế hoặc triển khai một cách không cần thiết, phức tạp, lãng phí hoặc thiếu hợp lý.

## Tầng 1 — Ngu rõ ràng, sửa an toàn

### 1. Phân loại lỗi storage bằng cách khớp chuỗi trên thông điệp lỗi

- **Bằng chứng:** `zg-engine/src/storage/zvec.rs:92-141` — `is_corruption()` và `is_unusable_index()` chuyển thông điệp thành chữ thường rồi `contains("checksum" | "corrupt" | "failed to open scalar indexer" | "jieba" | …)`. `is_unusable_index` hạ chữ **hai lần** (gọi `is_corruption` đã hạ, rồi tự hạ lại ở dòng 110). `classify_native` (dòng 510-514) gọi `error.to_string()` hai lần. `actionable_storage_error` (dòng 125-131) lại kiểm tra `contains` trên chuỗi gốc **không** hạ chữ — không nhất quán với hai hàm trên.
- Điều nghịch lý: `zvec-rust/src/error.rs:7` đã có `ErrorCode` kiểu hoá (`FailedPrecondition`, `InternalError`, …) và chính file này đã dùng nó đúng cách ở dòng 245 (`error.code == FailedPrecondition`). Tức là đường typed đã có, nhưng tầng phân loại hỏng/không-dùng-được lại đi đường chuỗi.
- **Cách đơn giản hơn:** phân loại **một lần** tại biên `native()`/`classify_native` thành một enum nội bộ (`Corrupt / Busy / Unusable / Other`) dựa trên `ErrorCode` + operation, gắn vào error report; xoá cả ba hàm khớp chuỗi ở tầng dưới. Chuỗi hiển thị cho người dùng giữ nguyên.
- **Vì sao an toàn:** điều kiện phân loại giữ nguyên, chỉ chuyển nơi tính; test hiện có ở `zvec.rs:688-727` chuyển thành test bảng trên enum.
- **(đã sửa — đề xuất gốc sai một phần)** `ErrorCode` không có variant corrupt/unusable: mọi dạng hỏng của native đều về `InternalError`, và chính comment tại `classify_native` ghi nhận exclusion cũng chỉ có ở message. Xoá khớp chuỗi để thay bằng `ErrorCode` thuần sẽ mất khả năng phân biệt. Đã sửa theo hướng giữ khớp message nhưng chỉ một lần: hạ chữ một lần dùng chung cho cả ba hàm (`is_corruption_lowered`), `actionable_storage_error` kiểm tra trên bản đã hạ chữ (trước đây nhánh `jieba/dictionary` phân biệt hoa thường — nay nhất quán), và `classify_native` dựng message từ `error.code`/`error.message` thay vì `to_string()` hai lần. Điều kiện phân loại giữ nguyên từng chữ.

### 2. Cùng một kiểu định nghĩa nhiều lần, kèm hàm chuyển đổi đồng nhất (identity)

- **Bằng chứng:** job state 4 định nghĩa trong Rust — `zg-daemon/src/job_scheduler.rs:52`, `zg-daemon-protocol/src/lib.rs:87`, `zg-transport-mcp/src/lib.rs:160` và bản private trùng lặp ngay trong cùng file ở dòng 928. `WorkspaceChange` định nghĩa giống hệt ở `zg-host-native/src/api.rs:215` và `zg-engine/src/api/index.rs:252`, rồi `zg-daemon/src/workspace_runtime.rs:1635` có `map_change()` dịch qua lại từng variant một cách máy móc. `IndexCompatibilityOutput` ở `zg-transport-mcp/src/lib.rs:1064` sao chép từng field của `IndexCompatibility` của engine kèm `From` viết tay.
- **Cách đơn giản hơn:** một định nghĩa ở crate sở hữu thấp nhất (`zg-daemon-protocol` cho job/phase; `zg-host-native` cho `WorkspaceChange` — engine đã phụ thuộc host-native nên `pub use` lại được), các tầng trên re-export hoặc derive `JsonSchema` ngay trên kiểu gốc. `map_change` và `From` đồng nhất biến mất.
- **Vì sao an toàn:** cả hai phía đều `serde(rename_all="snake_case")` nên wire format không đổi; xoá được cả lớp lỗi "quên đồng bộ một variant".
- **(đã sửa — luận cứ an toàn trong bản gốc sai)** `WorkspaceChange` phía host-native (`zg-host-native/src/api.rs:215`) **không hề có derive serde**; `JobState` của daemon và `IndexOperationState` của MCP cũng không. Chỉ bản protocol và bản private của MCP có serde. Đã thống nhất thật: thêm derive serde (đúng shape `tag="kind", content="path"`) cho kiểu ở host-native rồi engine `pub use` lại và xoá `map_change`; job state về một định nghĩa `JobViewState` ở `zg-daemon-protocol` (thêm `JsonSchema` + hai method cũ), daemon/MCP dùng alias nên mọi call site giữ nguyên tên; `IndexCompatibility` của engine thêm `JsonSchema` và được dùng thẳng ở MCP, xoá `IndexCompatibilityOutput` + `From`. Wire format giữ nguyên vì shape serde của kiểu gốc không đổi.

### 3. Bốn thuật toán chọn kết quả context sống chung bằng biến môi trường, đọc lại env trong vòng lặp

- **Bằng chứng:** `pipelines/indexed_search/context.rs:221-239` chọn thuật toán bằng 4 env (`ZVEC_RAG_QUERY_COVERAGE_SELECT`, `…_FRAGMENT_RELEVANCE`, `…_FRAGMENT_SELECT_V2`, `…_BUDGET_SELECT`), tương ứng 4 hàm `coverage_budget_select` (624), `fragment_budget_select` (548), `rag_budget_select` (690), `select_and_rank_context_items` (804). Ngân sách (item/byte budget) được parse lại ở ba nơi (536, 690, 783-791). Trong `ranking/mod.rs:117` và `:128`, cùng một env `ZVEC_RAG_RANK_RRF_ONLY` bị đọc **hai lần cho từng hit** trong vòng lặp chấm điểm.
- **Cách đơn giản hơn:** resolve toàn bộ env thành một struct `SearchTuning` **một lần** khi khởi tạo service/query, truyền xuống dưới dạng field (như `CachePolicy` đã làm trong model manager). Các thuật toán không phải mặc định chuyển xuống module feature-gate `rag-experiments` — vẫn giữ được cho benchmark, không nằm trên đường nóng của bản release.
- **Vì sao an toàn:** tên env và mặc định giữ nguyên; chỉ thay "đọc env mỗi lần" bằng "đọc một lần".
- **Đã sửa:** `SearchTuning::from_env()` resolve một lần ở điểm dispatch của `build_context_result` và truyền xuống; `fragment_budget_select`/`rag_budget_select`/`write_verified_pack` dùng tuning thay vì tự đọc env. `context_item_dedupe_key` cũng đọc env `ZVEC_RAG_FRAGMENT_FLOW` mỗi lần gọi — nay nhận cờ `fragment_flow` đã resolve. Ngân sách giữ dạng `Option` thô vì mỗi consumer có default riêng (64 cho fragment selectors, 10 cho budget select/pack) — gộp thành một default sẽ đổi hành vi. `ranking/mod.rs` đọc `ZVEC_RAG_RANK_RRF_ONLY` một lần trước vòng lặp thay vì hai lần cho từng hit. Phần feature-gate `rag-experiments` **chưa làm**: các thuật toán vẫn biên dịch trong release, chỉ không còn đọc env trên đường nóng; gate là việc riêng nên tách ra.

### 4. Validate JSON config viết tay bằng `serde_json::Value` + đọc lại file mỗi lần cần một field

- **Bằng chứng:** `zg-engine/src/config.rs:96-370` — các hàm `parse_defaults/providers/models/client/server/log/daemon` tự đi bộ trên `Map<String, Value>`, tự kiểm tra field lạ (`check_known_fields`, dòng 312), tự kiểm tra tên provider/model bằng vòng lặp byte. Đồng thời `client_mode()` (33), `server_listen()` (40), `configured_server_url()` (47), `daemon_scheduler_options()` đều gọi lại `read()` — mỗi lần là một lần đọc file + parse + validate toàn bộ cây. Trong một tiến trình khởi động, file config bị đọc và validate nhiều lần (riêng `authorization.rs:311,350` và `pipelines/indexing/service.rs:1496,1578`).
- **Cách đơn giản hơn:** một struct `GlobalConfig` derive `Deserialize` + `deny_unknown_fields`, kèm hai validator nhỏ cho tên provider/model và host loopback (đã có sẵn logic, chỉ chuyển thành hàm validate trên field đã typed). API thành `GlobalConfig::load()` một lần, các accessor đọc từ struct đã nạp.
- **Vì sao an toàn:** schema JSON trên đĩa không đổi; chỉ cần giữ nguyên mã lỗi `Invalid global config field: …` (test hiện tại kiểm tra thông điệp này).
- **Đã sửa (một phần, có chủ đích):** thêm `GlobalConfig` typed (derive `Deserialize` + `deny_unknown_fields`) deserialize từ đầu ra đã chuẩn hoá của các validator `parse_*`, và chuyển mọi consumer (`authorization`, indexing/search service, setup, `daemon_scheduler_options`, `daemon_log_options`, `client_mode`…) sang accessor typed — xoá được `config::string()` đi chuỗi và mọi lần đi bộ `Value` ở tầng consumer. Giữ nguyên lớp validator tay và đường ghi `update_at` (merge `Value` → re-validate) vì chúng sở hữu thông điệp lỗi chính xác, trim, số nguyên dạng float và việc bỏ section rỗng; viết lại validation bằng derive thuần sẽ đổi các thông điệp đó. **Không** cache cả đời tiến trình: daemon đang đọc config tươi mỗi thao tác (có thể có chủ đích cho hot-change), nên `load()` vẫn đọc mỗi lần gọi — phần lãng phí đã diệt là đi chuỗi lặp lại, không phải số lần đọc file.

### 5. Code chết được "giữ lại cho fallback" nhưng không ai gọi

- **Bằng chứng:** 10 vị trí `#[allow(dead_code)] // legacy path; retained for the non-Linux fallback` trong 5 file storage. Riêng `storage/store/mod.rs:1874-1990`: `next_gc_target`, `gc_sequential_enabled`, `optimize_one`, `optimize_dirty` — tìm toàn bộ call site chỉ thấy `next_gc_target` được test gọi (`store/tests.rs:3340-3346`); hai hàm `optimize_*` không có caller nào trong production. Chúng được biên dịch trên mọi nền tảng chứ không hề được `#[cfg]`-gate theo nền tảng nào cả.
- **Cách đơn giản hơn:** xoá (git history giữ lại đầy đủ). Nếu fallback không-Linux thực sự còn kế hoạch, gate bằng `#[cfg(not(target_os = "linux"))]` kèm caller thật — hiện tại comment và code không khớp nhau.
- **Vì sao an toàn:** code không có caller thì không thể làm mất chức năng; đây là phép trừ thuần.
- **Đã sửa (một phần — bản gốc khái quát quá rộng):** đã xoá đúng 4 hàm trong `store/mod.rs` kèm test `next_gc_target`. Hai wrapper `optimize()` trong các file storage **được giữ lại**: chúng là điểm vào tối ưu mà test dùng thật (retry semantics trong `finalize_writes_with`, arc-lifetime, concurrent optimize-vs-read) nên xoá chúng là xoá cả coverage đó, không phải phép trừ thuần. Riêng `fragments::needs_optimize` **không chết**: caller duy nhất của nó là `finalize_writes_with` vốn `#[cfg(test)]` — bản gốc liệt kê nó vào nhóm chết là sai; đã đánh dấu `#[cfg(test)]` cho khớp thực tế thay vì comment fallback.

### 6. Hệ thống graph bị tắt cứng nhưng vẫn nuôi ~2.900 dòng

- **Bằng chứng:** `storage/store/mod.rs:270` ghi rõ "Graph extraction and resolution are not enabled in this release" và `open_with_mode(…, false, …)` luôn truyền `false`; `storage/store/resolution.rs:23` dùng `cfg_attr(not(test), allow(dead_code))`. Phần production của graph (`storage/graph/`: mod 149 + pending 120 + reader 59 + schema 79 + types 54 + writer 156 = **617 dòng**) cộng test (graph/tests 1.061 + store/graph_tests 1.191) vẫn được biên dịch và bảo trì, chỉ để khẳng định "đường ghi vẫn còn nguyên". (Số dòng `store/graph_tests` đã kiểm lại: **988**, không phải 1.191 — bản gốc ghi sai; đã gate kèm dưới đây.)
- **Cách đơn giản hơn:** feature-gate `graph` (mặc định tắt): bản release không biên dịch phần này, source và test vẫn còn nguyên khi bật feature. Đừng xoá — tính năng có chủ đích giữ, chỉ là không nên trả chi phí bảo trì trên đường mặc định.
- **Đã sửa:** thêm feature `graph` (mặc định tắt) vào `zg-engine`; `storage/graph`, `store/resolution` (phần graph), `graph_tests` và các đường ghi/đọc graph trong `store/mod.rs` đều `#[cfg(feature = "graph")]`, với hành vi graph-disabled giữ nguyên khi tắt (payload graph khác rỗng vẫn bị từ chối như trước). `enumerate_symbol_declarations` không phụ thuộc graph nên ở ngoài gate. Test build tự bật feature qua dev-dependency self-reference nên coverage test graph không mất. Lưu ý `open_with_mode(..., false, ...)` trong bản gốc nói chưa đủ: `graph_enabled` là tham số thật, chỉ được cấp từ `open_with_graph` `#[cfg(test)]` — kết luận thực tế không đổi.

## Tầng 2 — Lãng phí thật, tác động nhỏ đến vừa

### 7. Clone toàn bộ ứng viên rồi mới chọn vài cái; khoá trùng lặp tính lại trong comparator

- **Bằng chứng:** `indexed_search/context.rs:220` — `flat_items()` nhân bản (`.cloned().collect()`) **toàn bộ** `ContextItem` (kèm chuỗi `content`) chỉ để đưa vào một thuật toán chọn lọc ra tối đa ~10 item / 24KB; trong khi `group_items` gốc vẫn được giữ lại để zip vào kết quả ở dòng 285. Trong `coverage_budget_select`: `item.content.to_lowercase()` tạo một String mới cho từng item (dòng 644); comparator sắp xếp gọi lại `context_item_dedupe_key()` — hàm tạo String mới — **mỗi lần so sánh** (dòng 659-664, tức O(n log n) lần cấp phát).
- **Cách đơn giản hơn:** tính `(key, coverage)` một lần vào tuple khi xây danh sách ứng viên; thuật toán chọn làm việc trên tham chiếu/index, chỉ clone đúng các item được chọn.
- **Đã sửa một phần:** comparator của `coverage_budget_select` dùng key đã tính sẵn trong tuple; `select_and_rank_context_items` dedupe bằng `HashMap` (key tính một lần/item) và xếp hạng trên index với mọi field comparator tính trước, chỉ clone item được chọn. Phần clone ở dispatch (`flat_items()`) **giữ nguyên có lý do**: `group_items` còn được dùng để dựng `group_results` ngay sau đó, nên chọn lọc không sở hữu được các item; bỏ clone ở đây phải đổi signature các selector sang tham chiếu và xử lý `clip_fragment_overlap` — hoãn, không nằm trong đợt sửa comparator/dedupe này.

### 8. `content_hash` lưu dạng chuỗi hex trong toàn bộ hệ thống

- **Bằng chứng:** `domain/source/file.rs:101` — `content_hash: Option<String>`; pipeline mã hoá hex cho từng file (`sha256_hex` trong `prepare_candidate_file`, `pipeline.rs:2224+`), so sánh chuỗi khi phân loại changed/unchanged. Trong khi cùng codebase đã có biểu diễn `[u8; 32]` ở `utils::sha256_parts` dùng cho entity fingerprint (`domain/content.rs:50`) — hai biểu diễn cùng một khái niệm.
- **Cách đơn giản hơn:** trong bộ nhớ dùng `[u8; 32]`, chỉ hex-encode ở lớp codec ghi xuống RocksDB (và decode khi đọc) — định dạng lưu trữ không đổi, so sánh hash thành so sánh mảng 32 byte thay vì chuỗi 64 ký tự.
- **Đã sửa:** `FileSnapshot.content_hash: Option<[u8; 32]>`; hex chỉ còn ở codec của files table và ở field xuất `file_sha256` của context items. Giá trị lưu không phải hex 32 byte hợp lệ khi decode sẽ thành `None` (fail-soft: file được tính là chưa có hash và rehash ở pass sau; với file Indexed thì `validate_state` vẫn từ chối như cũ).

### 9. Hai cặp hàm fuse/load gần như giống hệt nhau trong search pipeline

- **Bằng chứng:** `pipelines/indexed_search/pipeline.rs:721-733` và `:825-837` — cùng một mẫu "sort theo score giảm dần rồi tie-break theo id, gán rank = index+1", chỉ khác loại ứng viên; ngay sau đó là `load_fragment_candidates` (736) và `load_candidates` (839) cùng chữ ký/chức năng.
- **Cách đơn giản hơn:** một helper `sort_and_rank(items, key)` dùng chung; phần khác biệt duy nhất (điểm RRF tính từ trace) nằm ở bước map trước khi gọi helper.
- **Đã sửa:** helper `sort_and_rank` dùng chung cho cả hai đường fuse trong `indexed_search/pipeline/fusion.rs`.

### 10. Chờ khoá workspace bằng poll 5ms cố định tới 30 giây; hai hàm đọc record-lock giống nhau đến 90%

- **Bằng chứng:** `workspace/lock.rs:19` `RETRY_INTERVAL = 5ms`, `wait_for_retry` (dòng 117) và hai vòng lặp acquire (131, 167) — một writer chờ có thể tạo tới ~6.000 vòng `try_lock` × 3 file trong 30 giây. Trong khi cùng codebase đã làm backoff mũ ở chỗ khác (`storage/store/mod.rs:1865`: delay nhân đôi tới 100ms). Ngoài ra `zg-daemon/src/controller.rs:598` (`read_instance_record_path`) và `:617` (`read_startup_record`) là cùng một vòng "đọc file, JSON hỏng thì ngủ 10ms, thử 3 lần" viết hai bản.
- **Cách đơn giản hơn:** backoff 5ms → tối đa 100ms trong `wait_for_retry` (vẫn `tokio::select!` với tín hiệu huỷ nên độ phản hồi huỷ không đổi); gộp hai hàm đọc record thành một `read_json_with_retry<T>` dùng chung. Lưu ý poll ở đây có lý do chính đáng (cần huỷ theo `CancellationToken` và timeout) — chỉ sửa nhịp, không sửa cơ chế.
- **Đã sửa:** backoff mũ 5ms→100ms lưu trong `LockWait` (atomic millis để future vẫn `Send`). Hai hàm đọc record đã gộp thành `read_json_record<T>` với chính sách NotFound tách riêng: bản tại chỗ trước đây **khác nhau thật** (instance record: thiếu là `None` ngay; startup record: thiếu thì thử lại 3 lần rồi mới lỗi) nên helper chung bắt buộc có tham số chính sách — không thể gộp máy móc như chữ “hai bản giống hệt” ở trên. Cách trích dẫn dòng của `wait_for_retry` trong bản gốc lệch vài dòng (điểm bắt đầu thật là `lock.rs:95`).

### 11. Watcher quét tuyến tính danh sách alias cho từng sự kiện

- **Bằng chứng:** `zg-host-native/src/watcher.rs:807-820` — `registered_path_changed` lặp qua toàn bộ `aliases.directories` và `aliases.files` với `starts_with` cho mỗi path trong mỗi event.
- **Cách đơn giản hơn:** đổi chiều lập chỉ mục — với mỗi path cần kiểm tra, lần theo các thư mục cha của nó trong `HashMap` (chi phí ~độ sâu đường dẫn) thay vì quét toàn bộ alias (chi phí ~số thư mục đang watch).
- **(đã sửa — thuật toán đề xuất trong bản gốc bị ngược chiều)** Điều kiện thật là `target.starts_with(path)` với `path` là đường dẫn của event: event là tổ tiên của target đã đăng ký. Duyệt thư mục cha của path sẽ trả lời câu hỏi ngược lại. Cách đúng và rẻ hơn: các target là key của `BTreeMap` đã sắp xếp theo component, nên các key nằm dưới `path` tạo một khoảng liên tục — lấy key đầu tiên ≥ `path` trong `range()` là đủ (O(log n)). Phần `alias == path` / `aliases.contains(path)` được trả lời bằng hai tập giá trị ngược (`directory_values`, `file_values`) nuôi tại đúng ba điểm insert. Đã áp dụng cả ở `registered_path_changed` và vòng lặp tương tự trong `translated_events`.

### 12. Boilerplate "khoá bị poison thì bỏ qua" lặp lại ~60 lần

- **Bằng chứng:** mẫu `.lock().unwrap_or_else(PoisonError::into_inner)` xuất hiện khắp 22 file (`file_selection/policy.rs` 10 lần, `pipeline.rs` 12, `progress.rs` 8…), trong khi `zg-daemon/src/workspace_runtime.rs` đã có helper `lock()` riêng cho chính nó.
- **Cách đơn giản hơn:** một helper dùng chung (engine: `utils::lock_mutex`; daemon giữ nguyên bản địa phương hoặc dùng chung khi tiện). Thuần DX, không đổi ngữ nghĩa.
- **Đã sửa:** thêm `crate::utils::lock_mutex` và thay 48 site trong `zg-engine`. Tám site còn lại giữ nguyên vì không phải `Mutex::lock` (4 site `RwLock::read/write` trong `store/mod.rs`, 3 site `Condvar::wait/wait_timeout`, 1 site `Mutex::get_mut`) — helper một đường không áp được. Daemon vốn đã có helper cục bộ tương đương trong `workspace_runtime`. 

## Tầng 3 — Cấu trúc: file khổng lồ chứa nhiều trách nhiệm

| File | Dòng | Vấn đề |
|---|---|---|
| `zg-engine/src/pipelines/indexing/pipeline.rs` | 7.110 | Một file ôm: chuẩn bị candidate, embed, commit hai mode, cache reuse, backing test… |
| `zg-transport-mcp/src/lib.rs` | 3.754 | Tools + toàn bộ struct `*Output` chuyển đổi + định dạng văn bản + consent, một file |
| `zg-cli/src/lib.rs` | 3.635 | Parse args, định tuyến client mode, **logic refresh-policy của engine** (dòng 1364-1514), tests |
| `zg-cli/src/install.rs` | 3.419 | Cặp install/uninstall viết tay cho từng agent (pi, claude, codex, grok, opencode, cursor, qwen, qoder…) |

Cách làm đơn giản hơn: tách theo đường seam đã có sẵn (codec/format tách khỏi logic; output-struct sang module riêng của MCP; refresh resolution chuyển về engine như đã đề xuất ở báo cáo state-machine). Đây là refactor cơ học, không đổi hành vi — xếp cuối vì không mang lại hiệu năng, chỉ giảm chi phí sửa chữa. Riêng `install.rs`, các agent dùng cấu hình JSON server-entry có thể dùng chung một bảng descriptor (đường dẫn + cách đọc/ghi JSONC), còn agent dùng TOML/định dạng riêng giữ nguyên hàm chuyên biệt — đừng cố gộp mọi agent thành một abstraction.

**Trạng thái tầng 3 (2026-12-13):** khoảng “1364-1514” cho refresh-policy là phóng đại — `finalize_refresh` chỉ khoảng 9 dòng (1364-1372) và `context_refresh_policy` khoảng 1401-1417 tại HEAD audit; phần còn lại của khoảng là `resolve_client_mode`/`validate_query`/`query_plan`. Hai hàm refresh đã tách sang module riêng `zg-cli/src/refresh.rs` (API công khai `zg_cli::finalize_refresh` giữ nguyên qua re-export); không chuyển về engine vì `ClientMode` là khái niệm của CLI. Các file còn lại (`pipelines/indexing/pipeline.rs`, `zg-transport-mcp/src/lib.rs`, `zg-cli/src/install.rs`) **hoãn** ở thời điểm ghi đoạn này.

**Trạng thái tầng 3 cuối ngày (2026-12-13):** phần hoãn trên đã làm xong bằng các đợt tách cơ học thuần (không đổi hành vi; `cargo check --workspace` sạch 0/0 và test các vùng đã chạm xanh sau mỗi đợt). Kết quả đo cuối: production >600 dòng còn đúng một file — `pipelines/indexing/pipeline.rs` (1.017, coordinator của indexing pass, giữ nguyên có chủ đích); mọi file production khác ≤600 (lớn nhất tiếp theo: `zvec-rust/src/doc.rs` 600, `zg/src/main.rs` 597). Các cụm đã tách gồm maintenance/store impl, MCP lib thành 6 module, CLI lib/install core, workspace_runtime, service, prepare/embed+reuse, watcher planning/watch-loop, lexical sink/search, code arena/adapter/walk/script-blocks, fragments write/read/maintenance, ba backend model (session/pool/http), zvec-rust Collection/query/schema params, api inline modules — và toàn bộ test inline >350 dòng đã chuyển ra named `tests.rs`. Ngưỡng đóng: 600 (xem `PLAN.md` mục closure).

## Những chỗ **không** ngu (đừng "tối ưu" nhầm)

- **`clean_scan.rs` re-hash toàn bộ byte mỗi lần hit** — trông lãng phí nhưng có chủ đích: file đầu module ghi rõ đánh đổi này, có giới hạn (20.000 entries / 64MB), và có test chứng minh nó bắt được rewrite cùng-kích-thước-khôi-phục-mtime (`clean_scan.rs:701`) — thứ mà fingerprint theo metadata sẽ sót.
- **`freshness_probe.rs`** — ngược lại, đây là thiết kế tốt: digest metadata ở thời điểm publish để query chỉ cần stat-walk, sai lệch thì rơi về đường đầy đủ. Nên coi là mẫu để nhân rộng.
- **Poll khoá 5ms và poll daemon-ready 50ms** — có lý do (huỷ được, có deadline, và `wait_until_ready` chỉ chạy lúc khởi động tối đa 10 giây). Chỉ nên thêm backoff (mục 10), không nên đổi sang cơ chế phức tạp hơn.
- **`secret_fingerprint` bằng `DefaultHasher`** (`manager.rs:624`) — đã kiểm chứng thực nghiệm: `DefaultHasher::new()` cho kết quả xác định giữa các lần gọi trong cùng phiên bản rustc hiện tại, và fingerprint chỉ dùng làm khoá cache trong bộ nhớ nên yêu cầu duy nhất là phân biệt được hai secret khác nhau. Không phải bug.

## Liên quan

- `rust/docs/implicit-state-machines-rust.md` — báo cáo máy trạng thái (mục 9/15/16 ở đó trùng với các mục 2, 3 ở đây về job state, consent và refresh policy).
- `rust/docs/store-maintenance-state-20261210.md`, `rust/docs/daemon-job-state-20261210.md` — các bảng chuyển đổi mẫu mực nên nhân rộng khi sửa các mục trên.
