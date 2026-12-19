# Pipeline v2 — kế hoạch RAG và graph mã nguồn

> **Project knowledge — RAG design/research evidence (not standalone canonical specification).** This document records ZVEC-GREP work accumulated during development; it is not obsolete merely because dated. Current canonical contracts are in [`PRODUCT.md`](../../PRODUCT.md), [`ARCHITECTURE.md`](../../ARCHITECTURE.md), [`ENGINEERING.md`](../../ENGINEERING.md), [`docs/specifications/`](../../docs/specifications/README.md), and product-wide [`docs/decisions/`](../../docs/decisions/README.md). Specific proposals/statuses/paths here may be dated or superseded by later decisions/current source; technical rationale, constraints, measurements, and rejected approaches remain project knowledge and may be cited by canonical specs.

**2026-12-13 · Thiết kế đề xuất trên `main@f2fa677a` · Chưa đo trên bản này.**
[Phạm vi sản phẩm](README.md) · [Spec](11-PRODUCT-ARCHITECTURE-SPEC.md) · [ADR](adr/README.md) · [Pilot HRM2.0](hrm2-pilot.md)

**Làm RAG trước khi bật graph.** Dùng index hiện tại để tìm đúng file và khai báo bằng tên, đường dẫn và FTS. Chỉ đọc thêm nguồn khi cần chứng minh một quan hệ. Graph đề xuất nơi cần đọc; bằng chứng vẫn là đoạn source đã kiểm tra. Agent bên ngoài tổng hợp câu trả lời. Không tăng model, worker, độ sâu recall hoặc ngân sách để bù cho thuật toán.

Đây là thứ tự triển khai hiện hành, thay cho thứ tự thử nghiệm trong các plan tháng 11. Các mục R0–R6 bên dưới giữ yêu cầu của pilot, không phải báo cáo tiến độ. Không đổi default search, public API, định dạng index, native SDK hoặc chạy lại benchmark theo tài liệu này.

**Đọc nhanh:** §1.1 kiểm tương thích → §1.2 thuật toán RAG → §1.3 thuật toán graph → §1.4 thứ tự PR → [§1.5 các nhánh và gate](#decision-gates) → §9 trần tài nguyên.

## 1. Đường triển khai trên main

### 1.1. Cái gì dùng lại được?

| Điểm đã đối chiếu trong `rust/crates/zg-engine/src/` | Hệ quả cho Pipeline v2 |
|---|---|
| [Indexing](../../rust/crates/zg-engine/src/pipelines/indexing/pipeline.rs) băm **bytes gốc**, decode text, tạo [EntityId](../../rust/crates/zg-engine/src/domain/entity.rs) từ FileId, content và range; có reuse vector theo fragment. | Dùng lại file record, metadata symbol, entity/fragment và SHA-256 đã có. Không dựng bản sao của index lexical/vector. Không dùng vector tái sử dụng, FileId hay EntityId làm định danh bền qua lần build khác. |
| [Index service](../../rust/crates/zg-engine/src/pipelines/indexing/service.rs) có cả update và publish build; [manifest](../../rust/crates/zg-engine/src/workspace/manifest.rs) có `storage_generation`. | Đọc qua session của engine. Generation không tự chứng minh mọi file còn đúng sau incremental update. Không lấy thời điểm HNSW build xong, mtime hay `graph.sqlite` tồn tại làm tín hiệu publish. |
| [Query service](../../rust/crates/zg-engine/src/pipelines/indexed_search/service.rs) bỏ qua model trong `query_models` nếu không dùng vector; [recall](../../rust/crates/zg-engine/src/pipelines/indexed_search/pipeline.rs) có `SearchRouteMode::Fts`. [Evidence API](../../rust/crates/zg-engine/src/api/evidence.rs) đã có `assemble` và `revalidate`. | Nối candidate → yêu cầu byte range → validator thật. Không coi context preview hay `ZVEC_RAG_*` dump là pack đã xác thực. Phải đo riêng truy vấn không embedding và chi phí build index vốn có. |
| [Extractor](../../rust/crates/zg-engine/src/extraction/service.rs) trả `graph: None`; pipeline chuyển `FileGraphResult` qua cả commit đơn và bulk. [Store](../../rust/crates/zg-engine/src/storage/store/mod.rs) tắt graph khi mở bình thường. [Reader](../../rust/crates/zg-engine/src/storage/graph/reader.rs) chỉ build [trong test](../../rust/crates/zg-engine/src/storage/graph/mod.rs), lấy hết một hop theo thứ tự ghi. | Có hạ tầng, **chưa có graph truy vấn được trong sản phẩm**. Không chỉ bật cờ, không dùng reader không giới hạn rồi `take()` trong RAM. [C# và SQL facts](../../rust/crates/zg-engine/src/extraction/tests/rag_candidate/mod.rs) là prototype test, chưa phải producer. |
| [HNSW của fragments](../../rust/crates/zg-engine/src/storage/fragments/mod.rs) lập chỉ mục vector; [kiểu cạnh](../../rust/crates/zg-engine/src/domain/graph.rs) gồm `Contains`, `Calls`, `Imports`, `Extends`, `Implements`. | Hai graph khác mục đích. Láng giềng vector không chứng minh cuộc gọi, luồng dữ liệu hay SQL write. Không nhét quan hệ EF/SQL vào `Calls` hoặc đổi schema ngầm. |

**Điểm nghẽn cần kiểm tra ngay:** [`enumerate_symbol_declarations`](../../rust/crates/zg-engine/src/storage/store/resolution.rs) gọi `find_symbol_entity_ids(name, None)`, lấy metadata rồi sort trước khi cắt trang. `limit=8` không có nghĩa chỉ đọc 8 khai báo. P0 cần fixture tên phổ biến và đếm ID/row thực lấy. P1 chỉ dùng lookup này nếu giới hạn được công việc tại nguồn; nếu không, giữ FTS có scope và báo chưa xác nhận duy nhất.

**Không merge cả nhánh nghiên cứu.** `work/rag-g1-main-20261203@e783d594` và ba nhánh `work/codegraph-{explore,freshness,symbol-graph}-20261203@481721d2` đã là tổ tiên của `main`, không phải bản graph chờ merge ([quyết định cũ](../../HANDOFF-20261202-ENGINE-MERGE.md)). `work/recover-rag-evidence-20261126` local ở `1ec11a39`, khác `origin` ở `6b6f2944`. Dùng `stage_trace.rs`, `fragment_recovery/` và `text.rs` ở bản local làm tài liệu tham khảo; chỉ chuyển phần thực sự thiếu, kèm test. Không chép ngược indexing, codec, manifest, bộ cờ hay thử nghiệm owner nomination ở `work/behavior-card-20261201@85472fc2`.

[Phân tích mất evidence, §9](pipeline/PIPELINE-LOSS-STATE.md) đặt giả thuyết đáng thử: chưa tìm được entity chứa đoạn cần đọc (**owner**), không đơn thuần là thiếu chỗ trong pack. Oracle có gold, số byte giữa các phép đếm còn lệch. Các kết quả 240 câu chỉ là dữ liệu chẩn đoán lịch sử, **không** là baseline của `main` hay bằng chứng graph sẽ thắng.

### 1.2. RAG xác định, không cần vector lúc truy vấn

1. **Giới hạn trước khi tìm.** Chốt workspace, project/variant, filter và loại câu hỏi. Tách path, identifier và literal bằng một bộ quy tắc dùng chung ([ADR 0005](adr/0005-single-tokeniser.md)); `indexed_search/text.rs` thuộc nhánh nghiên cứu, không giả định có trên main. Không tự rewrite bằng model. Path duy nhất hoặc có thư mục phân giải được mới là anchor; tên trùng không phá hòa bằng độ giống vector ([ADR 0006](adr/0006-no-guessing-anchors.md)).
2. **Tìm seed.** Dùng lookup path và symbol khi có, rồi FTS trên cùng phạm vi. Chỉ dùng exact grep trong scope đã giới hạn để kiểm tra literal hoặc khi thiếu index; không fallback quét cả cây. Bắt đầu với tối đa 50 hit FTS/query, tối đa 8 owner làm seed, tính chung mọi route. Đây là tham số pilot cần đóng băng, không phải default CLI. Thiếu metadata hoặc không chứng minh được tính duy nhất trong scope → candidate/gap, không suy ra unique từ top-k.
3. **Một thứ tự, một writer.** Sắp theo lớp `path chính xác trong scope → khai báo khớp chính xác → literal → FTS`; trong lớp dùng thứ hạng lexical, rồi `(project, normalized relative path, start, end, kind, signature)` tăng dần. Hợp nhất trùng span và giữ tất cả provenance. Khóa thứ tự **trước** khi cắt top-k; kiểm tra tie ở biên native, không coi sort lại k kết quả ngẫu nhiên là đủ. Nếu không thể bảo đảm tập tie trong giới hạn, báo thiếu/không đạt gate. Không dùng UUID, thứ tự HashMap, điểm ANN hay thứ tự worker hoàn thành.
4. **Đưa graph vào đúng chỗ.** Chỉ câu hỏi quan hệ mới mở rộng từ seed. Đưa support của đường đã xác minh ngay sau seed tương ứng theo thứ tự §1.3; không chèn sau khi đóng pack hay mở ngân sách phụ. So với cùng writer khi tắt graph để thấy cả evidence bị đẩy ra. Giữ [first-fit-skip](adr/0002-rank-prefix-selection.md); không thêm tầng rerank theo [ADR 0003](adr/0003-no-new-selection-layer.md).
5. **Trả source.** Phân biệt range tương đối của fragment, range entity và range nguồn. Chỉ chuyển phần chưa ở hệ tọa độ byte gốc `[start,end)`, đúng một lần. Kiểm tra hash, bounds, encoding và nội dung qua `assemble`, kiểm lại trước giao bằng `revalidate`. Gold luôn là byte gốc. Không cộng BOM hai lần, không đoán offset sau decode; encoding không ánh xạ được → gap. Tách lỗi truy vấn, không có hit, nguồn stale, ngoài scope và hết budget. Nếu thiếu một support/guard trong pack thì hạ kết luận cả đường xuống candidate/PARTIAL.

**Semantic chỉ là nhánh đối chứng tùy chọn**, gọi riêng khi người dùng cho phép và thiếu anchor hoặc thiếu seed. HNSW hiện có chỉ đề cử thêm owner; xác minh bằng cùng quy tắc, ghi riêng provenance, không đổi kết quả chế độ deterministic. Không tự bật khi FTS lỗi. Chưa tối ưu HNSW, đổi embedding hoặc thêm vector cạnh trong kế hoạch graph này.

### 1.3. Graph: danh sách kề hai chiều + BFS nhiều nguồn có giới hạn

**Chọn ngay từ bản đầu:** graph có hướng, cạnh có kiểu, duyệt theo lớp bằng BFS; không cần trọng số học. Câu hỏi là “bằng chứng nào nối A với B trong vài bước?”, không phải “node nào phổ biến nhất?”. BFS tìm đường ít cạnh trong phần đã duyệt. PageRank/PPR lan qua hub, Dijkstra cần chi phí cạnh chưa có cơ sở, HNSW chỉ xấp xỉ lân cận vector. Không chạy thuật toán toàn cục hay giữ graph toàn repo trong RAM.

- **Định danh:** node gắn scope/project, path, declaration span và signature; ID engine chỉ dùng trong snapshot. Cạnh giữ `(source, kind, target, callsite/span, provenance, guard)` kèm hash nguồn hỗ trợ và phiên bản rule. Giữ riêng các callsite khác guard. Tách fact cú pháp khỏi resolution. Chỉ mở rộng khi target duy nhất có căn cứ trong scope/receiver/signature; dynamic, overload chưa rõ, partial definition thiếu, alias mơ hồ → pending/candidate, không thành đường đã chứng minh.
- **Chọn hướng:** câu hỏi “gọi gì?” theo `Calls` đi ra; “ai bị ảnh hưởng?” đi ngược `Calls`; `Contains` để xác định owner/member, không bung mọi con trong file. `Imports` chỉ giúp thu hẹp scope. Bản đầu chỉ `Contains` và `Calls`; mở `Implements`/`Extends` và rules EF/SQL riêng sau khi có fixture âm. Không suy dispatch runtime từ interface.
- **Duyệt:** xếp seed theo §1.2. Mỗi lớp duyệt vòng tròn từng seed theo thứ tự cố định, lấy tối đa 8 cạnh/node trên các loại cho phép theo `(ưu tiên loại, khóa đích theo hướng, span callsite)`. Đánh dấu node khi đưa vào hàng đợi; không lặp chu trình, vẫn lưu support khác của node đã thấy. Giữ predecessor để dựng đường, không liệt kê mọi path. Nếu rule phụ thuộc trạng thái, khóa visited gồm cả trạng thái rule. Không dùng deadline làm tiêu chí xếp hạng.
- **Giới hạn cả công việc lẫn output:** ≤2 hop/request, ≤6 hop/đường và ≤128 node/256 cạnh **cả phiên**, gồm seed, cạnh trùng đã xét và probe phát hiện tràn. Mỗi lần tra tên xét tối đa 16 ứng viên và một probe tràn; tối đa 64 lần tra/phiên kể cả miss. Áp trần file của §9 và đóng băng trần byte đọc thô tại R0 (khác byte giao); chia sẻ bộ đếm giữa các lượt. Đọc tối đa `min(8 + 1, quota cạnh còn lại)` cạnh/node, đánh dấu frontier chưa xét khi hết quota. Hub, cycle, scope bị cắt, timeout hoặc hủy → lý do cụ thể, không kết luận “không có ảnh hưởng”. BFS tốn `O(V_đã_xét + E_đã_đọc)` ngoài lookup, parse, sắp thứ tự và I/O; cap đầu ra không tự giới hạn các chi phí đó.

**Hai cách cung cấp cùng quan hệ, theo thứ tự bắt buộc:**

1. **G1 — tính theo nhu cầu.** Từ seed, dùng symbol/FTS để tìm declaration hoặc nơi nhắc tên, parse file đã chọn một lần, đối chiếu từng callsite và dựng hai chiều cho tập đã đọc. Cache fact theo hash + parser/rule + scope; không cache resolution chỉ theo hash caller. Reverse lookup chỉ bao phủ file đã kiểm, không khẳng định đủ caller. Không ghi vào index hay mở SQLite. Nếu đạt mục tiêu thì dừng ở đây.
2. **G2 — chỉ khi G1 bỏ sót caller do thiếu reverse lookup hoặc parse lặp vượt chi phí đã đo.** Tái dùng [SQLite](../../rust/crates/zg-engine/src/storage/graph/schema.rs) với index `(source,kind)` và `(target,kind)`, không thêm graph DB. Truy vấn từng hướng/loại bằng khóa, thứ tự ổn định và `LIMIT` ngay trong storage. Kiểm `EXPLAIN QUERY PLAN` và số row thực đọc trên hub: `ORDER BY` cần sort toàn adjacency là không đạt. Nếu thiếu khóa/cột/span hoặc index phù hợp, dừng để duyệt schema/version riêng; không bật reader test trong production. Không thêm CSR toàn cục hay cache thứ hai trước khi có số đo.

**Điều kiện bắt buộc của G2:**

- Khi opt-in, lấy fact cùng lượt parse trong prepare, bind ID sau khi entity được tạo, tính cả payload graph vào backpressure. Ghi theo file qua commit hiện có; không parse lại trong lock, không thêm writer/worker. Giữ workspace write lock theo [hợp đồng resolution](../../rust/crates/zg-engine/src/storage/store/resolution.rs) từ đọc candidate đến writeback; không giữ store lock để parse. Kiểm đường fresh bulk, replace, delete và no-op; vector reuse không được bỏ qua cập nhật facts. Không nạp tất cả symbol để phân giải mỗi ref; lookup theo khóa scope/name/arity có giới hạn, tràn → unresolved.
- Khi thêm, sửa, xóa, rename, đổi project reference hoặc khai báo trùng, invalidate cả cạnh đi vào và ref có thể đổi nghĩa ở file **không sửa**. Tra ngược khóa resolution cũ và mới; nếu không chứng minh đủ phụ thuộc, đánh dấu scope stale thay vì giữ cạnh sai. Thuật toán update phải cho cùng graph logic như build sạch.
- SQLite atomic theo file, **không** atomic với zvec. Đánh dấu graph chưa sẵn sàng một cách bền vững trước mutation; chỉ công bố sau khi dữ liệu chính và graph đã hoàn tất, version/scope và mốc cập nhật khớp. Reader kiểm lại mốc trước khi giao. Crash, cancel, update khi graph off, mismatch hoặc sidecar hỏng → không dùng graph cũ; giữ search, G1 hoặc gap rõ ràng. Lần bật lại cần backfill riêng được duyệt, không coi file cũ là hợp lệ. Không sửa manifest chính hoặc yêu cầu re-embed để rollback.

### 1.4. Thứ tự PR và điều kiện dừng

| Lát | Việc và bằng chứng phải có | Quyết định |
|---|---|---|
| **P0 — kiểm tương thích** (R0/R1) | Fixture nhỏ có path/symbol trùng project, Unicode/BOM/CRLF, đổi dòng, rename/delete, stale, loại trừ. Chạy index sạch → no-op → incremental → reopen → so với build sạch cùng nội dung cuối. Ghi trace `admitted → recalled → owner loaded → requested span → delivered/gap`. | Mọi byte trích dẫn phải khớp source và scope. Nếu thiếu ở index, sửa mapping/admission trước; không dùng graph chữa lỗi tọa độ. |
| **P1 — RAG không graph** (R1) | Nối FTS/exact → evidence; test không gọi embedder, không mở graph; so pack/gap khi đảo thứ tự file, worker, seed ngang hạng và cache nóng/lạnh. Kiểm cả tie tại k. | Cùng snapshot và query cho cùng bytes, thứ tự và lý do gap. Default-off byte-identical theo [ADR 0004](adr/0004-opt-in-flags-and-byte-gates.md). Nếu không đạt, dừng trước G1. |
| **G1 — quan hệ theo nhu cầu** (R2/R3) | Một lát dọc C# `caller → callee` và chiều ngược, kèm negative cùng tên, recursion, hub, overload và điều kiện. Sau đó kiểm `restore → proc/cache` và `personal update → hai SaveChanges/nhánh điều kiện` của pilot, thêm từng loại fact riêng. | Đo owner mới **và** support thực giao, không tính node chạm được là thành công. Sai critical link → loại rule. Không có lợi ích → giữ P1, trừ khi gate tra ngược §1.5 chứng minh cần G2. Thiếu headroom → chưa kết luận. |
| **G2 — tùy điều kiện** (R3) | Chỉ sau khi chứng minh giới hạn G1 và duyệt storage. Test shadow sidecar, crash giữa hai commit, concurrent read, stale, graph-off → on, duplicate symbol mới, scoped rebuild và rollback. | Cùng facts → cùng đường và pack; phải cải thiện đúng bottleneck so với G1, không tăng chi phí ngoài trần. Nếu không, giữ G1. |
| **P2 — tích hợp/qualification** (R4–R6) | Kiểm chứng qua CLI/daemon/MCP opt-in, cold/warm, giao thức cũ, cancellation và rollback. Chạy holdout mới sau khi khóa thuật toán. | Chỉ đề xuất bật theo scope đã qua gate. Không tự promote, migration hoặc deploy. |

**Phép đo để quyết định.** So `A = main không thay đổi` (compatibility), `B = P1`, `C = B + G1`, `D = B + G2` nếu đủ điều kiện. Đối chứng semantic tách riêng. Giữ cùng corpus, filter, budget, writer, CPU/affinity và số worker cho B/C/D. Đo C−B để tách giá trị quan hệ, D−C để tách giá trị lưu bền. Thêm control lexical mở rộng không có cạnh với cùng quota file/byte, tránh ghi công cho graph chỉ vì đọc nhiều hơn. Đây là so sánh engine. Gate giá trị sản phẩm ở §9 so riêng với workflow search/rg của R5, tính đủ mọi lượt.

- Khóa SHA code, native library **thực nạp**, index version/config, manifest source, toolchain, rule, query và scorer. Dùng pilot riêng kiểm headroom → dev → test một lần, không tái dùng tập đã xem làm test mới. Giữ nguyên gold/receipt cũ; sai tọa độ cần errata có version. Freeze tiêu chí và hash trước chạy theo [quy tắc RAG](AGENTS.md).
- Báo theo câu và lớp: owner recall, gold span/byte, assertion được/mất, câu đủ toàn bộ support, false link, gap và budget. Nhánh chất lượng lấy **số câu đủ support** làm chính; cách chốt ở §1.5. Không đánh đổi integrity/coverage ở §9 lấy tốc độ. Tách file tìm được khỏi bằng chứng thực giao.
- Đo query, index mới, no-op và update một file riêng. Ghi p50/p95, CPU, peak RSS/PSS, disk/WAL, file/byte đọc, row xét, parse/cache hit, fan-out và thời gian từng bước. Tách CLI startup khỏi warm service, không dùng harness wall làm latency. Ghi trạng thái host trước/sau, timeout/lỗi và số lần chạy. Tăng kích thước corpus và bậc hub riêng trên cùng máy; kiểm số lookup và bộ nhớ theo quota, không chỉ wall. Với G2 kiểm cả chi phí invalidation khi đổi một tên phổ biến. Vượt trần → giảm việc hoặc bỏ lớp, không tăng phần cứng.

<a id="decision-gates"></a>

### 1.5. Khi nào đổi phương án?

Chỉ mở **một nhánh tại điểm mất bằng chứng đầu tiên**. Ví dụ: `Foo.Save()` đã nằm trong owner được nạp nhưng thiếu guard trong pack → thử nhánh trích đoạn, không đổi recall hoặc thêm graph. `Foo.Save()` chưa có trong index vì sai scope → sửa admission/mapping trước. Dùng trace và fixture để chọn nhánh, không chạy cả ma trận.

| Gate và dấu hiệu trên pilot/dev | Nhánh thay thế nhỏ nhất | Bằng chứng để giữ; nếu không đạt |
|---|---|---|
| **I · Index** — incremental khác rebuild ở file, hash, entity, range hoặc scope | So snapshot và raw bytes theo từng bước; tách lỗi index khỏi lỗi chuyển range. Với source không ánh xạ được, chỉ cho đọc literal đã xác minh, ghi gap. | Đúng 100% span, không trộn version, stale luôn bị loại. Chưa đạt → chặn P1 cho scope đó; không reindex toàn bộ để che lỗi. |
| **L · Recall** — có owner trong index, exact/FTS không đưa vào pool hoặc tie tại biên không ổn định | So FTS đơn với tách định danh `camelCase`/`snake_case` + truy vấn qualified name trong scope; giữ tổng quota. Nếu tie bị cắt, thử lookup exact có thứ tự ở storage, không oversample vô hạn. | Owner đúng tăng và số câu đủ support tăng, hoặc sửa được bất định mà không mất chất lượng. Không đạt → giữ FTS đơn; tên mơ hồ trả gap. |
| **W · Trích đoạn** — owner có rồi nhưng span cần thiết không vào pack | Thử biên member/statement và guard lấy từ parser thay cho cả entity. Giữ nguyên pool, thứ tự và writer; không cắt giữa token hay bỏ điều kiện. | So cùng 24 KiB: thêm câu đủ support, không mất critical chain, không chỉ thêm span. Nếu không → trả về P1, ghi rõ item quá lớn hay thứ hạng quá thấp. |
| **R · Quan hệ** — có callsite nhưng chọn sai target | Bổ sung đúng một rule scope/receiver/arity có fixture âm; khi chưa đủ chứng cứ, giữ candidate. Không dùng điểm tương đồng để phá hòa. | Zero false critical link và không giảm coverage đã khóa. Sai một liên kết critical → tắt rule, chạy lại fixture; không tăng hop. |
| **H · Hub** — frontier bị cắt ở node bậc cao dù đúng seed | Nếu đã biết **cả hai đầu**, thử BFS hai phía theo đúng chiều cạnh và chiều đảo, cùng tổng hop/quota. Nếu chỉ biết một đầu, thu hẹp loại cạnh và scope; không giả định đích. | Đối chiếu đường ngắn nhất với duyệt đầy đủ trên fixture nhỏ. Chỉ giữ nếu giảm số cạnh đọc với cùng pack hoặc phục hồi chain bị mất trong cùng quota. Nếu không → BFS một phía + frontier gap. |
| **S · Tra ngược** — thiếu caller hoặc p95 vượt trần vì parse lặp | Trước G2, dựng danh sách kề đảo chỉ trong fixture/dev từ **cùng facts**. So G1 với lookup này, có tính chi phí dựng và update. Nếu lỗi do parser, quay lại R; nếu do hash/I/O, batch theo file trước. | Chỉ mở G2 nếu phục hồi chain bị mất do tra ngược, hoặc đạt trần latency với chất lượng không giảm. G2 thật còn phải qua gate update/crash và §9. Nếu không → giữ G1. |
| **V · Không có anchor** — query mô tả hành vi vẫn thiếu owner sau L | Đối chứng opt-in HNSW hiện có thay một phần quota lexical; không cộng quota, không đổi tham số HNSW. | Chỉ giữ như lựa chọn riêng nếu có thêm câu đủ support trên nhóm này sau khi tính cả latency khởi tạo model. Không đạt → yêu cầu thu hẹp scope hoặc cung cấp tên, không tự bật vector. |

**Cách chốt gate** (đề xuất để khóa tại R0, không phải kết quả đã đo):

Phân loại trước khi thử: sửa correctness phải qua lại fixture và regression; nhánh tăng chất lượng theo mục 2; tối ưu cùng kết quả theo mục 3. Một thay đổi vừa nhắm chất lượng vừa nhắm tốc độ phải chọn tiêu chí chính trước, không đổi mục tiêu sau khi thấy số. Qua gate nhánh chỉ cho phép đưa vào ứng viên; **để đề xuất phát hành vẫn phải đạt R5, R6 và toàn bộ §9**.

1. **Chặn trước:** vi phạm integrity, scope, stale, determinism, default-off hoặc trần tài nguyên áp dụng cho nhánh → `REWORK`/rollback dù điểm trung bình tăng. Ghi `OPERATION_BLOCKED` riêng khi thiếu quyền hoặc điều kiện tài nguyên. Gate an toàn bị từ chối không tự chạy lại.
2. **Nhánh chất lượng:** trên cùng câu, đếm `W` = trước thiếu, sau đủ mọi support; `L` = trước đủ, sau thiếu. Báo cả hai và ID ca mất. Trên dev chỉ đưa một ứng viên có `W > L` và không mất critical chain sang test. Với graph so cả control lexical cùng chi phí. Trên test, yêu cầu cận dưới khoảng tin cậy 95% của chênh lệch ghép cặp > 0 (bootstrap theo nhóm câu cùng tính năng, khóa seed và nhóm trước). `W ≤ L` → không thay baseline; tăng nhưng thiếu độ phân giải → `INCONCLUSIVE`, không chọn lại trên test. Tám câu holdout pilot có thể chỉ đủ để phát hiện regression, không mặc nhiên đủ để promote.
3. **Nhánh chỉ giảm chi phí:** yêu cầu pack, gap và provenance logic không đổi, giảm công việc thực (row/file/byte/parse), không tăng bộ nhớ quá trần. Để thay implementation vì tốc độ, p95 phải về dưới trần hoặc tốt hơn ngoài nhiễu đo đã khóa; một lần chạy không chứng minh chênh lệch nhỏ. Nếu hòa, giữ phương án ít state hơn.
4. **Đổi kế hoạch:** mỗi nhánh ghi trước control, một biến thay đổi, tập đo, ngưỡng, điều kiện dừng và điểm rollback. Sau đo ghi verdict, artifact và bước kế tiếp vào [ledger](EXPERIMENT-LEDGER.md) theo [quy tắc](AGENTS.md). Đổi thuật toán/threshold sau khi xem test → phiên bản mới và test chưa dùng, không sửa prereg/receipt cũ. Thay default, public contract, storage format hoặc trần tài nguyên cần quyết định riêng.

**Việc đầu tiên khi triển khai:** P0 với hai project có cùng tên method và một file đổi offset nhưng giữ nguyên thân hàm. Đối chiếu pack từ index cập nhật với index sạch; kiểm trường hợp hash đổi sau recall phải trả gap. Chưa cần nhánh nghiên cứu, sidecar hay full-corpus benchmark.

---

**Chi tiết pilot R0–R6.** Các phương án dưới đây là ràng buộc và ca kiểm chứng theo miền. Dùng §1 để chọn thứ tự và thuật toán. Ngân sách pilot (§9) khác profile nghiên cứu [24 KiB/64 items](adr/0001-delivery-budget-24kib.md); không sửa hợp đồng của tập đã đóng băng.

## 2. R0 — Freeze scope, source authority và acceptance

**Mục tiêu:** biết cái gì đang được phân tích, có thể chứng minh điều gì và giới hạn tài nguyên nào được dùng.

### Hướng xử lý

- **A — Scope nhỏ nhưng thật (khuyến nghị):** root HRM2.0; bắt đầu HRM web Employee controller → Service.Core → DBContext.Core → các SQL definitions liên quan. File/project khác là expansion có admission, không tự gom toàn monorepo.
- **B — Project-aware inventory:** parse `.csproj` Compile/ProjectReference và các conditions dưới dạng dữ liệu. Phân biệt included, excluded, conditional/unknown; same FQN ở assembly khác là entity khác. SQL definitions có source variant identity riêng.
- **C — Gold và baseline trước optimization:** kiểm headroom trên pilot riêng, sau đó chốt 16 development cases từ pilot doc và 8 held-out cases do reviewer chọn độc lập trước tuning. Record source hashes, expected direct supports, conditions, candidates/gaps và forbidden claims. Dùng existing search/grep + source reading làm control; không lấy một LLM tự chấm chính nó làm gold.

**Deliverables đề xuất khi implement:** `benchmarks/rag-impact/` chứa schema, scope manifest, cases và report contract; fixture code synthetic/minimized, không commit toàn bộ repo private vào zvec-grep. Ghi corpus root ngoài repo vào local config, không đưa credentials/absolute developer paths vào portable fixtures.

**Gate R0:** source manifest/selected project variants và exclusions rõ; 24 cases được review/split/freeze; numeric targets ở §9 được chấp nhận hoặc điều chỉnh **trước candidate measurement**; xác nhận pilot repo read-only, no DB/no build; có baseline route/protocol và cost budget. Không tự chọn runtime/deployed SQL authority từ tên file `_old`.

**Fallback:** thiếu mapping/SQL body thì scope/gold ghi gap; không truy DB để lấp chỗ trống. Nếu corpus không đủ authority cho một case, thay bằng một câu hỏi source-observable trước khi freeze, không sửa gold sau khi candidate fail.

## 3. R1 — Evidence/source pack trên retrieval hiện có

**Mục tiêu:** agent nhận source đáng dẫn chứng và có thể tự kiểm trước khi đòi graph tự động.

### Hướng xử lý

- **A — Typed evidence assembler (khuyến nghị):** nối `ContextItem`, file selection và hydration với `api/evidence.rs` đã có; bổ sung support refs và báo phần bị cắt. Cache chỉ theo file hash + extraction/rule version + project scope.
- **B — Batch source validation:** group requests theo file, hash/đọc mỗi file admitted một lần cho batch, dedup excerpts/overlap. Bằng chứng đổi/missing/out-of-root → fail closed cho chính evidence đó, không thay bằng source mới cùng line number.
- **C — Bắt đầu internal API:** dùng engine/test adapter để kiểm contract; nếu chưa đủ source provenance, giữ existing search và agent đọc source trực tiếp. Chưa đổi MCP search defaults hay public response shape một cách âm thầm.

**Gate R1:** deterministic tests cho Unicode/CRLF/range/EOF, symlink/traversal, stale line/renamed/deleted file, cùng tên khác project, snippet budget và query error vs empty result. Mọi cited span khớp đúng source hash/content coordinates. Existing search/rg regression cases giữ nguyên; source refs từ cache cũ không được validate như current. Chưa cần performance win để pass correctness slice này.

**Deliverable:** một evidence pack + validator nhỏ, không có generative model hoặc persistent graph.

## 4. R2 — C# facts đúng scope, không chạy compiler

**Mục tiêu:** lấy được call/assignment/context facts đáng tin từ HRM2.0 với chi phí thấp.

### Các phương án

- **A — Tree-sitter C# side parser (khuyến nghị):** dùng grammar hiện có; parse file cần thiết để lấy namespace/class/partial/method/signature/receiver/declarations/assignments/invocations và branch guards. Không đổi ngay chunking/index format của ordinary `.cs` search.
- **B — Lexical fallback có nhãn:** khi syntax error, unsupported construction hoặc file vượt cap, trả source matches + candidate/gap. Regex không được sinh resolved `calls` hay `writes_table` như semantic fact.
- **C — Roslyn/semantic sidecar (defer):** chỉ xem xét nếu type/overload resolution là blocker có evidence và owner chấp nhận dependency/footprint. Không require .NET/MSBuild/restore cho MVP. Không suy “Tree-sitter parse được” là “resolve type đúng”.

### Work items bắt buộc của hướng A

1. Scope `.csproj`, signature/namespace/project identity; hợp nhất partial trong cùng project.
2. Resolve receiver khi khai báo/type/assignment đủ đơn giản để chứng minh: `_coreService`, `Context`, `u` từ `Context.Employees`, `d` từ `Context.EmployeeDetails`.
3. Extract `assigns_from` theo biểu thức: FullName tham gia Keyword; phân biệt `EmployeeUpdateInfo` với `EmployeeEditThongTinCaNhan` dù cùng sửa FullName.
4. Carry guards: Form/Perform branches, null early return, `changeType`, nested status branch; không flatten thành mọi effect luôn chạy.
5. Record `SaveChanges` theo context và vị trí; không gom hai lần save thành transaction atomic hoặc coi lời gọi là bằng chứng commit runtime thành công.
6. Extension method/dynamic dispatch/multiple overloads chưa resolve → candidate với source callsite, không chọn target theo nearest filename.

**Gate R2:** minimal fixtures và development cases chứng minh đúng project/partial/receiver/branch/commit boundaries; zero false resolved edges trên critical negative cases. Source comments/string content không trở thành executed calls. Parse failure không làm mất lexical fallback. Chạy thêm existing-language extraction tests; C# side parsing không buộc reindex hoặc thay format hiện có.

**Fallback:** ship evidence pack R1 với C# candidate-only, báo chưa đạt automated relation MVP; không mở local LLM để bù parser.

## 5. R3 — EF6, SQL và cross-file expansion

**Mục tiêu:** nối được handler/service/entity → persistence và downstream read/cache/proc effects mà không dựng whole graph trong RAM.

### Hướng xử lý bổ sung nhau

- **A — EF6 adapter:** extract DbSet declarations, explicit annotations/fluent mapping nếu có, context receiver, mutations và `SaveChanges`. Xử lý `AddFromAssembly` là mapping-resolution requirement. Chỉ dùng convention mapping khi rule/preconditions được kiểm chứng; nếu thiếu config scope thì entity write supported nhưng physical table vẫn candidate.
- **B — SQL adapter:** đọc statement/alias/column từ raw SQL string template và source `.sql`; phân biệt UPDATE/INSERT/DELETE với SELECT/JOIN. Ghép constant fragments an toàn, để parameter/value symbolic; dynamic table/procedure target hoặc unsupported T-SQL control flow là gap. Proc call và proc body là hai support riêng. T-SQL subset phải được kiểm bằng fixture; không giả định một SQL parser dependency hỗ trợ toàn stored-procedure grammar.
- **C — Targeted relation lookup:** lấy seed từ search, lookup forward/reverse bằng bounded exact references và cached per-file facts, merge/dedup tại query boundary. Preserve SQL source variants và guard trên cả chain. Alias từ vựng Việt–identifier chỉ hỗ trợ discovery, không chứng minh dependency.

### Quyết định lưu trữ — không làm cả hai mặc định

| Phương án | Chọn khi | Chi phí/giới hạn |
|---|---|---|
| **On-demand + bounded cache** — MVP mặc định | Targeted reads đạt coverage và latency với file-read budget | Không có whole-repo reverse completeness; mọi search/budget boundary phải thành gap. Không scan tất cả file mỗi round. |
| **Embedded SQLite sidecar** — chỉ nếu cần | On-demand phải quét lặp, vượt budget hoặc miss critical reverse edge dù lookup rules đúng | Tái dùng store hiện có; chi phí là schema nếu thiếu, invalidation và disk; cần endpoint/kind/file indices, bounded page cache, atomic transaction cho facts của file, metadata generation và rebuild-owned-sidecar story. Không daemon/server riêng. |
| Whole graph JSON/custom store | Không chọn cho MVP | Dễ nhân bản RAM hoặc phát sinh index/recovery framework tự chế. |

Nếu chọn SQLite, sidecar là derived metadata, không nhét relation vào native zvec collection để làm tăng optimize debt. Store file hash/project/rule dependency; failed extraction không publish partial file facts. Query không join facts khác source version; sidecar stale → G1 nếu source còn kiểm được, nếu không trả R1/lexical với gap. Startup không bắt rebuild toàn bộ trước mọi search. Sidecar rebuild chỉ xóa operation-/feature-owned metadata sau explicit action, không đụng vector index/live source. Đường on-demand vẫn hoạt động khi sidecar unavailable.

**Gate R3:** tìm đúng restore → helper → stored-procedure definition → Organizations update/cache invalidation chain trên source variant đã chọn; tìm personal-update branches/two save boundaries; phân biệt EmployeeBaseViews read với table write; false sibling-version/project/old-script links bằng 0 trên critical fixtures. Search miss/truncation/unknown mapping đều được báo. Chọn một storage route có evidence về coverage/cost; không mở vô hạn cache để đạt latency.

**Fallback:** missing dynamic/SQL/mapping branch vẫn trả candidate/gap và source để agent điều tra. Không đánh dấu cả feature “complete” chỉ vì một path đã resolve.

## 6. R4 — Multi-turn agent loop và public integration

**Mục tiêu:** trước final answer, agent tự kiểm được chất lượng evidence với ít lượt nhất.

### Hướng xử lý

- **A — Adapter/prompt protocol trên agent sẵn có (khuyến nghị):** DEFINE/DISCOVER/EXPAND/CHECK/FINAL như [README](README.md); thông thường 2 rounds, thêm tối đa 1 corrective round khi có missing evidence cụ thể. Không tạo một reasoning service bên trong zvec-grep.
- **B — Structured engine/MCP capabilities:** typed `relations` và `evidence`; request caps/cancellation phía core; session ledger phía agent adapter. Batch support fetch thay vì một tool call cho mỗi node. Update daemon wire DTOs và CLI/MCP contract tests ở owning crates.
- **C — Host không có adapter:** cung cấp manual tool workflow và budgets trong instructions; ghi rõ enforcement chỉ có per-request caps, không claim session-loop bounded. Không thêm local loop daemon để bù host.

Self-check phải gồm: đúng scope/action/field, direct-vs-candidate, condition và commit boundary, source freshness, uncovered dynamic dependencies, evidence cho từng claim. Core validator chỉ xác minh cấu trúc/support/source, không thay semantic reasoning của agent. Đừng dùng generic “hãy suy nghĩ lại” lặp nhiều lần.

**Gate R4:** end-to-end bằng deterministic scripted agent/mock LLM cho thiếu mapping, sai branch, stale evidence, budget exhausted, duplicate search, prompt-injection source và cancellation. Không emit answer trung gian như kết luận; hard-stop session tại cap và trả PARTIAL có lý do. Một bài đi qua đủ chain phải kết thúc với một final answer dẫn chứng; thiếu body/ambiguous scope phải dừng trung thực. Hosted LLM evaluation riêng chỉ được chạy khi egress/cost được phép; unit tests không gửi code ra ngoài.

**Deliverable:** agent protocol/integration example và capability docs; không phụ thuộc một vendor/model. Public additions phải có version/unsupported behavior rõ; existing TS/CLI/MCP behavior không đổi.

## 7. R5 — Đánh giá chất lượng và footprint trên pilot

**Mục tiêu:** chứng minh điều tra tốt hơn, không chỉ có thêm tool hay thêm graph.

### Hướng xử lý

- **A — Deterministic quality first:** source-span validity, relation resolution, conditions, anti-false-link, unknown/gap handling, repeatability và cache invalidation. Seed facts đúng mới đo answer/loop.
- **B — Paired retrieval/agent comparison:** control = existing search/rg + same agent workflow budget; candidate = thêm evidence/relations/check loop. Cùng corpus revision, local embedding, agent model/settings nếu có, query set, budgets và fresh/warm protocol. So nguồn tìm được, unsupported claims, số lượt/source bytes và time; không đổi nhiều yếu tố để gọi là cùng comparison. Freeze riêng source/diff, executable/native-library identities và config của control/candidate trước measurement; kiểm drift tại các mốc trước/sau, không rebuild hoặc tự chọn lại artifact mới nhất giữa operation. Đây không phải kernel-immutable snapshot.
- **C — Resource measurement riêng:** cold parsing, warm lookup, edit/reopen/invalidation và repeated investigation. Host/process state trước/sau; CPU time, RSS/PSS/swap, latency/source bytes/cache size. Khác biệt cache/host order phải ghi, không ép host rảnh bằng cách dừng việc khác của owner.

**Gate R5:** các gate áp dụng ở §1.5, hard correctness gates và numeric targets ở §9 đạt trên frozen development + held-out cases, báo riêng mỗi split. Không sửa gold hay nâng budget sau khi nhìn candidate rồi vẫn gọi là cùng experiment. Nếu measurements thiếu/không hợp lệ → INCONCLUSIVE, không suy performance win. Nếu relation route không đem lại giá trị hoặc footprint vượt budget → giữ phiên bản nhẹ nhất đã xác minh (G1 nếu chỉ G2 thất bại, R1 nếu cả G1 thất bại).

**Evidence limits:** 24 pilot cases không chứng minh toàn HRM2.0 hoặc mọi ngôn ngữ. Answer quality do judge LLM chấm chỉ là diagnostic phụ; người review đối chiếu source quyết định disputed cases. Một run/pair chỉ là exploratory; không cần lặp hàng loạt trừ khi uncertainty/order effect thực sự chặn decision.

## 8. R6 — Opt-in release và rollback

### Hướng xử lý

- **A — Rust opt-in capability (khuyến nghị):** pilot package/feature riêng, giữ native storage/backend hiện tại, không đổi installed runtime hoặc enable cho mọi workspace.
- **B — Promote theo scope:** sau R5, chỉ bật cho ngôn ngữ/rules có evidence; unsupported languages giữ existing search/explicit gaps. Không nhân đôi engine ở client.
- **C — Rollback:** disable evidence/relations capability và quay về search/rg; discard/rebuild chỉ derived sidecar khi được yêu cầu. Không require vector reindex chỉ để rollback RAG metadata.

**Gate R6:** actual process-boundary/packaging tests; capability discovery và unsupported-version behavior; upgrade/sidecar schema/reopen/cancel/rollback; docs khớp runtime được phát hành. Owner phê duyệt public surface/default/format/migration nếu bị tác động. Không tự deploy Ricons hoặc sửa DB/schema ứng dụng để làm tool đạt gate.

## 9. Budget và acceptance đề xuất để freeze ở R0

Các số dưới đây là **design defaults/targets đề xuất**, không phải số đo đã đạt và không thay resource policy của M4. Điều chỉnh một lần dựa actual pilot baseline trước experiment; sau đó không nới để tạo PASS.

| Dimension | Default/target cho pilot | Khi không đạt |
|---|---|---|
| Local LLM/model | 0 generative/critic/reranker model mới; đường deterministic không gọi embedding khi query | Defer model-heavy design; không chuyển reflection vào local CPU. |
| Loop | ≤3 rounds, ≤6 tool calls, 1 targeted corrective round | Final PARTIAL + unresolved gaps, không reset counter. |
| Graph expansion | ≤2 hops/request, total path depth ≤6; 128 nodes/256 edges/session | Truncation + frontier refs, không claim complete. |
| Source I/O | ≤32 distinct source files/session; batch requests, existing file admission caps | Narrow query/scope hoặc PARTIAL; không silent full-tree scan. |
| Content | Final source pack ≤24 KiB UTF-8, cumulative tool content ≤64 KiB | Dedupe/select supports; explicit omitted evidence. Token counts chỉ estimate nếu không dùng đúng tokenizer của external agent. |
| CPU/concurrency | 1 parser worker; không background LLM/full-graph recomputation; cancellation at file/batch boundaries | Giảm scope/work, không tăng workers để giấu cost. |
| Memory | Cache fact/AST ≤32 MiB; evidence-component incremental peak PSS ≤64 MiB so cùng search baseline | Evict bounded cache, stream facts; không load whole graph. Cần đo process peak, không chỉ counters tự khai. |
| Optional sidecar | ≤256 MiB/scope trên pilot, SQLite page cache tính trong memory budget | Dừng publication phần vượt cap + gap; không xóa evidence cũ hoặc tăng cap ngầm. |
| Warm operation | p95 ≤1 s trên bounded local tool operation; local-tool wall tổng ≤3 s/investigation | Phân rã parse/lookup/hash/hydrate; không bao gồm external LLM latency vào claim local. |
| Existing search | Evidence mode off không regress contract; target p95 không xấu >10% cùng workload | Bỏ work/overhead khỏi hot path; không điều chỉnh search defaults. |
| Evidence integrity | 100% cited spans valid; 0 false critical project/version/write/condition links | REWORK bất kể aggregate quality. |
| Supported-edge coverage | ≥85% của annotated supported gold edges, báo riêng mỗi split; critical chains trong selected scope đầy đủ | Narrow capability hoặc fix resolution; không nâng candidate thành direct. |
| Unknown handling | Tất cả critical unresolved/adversarial cases được giữ candidate/gap, không khẳng định no impact | REWORK. |
| Product value | Giữ/tăng supported evidence coverage so control và giảm ≥25% distinct source files đọc **hoặc** source bytes/tool payload trên cùng cases/budget | Không promote expanded relation mode chỉ vì nó tồn tại. Claim savings phải tính cả search/expand/check overhead. |

SLO latency không phải timeout của mọi request. Runtime timeout/cancellation và local disk/memory reserves phải được protocol cụ thể ghi trước launch; không sao chép tùy tiện 512 MiB/128 MiB qgroup envelope của M4 sang pilot khác. No benchmark/indexing được authorize bởi bảng này.

## 10. Ranh giới tích hợp và tiêu chí hoàn thành

- `zg-engine` sở hữu lookup, facts, traversal, budget và kiểm chứng source. Adapter chỉ chuyển yêu cầu/kết quả; không triển khai resolver thứ hai ở client.
- `zg-cli`, `zg-daemon-protocol`, `zg-daemon`, `zg-transport-mcp` kiểm capability, auth, cancellation và giới hạn qua process thật ở R4/R6. Agent bên ngoài giữ sổ ngân sách toàn phiên và đưa ra câu trả lời cuối.
- **MVP đạt** khi agent xử lý được ba loại câu hỏi ở [phạm vi pilot](README.md), tự kiểm trong budget, trích đúng nguồn và phân biệt kết luận có support, candidate và gap. Search wrapper hoặc demo graph riêng lẻ chưa phải MVP.
