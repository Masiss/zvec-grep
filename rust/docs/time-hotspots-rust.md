# Các điểm nghi tốn thời gian trong Rust của zvec-grep: bằng chứng + giải pháp thay thế

**Phạm vi:** `rust/crates/` tại HEAD `bc63de96`. Không chạy đo mới trong lượt này (host lúc điều tra đang load 4.8/8.7/12.9 trên 20 lõi — đo lúc này sẽ nhiễu). Mọi con số dưới đây dẫn từ receipt có sẵn trong repo; nhận định nào suy từ code mà chưa đo đều đánh dấu **[chưa đo]**.

## Nguồn bằng chứng

| Receipt | Corpus | Số đo chính |
|---|---|---|
| `ENGINE-PERF-20261202.md` (§1-4, §6) | 496 file / 6.560 entities và 822 file / 15.045 entities, cold index ×2 mỗi binary | embedding cộng dồn 30,7s/77,4s; CPU ~190%; commit 27-30% wall; prepare 16%; optimize 9-12%; status burst |
| `rust/docs/index-engine-current-main-ricons-profile-20261206.md` | 16.848 file, 641.709 entities, cold rebuild, 1 run/arm (một chiều, host có áp lực — tự nhận là exploratory) | wall 2.876,7s @ concurrency 1 → 1.371,8s @ 2 (−52,3%); commit gồm readback+publish 227,5s/618,0s (36,8%) @1 |
| `rust/docs/execution-model-20261210.md` | 26.170 file | prepare 178s (extract 143s = parse 63s + walk 68s; fingerprint SHA-256 1,26M lần chỉ 5,6s); embedding 594s aggregate/2 workers; commit 489s; forced fragment seal 61,5s; CPU toàn pass 275% trên host 8 lõi |
| `docs/release/BENCHMARK-RESULTS.md` (M3-B) | 64 file, mutation 1 file append (24 entities) + query loop song song, 3 repeats/arm, `taskset -c 0,1` | mutation wall ~0,9-1,1s, trong đó `index_optimize` 638-847ms; query p50 ~4-5ms nhưng p95 258-380ms khi tranh chấp cửa sổ khoá |

Lưu ý thời hạn: driver indexing đã được sửa sau các receipt trên (prepare/commit chuyển sang blocking pool, double-buffer flush — xem git log giữa 10/12 và 13/12). Thứ hạng các điểm nghẽn dưới đây nhất quán giữa các receipt độc lập ở ba thời điểm, nhưng **trước khi sửa bất cứ mục nào cần đo lại bằng timer sẵn có** (`Index diagnostics.timings` gồm `index_prepare_read_source/decode/extract`, `index_embedding`, `index_commit` và các mốc `index_forced_seal_*`/`index_optimize_*`; env `ZG_INDEX_RESOURCE_PROFILE` cho RSS/PSS theo stage).

## S1. Embedding: trần song song mặc định thấp, batch theo từng file ở đường incremental

- **Đo được:** CPU toàn pass chỉ 118% (Ricons @1) đến 275% (26.170 file @2) trong khi host có 8-20 lõi. Tăng concurrency 1→2 (mặc định catalog cho `local/potion-code-16m-v2`, `models/catalog/entries.rs:389`) làm wall giảm 52,3% và **giảm cả** tổng CPU 21,8% (bớt chi phí chờ). Timer embedding cộng dồn 2.489,8s @1 / 2.021,7s @2 — nhưng timer này gộp cả thời gian chờ scheduler, receipt cũ ghi nhận 339,7s queue-wait trong các batch đơn-file (binary thời đó không phải pristine-main, chỉ dùng làm hướng).
- **Code:** `models/runtime/concurrency.rs` — `batch_concurrency` ép llama = 1 batch (song song nằm trong các context của cùng một model), transformers mặc định theo `requested` clamp [1,8]; `local_runtime_limit` mặc định 1. Ở đường replacing/incremental, `embed_file` (`pipeline.rs:3373`) xử lý **từng file một**, còn đường fresh-build đã có packer xuyên file (`run_candidate_loop`, `pipeline.rs:1307-1478`: gom fragment từ nhiều file tới `max_batch_size`).
- **Giải pháp thay thế:**
  1. Đo arm concurrency 4 (và 8 với llama-contexts) theo đúng quy trình của receipt Ricons: cùng corpus đông lạnh, ghi wall + user CPU + peak RSS/PSS, cổng sàng lọc RSS ≤ +25% như kế hoạch gốc. Đừng nâng mặc định bằng cảm tính.
  2. Thuật toán điều khiển thay cho hằng số: cấp phát concurrency theo định luật Little — giữ số batch in-flight ≈ (thông lượng file/s của driver) × (latency một batch), kẹp bằng ngân sách bộ nhớ (từ `resource_profile` VmHWM). Khi prepare/commit theo kịp thì tự tăng, khi bộ nhớ căng thì tự giảm.
  3. Thống nhất packer xuyên file cho cả hai đường ghi: gom unique-input (đã có dedup theo content fingerprint + `EmbeddingInputKey`) từ nhiều file tới `max_batch_size`, kết quả định tuyến ngược theo khoá. Xoá được queue-wait của batch nhỏ mà không đổi ngữ nghĩa (kết quả embed thuần theo nội dung input).
- **Rủi ro/gác:** mỗi runtime transformers thêm một session ONNX (RAM tăng tuyến tính); llama contexts dùng chung weights nên rẻ hơn hẳn — công thức theo loại backend, không một hằng số cho tất cả.

## S2. Commit: vòng đọc-lại vector + publish manifest cho từng file (≈37-39% của `index_commit`)

- **Đo được:** nested trong commit: `index_reconcile_manifest_readback` 147,8s + `index_reconcile_manifest_publish` 79,7s @1 (tổng 227,5s = 36,8% của 618,0s) và 108,3s + 68,7s @2 (38,8%). Publish được gọi **16.848 lần** (một lần/file) ở corpus Ricons.
- **Code:** sau khi commit rows, pipeline gọi `load_reusable_vectors(file_id, model)` **từng file** (`pipeline.rs:2681` → `storage/store/mod.rs:640` `load_reusable_vectors_for_file`: fetch file record + load toàn bộ vector của file), fingerprint lại vector **đã lưu** rồi mới publish manifest. Loader batch theo ID trong một file, nhưng caller làm từng file.
- **Giải pháp thay thế (đúng như ứng viên receipt Ricons đã nêu, nay cụ thể hoá thành group-commit):**
  1. Gom các file hoàn thành commit trong một cửa sổ (ví dụ ≤64 file hoặc ≤10ms) thành **một** lần fetch vector đã lưu (batch ID xuyên file), verify ownership theo file như hiện tại, rồi publish manifest của cả nhóm trong **một** đợt ghi.
  2. Về dài hạn: native insert trả về payload đã lưu (sau chuẩn hoá cosine/FP16) để bỏ hẳn vòng đọc-lại. Receipt cảnh báo hashing vector đầu vào chưa chứng minh tương đương với vector đã lưu — đây là việc đổi hợp đồng storage, cần test parity/crash riêng, không làm vội.
- **Rủi ro/gác:** group-commit giữ nguyên thứ tự "ghi rows → đọc lại đã lưu → fingerprint → publish"; chỉ đổi độ mịn của batch. Crash giữa chừng: manifest của file chưa publish vẫn là trạng thái cũ an toàn (hành vi hiện tại cũng vậy ở cấp file).

## S3. Prepare/extract là một đường thẳng tuần tự trên driver — trần sàn thời gian khi embedding nhanh

- **Đo được (10/12, trước refactor driver):** prepare 178s/26.170 file (6,8ms/file), trong đó extract 143s (parse 63s + AST walk 68s), fingerprint SHA-256 1,26M lần chỉ 5,6s — fingerprint **không** đáng ngờ. Khi embedding được reuse (incremental đổi ít) hoặc model nhanh, prepare trở thành thành phần chi phối wall.
- **Code hiện tại:** vòng driver (`pipeline.rs:1370+`) vẫn `await prepare_candidate` tuần tự cho từng candidate; phần bù trừ là embed chạy nền `FuturesUnordered` và cửa sổ giới hạn byte nguồn vào (`admit_candidate`/`reset_source_window`) đã có sẵn cơ chế backpressure theo dung lượng.
- **Giải pháp thay thế:** đội prepare workers có chặn (2-4 thread blocking pool) nạp vào một kênh bị chặn bởi chính cửa sổ byte hiện hữu — backpressure giữ nguyên, chỉ song song hoá khâu CPU. Kết quả prepare độc lập theo file (stats/commit áp dụng theo outcome), không cần thứ tự.
- **Gác đo trước:** dùng các timer con đã có (`index_prepare_read_source`, `_decode`, `_extract` ở `pipeline.rs:2306-2424`) trên HEAD hiện tại; chỉ tối ưu khâu chiếm trội thật (đọc/decode/parse/walk) sau khi có số, tránh tối ưu mò.

## S4. Đuôi seal bắt buộc lúc fresh-build: tuần tự, ôm khoá ghi, làm p95 của query phình ra

- **Đo được:** `index_forced_seal_fragments` 37,8s @1 / 28,5s @2 (Ricons 16.848 file), 61,5s ở corpus 26.170 file. Ở capit mutation nhỏ, cửa sổ khoá ghi entities/files 260-387ms khiến query p95 nhảy 258→380ms (M3-B, và ứng viên overlap đã bị **reject** vì kéo dài cửa sổ khoá thêm).
- **Code:** `finish_forced_maintenance` (`storage/store/mod.rs:1142-1204`) chạy tuần tự: seal fragments → build fragment indexes → seal scalars (**dưới** write lock) → build scalar indexes (dưới write lock). Đường incremental đã khôn hơn: flush xong chỉ chạy **một** planned action theo cursor vòng tròn (dòng 1246-1470), có `MaintenanceLease` process-wide.
- **Giải pháp thay thế:**
  1. Dựng index tại thời điểm rollover cho **mọi** loại index (mở rộng mẫu patch 0024 vốn đã làm cho vector) — seal khi đó chỉ ghi marker theo segment, chi phí O(số segment) thay vì O(toàn bộ dữ liệu) ở đuôi.
  2. Song song theo collection trong bước forced: các fragment collection (theo model) độc lập nhau; chạy đồng thời có giới hạn bằng số permit lease thay vì binary process-wide như đường incremental.
  3. Đưa flush/seal của scalar tables ra ngoài state lock bằng handle-based maintenance (các fragment đã được `Arc` ra ngoài lock từ trước — `run_maintenance` nhận `Option<Arc<Fragments>>`). Đây chính là hướng BENCHMARK-RESULTS đã kết luận ("port the fork's handle-based maintenance outside the lock under a lease") thay cho overlap mù từng bị reject.
- **Rủi ro/gác:** (1) cần parity test truy vấn trên segment chưa seal như đường bulk hiện tại; (3) phải giữ nguyên tính nguyên tử của `settle()` (đã có bảng chuyển đổi + test).

## S5. Status/inspection: quét toàn cây + toàn bộ file records mỗi lần gọi, và bị tuần tự hoá theo workspace

- **Đo được:** daemon đơn lẻ ~182-250ms/lệnh status trên index 300 file; 32 lệnh đồng thời sau #451 mất 5,1-5,9s (trước #451: 0,68-0,72s) — regression burst ~8× để đổi lấy +10% ở đường đơn lẻ (ENGINE-PERF §4).
- **Code:** `get_workspace_index_status` (`pipeline.rs:335-354`) thực hiện `list_files()` (mọi file record) + `scanner.discover()` (đi bộ toàn cây) + `classify_files` + `compute_diff` — mỗi lệnh status là một lần diff toàn cục. Ở daemon, `workspace_runtime.rs:761` giữ `status_inspection: Mutex<()>` nên các inspection xếp hàng tuần tự; trong khi runtime đã có sẵn `IndexStatusSnapshot{checked_epoch_ms}` trong bộ nhớ và bộ ba revision (dirty/indexed/job) để trả lời rẻ.
- **Giải pháp thay thế:**
  1. **Single-flight coalescing:** nhiều caller đồng thời trong cùng một workspace dùng chung **một** inspection đang chạy (future dùng chung/watch channel), mỗi caller vẫn nhận snapshot theo epoch của mình. Giữ nguyên tính tuần tự hoá (đúng ý #451) nhưng bỏ chi phí xếp hàng trùng lặp.
  2. **Hai tầng status:** tầng nhanh trả từ snapshot đã cache + so revision (daemon) hoặc chỉ đếm từ storage records (direct mode; `InfoSource::Index` đã có sẵn trong API); tầng đầy đủ (đi bộ cây + diff) chỉ khi caller thật sự cần (`detailed` / `include_status`). CLI hiện đã phân biệt hai mức này ở engine — chỉ cần để daemon dùng tầng nhanh cho lộ trình mặc định.
  3. Dùng lại `TreeDigest` của freshness-probe: digest của cây tại thời điểm publish cho phép kết luận "không đổi" bằng một lượt stat-only walk, bỏ qua classify/diff; chỉ khi digest lệch mới chạy diff đầy đủ.

## S6. Đường incremental: flush mọi scalar collection dưới khoá ghi trong mỗi finalize

- **Đo được:** mutation 24-entity trên corpus 64 file: `index_optimize` 638-847ms chiếm gần hết ~0,9-1,1s wall; riêng entities 171-252ms và files 260-387ms **dưới khoá** (M3-B).
- **Code:** `run_maintenance` flush fragments ngoài khoá nhưng flush directories/entities/files **dưới một write lock chung** (dòng 1228-1236), rồi mới chọn một planned action. Mọi lần ghi đều đặt dirty bit → mọi finalize đều flush đủ ba bảng scalar dù chỉ một bảng thay đổi theo khối lượng nhỏ.
- **Giải pháp thay thế:** cùng hướng với S4(3) — flush scalar ngoài khoá bằng handle riêng; bổ sung dirty-row counter theo collection để bỏ qua flush khi số row bẩn dưới ngưỡng vật chất và chưa có reader nào cần snapshot tươi (flush lười ngay trước lần mở reader), với điều kiện giữ đúng invariant của `settle()`. Đây là thay đổi có rủi ro đúng đắn cao nhất trong danh sách — chỉ làm sau khi S4(3) đã có số đo độc lập.

## S7. Search: chi phí tính toán không phải điểm nghẽn đã đo; rủi ro nằm ở cửa sổ khoá (S4/S6)

- **Đo được:** query p50 3,5-5,0ms kể cả khi đang mutation; p95 258-380ms hoàn toàn do chờ cửa sổ khoá ghi (M3-B). Không có receipt nào cho thấy compute của search chậm ở chế độ không tranh chấp.
- **Code (điểm nghi nhẹ, [chưa đo]):** fan-out theo (query group × route) nhân số native query; `load_search_hits` đã batch theo ID (điểm tốt — `pipeline.rs:758`), sau đó mỗi hit còn vòng kiểm tra ownership tuyến tính theo số fragment của entity (dòng 770); `fuse_candidates` sắp xếp toàn bộ ứng viên rồi mới cắt theo limit ở bước load.
- **Giải pháp thay thế:** không tối ưu lõi search lúc này. Việc đáng làm là đo lại bằng `ContextDiagnostics.timings` sẵn có trên corpus lớn ở chế độ idle; nếu recall thật sự lớn (hàng chục nghìn ứng viên), thêm bước cắt heap top-K trước fuse thay vì sort toàn bộ — chỉ khi số đo buộc phải làm.

## S8. Cache model mặc định chứa 1 model: daemon đa workspace dễ thrash

- **Code:** `CachePolicy` mặc định capacity 1, idle TTL 15 phút (`models/runtime/manager.rs:66-90`); entry đang có lease thì không bị evict (đã có ghim đúng), nhưng hai workspace dùng hai model khác nhau sẽ luân phiên nạp/xả — mỗi lần nạp local model là hàng giây.
- **Giải pháp thay thế:** ngân sách cache theo **dung lượng byte** của model (từ catalog/manifest) thay vì theo số lượng: tổng ≤ max(2 × model lớn nhất đang dùng, một ngân sách cố định theo RAM máy), vẫn LRU theo `idle_since`. Model local hiện tại đều nhỏ (cỡ chục-trăm MB) nên ngân sách này thường chứa 2-4 model mà không đổi hành vi ở hộ đơn-model.

## Nhóm nhỏ (bằng chứng từ code, tác động đo được là nhỏ)

- **Chờ khoá poll 5ms cố định** (`workspace/lock.rs:19,117`): tối đa ~6.000 vòng `try_lock` trong 30s chờ. Thêm backoff mũ tới 100ms (mẫu đã có ở `storage/store/mod.rs:1865`); phản hồi huỷ giữ nguyên nhờ `select!` theo tín hiệu. **[chưa đo]**
- **Scanner đi bộ tuần tự** (`zg-host-native/src/scanner.rs`): `scan_root_directory` đệ quy đơn luồng, `index_scan` đã có timer riêng nhưng chưa receipt nào tách riêng chi phí này. Chỉ đáng parallel-walk (ignore crate `build_parallel`) nếu `index_scan`/`index_diff` hiện lên lớn trên cây ≥100k file.
- **Watcher kiểm tra alias tuyến tính mỗi topology event** và **đọc lại env trong vòng lặp ranking**: đã nêu ở `rust/docs/stupid-code-audit-rust.md` (mục 3, 11); chi phí CPU nhỏ, chủ yếu là độ phức tạp.

## Những chỗ tốn thời gian **có chủ đích** (đừng tối ưu nhầm)

- **Clean-scan re-hash toàn bộ byte khi hit** (`clean_scan.rs`): có giới hạn 20.000 entries/64MB và test chứng minh bắt được rewrite cùng kích thước khôi phục mtime mà metadata digest sẽ sót. Đây là đánh đổi đúng đắn cho đường "bỏ qua toàn bộ pass".
- **Freshness `Wait` rơi về full-diff khi sidecar lệch**: module `freshness_probe.rs` ghi rõ probe chỉ được phép bỏ qua công việc, không đổi đáp án — thiết kế fail-closed có chủ đích. Điểm cần theo dõi là **tỉ lệ lệch sidecar** trên thực tế (nếu lệch thường xuyên thì full-diff lặp lại mỗi query); đo tỉ lệ này trước khi bàn giải pháp.
- **Seal/build index ở đuôi fresh-build**: cần thiết cho hiệu năng query lâu dài; vấn đề ở S4 là vị trí (ở đuôi, tuần tự, ôm khoá) chứ không phải sự tồn tại.

## Trình tự đề xuất (đo trước — sửa — đo lại, từng bước độc lập)

1. Chạy lại profile trên HEAD hiện tại bằng timer sẵn có (kể cả tỉ lệ lệch freshness sidecar và `index_scan`), host đủ yên tĩnh, một corpus đông lạnh — vì driver đã đổi sau các receipt.
2. S5(1) single-flight cho status (rủi ro thấp nhất, lợi ích burst đã đo ~8×).
3. S2 group-commit cho readback+publish (ứng viên do chính receipt Ricons nêu; giữ nguyên hợp đồng "đọc lại đã lưu").
4. S1: đo arm concurrency 4/8 + packer thống nhất hai đường ghi.
5. S4(1)+S4(3): dựng index tại rollover và đưa scalar maintenance ra ngoài khoá — hai việc lớn nhất, làm riêng biệt, mỗi việc có parity test truy vấn trước/sau.

## Chưa kiểm chứng

- Mọi con số hiệu năng đều từ receipt ngày 2/12-10/12 trên binary cũ hơn HEAD; sau refactor driver 12/12, tỉ lệ các stage có thể đã dịch chuyển (đặc biệt prepare/commit overlap). Danh mục này là **điểm nghi có bằng chứng**, không phải kết luận trên HEAD.
- Các mục đánh dấu **[chưa đo]** (backoff khoá, scanner song song, chi phí search ở idle) cần số đo riêng trước khi động vào.
- Chưa chạy benchmark mới trong lượt điều tra này vì host đang có tải nền (load 4,8/8,7/12,9 khi bắt đầu) — đo lúc này sẽ cho số không dùng được.
