# Báo cáo điều tra FTS indexing — zvec-grep (2026-12-17)

**Trạng thái:** Đã hoàn tất điều tra, **không sửa source production**, không commit/push/merge/install/release.  
**Worktree:** `/home/masis/src/zvec-exp-parse`, branch `exp/parse-20261214`, HEAD `474bb4c8f66cb02103bcfcc2d801c2eca4e35af9`.  
**Native mirror đã đọc:** `/home/masis/.cache/zvec-grep/parse-20261214/native-work/rebuild-source` — phản ánh trạng thái qua patch **0087**. Các line reference dưới đây theo mirror này.

---

## 1. Kết luận chính

1. **Luồng FTS thực tế vẫn làm một lượng lớn công việc trung gian:** row-level tokenization → sort token index → tạo `PreparedFtsGrouped` → tạo mảng `TermRef` toàn batch → sort/merge → tạo `PreparedFtsTermRun` → copy positions vào `bulk_positions_` → map term lookup → spill/merge → encode bitpacked postings → ghi RocksDB. Phần lớn công việc này là code-level proven; mức tiết kiệm cụ thể của từng tối ưu đề xuất chưa được đo sạch.

2. **Cơ chế reuse có giảm tokenize/group thật, nhưng mức giảm bị giới hạn bởi staging batch và bị bù lại bằng chi phí representation/copy:**
   - Exact duplicate reuse **có** giảm tokenize/group: trong A/B hiện tại, khoảng **79,9k/468.569 rows** (~17,1%) được reuse, tiết kiệm ~**5,15M tokens / 1,90M terms**.
   - Metadata prefix reuse và overlap reuse chỉ có số liệu trong E2E **0081 dùng binary Rust hinted**; Rust trong worktree hiện tại **không gửi** prefix/source-span hints nên các nhánh này đang dormant.
   - E2E 0081 cho thấy metadata prefix reuse chỉ trúng ~**16,5% rows**, overlap có **232.978 rows fallback (~49,7%)** và cache tới **21,77M tokens**; tổng overhead copy/fallback không chứng minh là net win.
   - Patch **0085** đã xóa overlap experiment; **0084** chỉ là thay đổi lazy allocation của overlap cache và **không đủ cơ sở** gây regression.

3. **A/B 0083–0084 và 0085–0086 bị confound bởi thứ tự arm/trạng thái CPU pressure/load của host.** Cùng Rust binary, counters công việc gần như giống hệt; không thể kết luận regression hay speedup từ wall/user CPU trong các bộ này.

4. **Vấn đề lớn nhất hiện nay không phải thiếu cache, mà là:**
   - công việc trung gian và copy trong `collection.cc` / `fts_column_indexer.cc`;
   - duplicate reuse bị giới hạn trong cửa sổ staging 1024 rows nên chỉ bắt ~17% rows dù corpus có tới **223.551 rows exact-duplicate (47,71%)**;
   - metadata chiếm **28,15% lexical bytes** và bị tokenize/copy lại ở từng fragment;
   - spill/finish có IO/wait và encode/validate nhiều pass;
   - một số allocation/copy dư thừa phía Rust (`estimated_fragment_bytes`, `CString` cho group key).

5. **Thứ tự ưu tiên cải tiến:** loại bỏ công việc nguồn trước → streaming sorted-run trực tiếp, không tạo `refs`/nhiều pass → giảm copy term/position và validation trùng → biểu diễn token/term compact hơn → nếu muốn giữ metadata-prefix reuse thì thiết kế lại zero-copy, nếu không thì xóa khỏi active path. **Không** đề xuất mặc định thêm persistent cache, tăng batch/window memory, tăng concurrency hay đổi schema/format/granularity.

---

## 2. Bằng chứng và ý nghĩa phép đo

### 2.1 Nguồn raw đã dùng

- E2E chính:
  - `real-e2e-final0073-20261217/index/`
  - `real-e2e-final0078-20261217/index/`
  - `real-e2e-fts-final0081-20261217/final0081/`
- A/B:
  - `fts-lazy-cache-ab-rerun-20261217/` (0083 vs 0084)
  - `fts-sorted-run-ab-20261217/` (0085 vs 0086)
- A/B **không hợp lệ**: `fts-hints-off-ab-20261217/` — không dùng làm bằng chứng vì candidate dùng SDK/binary khác baseline, có timeout signal 15, thiếu profile; các arm còn dùng preload `libhint_stubs.so` tạo điều kiện nạp thư viện khác nhau.

### 2.2 Ý nghĩa wall / CPU / nested timers / counters

- `native_write_profile::Timer` dùng `CLOCK_MONOTONIC` cho wall và `CLOCK_THREAD_CPUTIME_ID` cho thread CPU:  
  `native-work/rebuild-source/src/db/common/native_write_profile.h:330-370`.
- Timer chỉ hoạt động khi `M4_NATIVE_WRITE_PROFILE=1`; đây là profiling instrumentation, không phải production path.
- `fts_prepare` là timer ngoài, chứa các timer con `fts_tokenize`, `fts_group`, `fts_prepare_runs`; `fts_finish` là timer ngoài, chứa `fts_spill`, `fts_finish_merge`, `fts_finish_batch_write`. **Không được cộng dồn các timer lồng nhau.**
- Wall của process là thời gian đồng hồ; thread CPU tổng hợp qua nhiều worker có thể lớn hơn wall (ở đây dùng 20 worker). `/usr/bin/time` user CPU là process-wide CPU, gồm cả Rust và native.
- Counter `fts_prepared_tokens`/`fts_prepared_terms` phản ánh công việc thực hiện trên một số nhánh, không phải tổng logical tokens/terms; duplicate/overlap/prefix reuse có counter riêng và các nhánh có thể chồng lấn. **Không cộng các counter reuse lại với nhau như tập rời.**
- `fts_finish_batch_write_bytes = 2.056GB` là **accounting throttle của WriteBatch**, không phải 2GB dữ liệu thực ghi: mỗi posting chịu `+64` byte cố định; `24.544.758 × 64 = 1.570.864.512 B` (~76,4% counter này). Đây là bằng chứng accounting, không phải bằng chứng dữ liệu bị nhân bản 2GB.
- `fts_final_buffer_estimated_bytes = 515.793.106` là tổng estimator `bulk_est_bytes_` tại thời điểm finish của 7 memory indexer + 1 spill indexer, không phải RSS thực tế.

---

## 3. Luồng FTS end-to-end và chi phí theo source

### 3.1 Rust → FFI

1. **Rust chuẩn bị fragment nhưng không tạo lexical string trung gian:**
   - `rust/crates/zg-engine/src/storage/fragments/write.rs:74-89`: gọi `lexical_fragment_text_parts`, gửi các part borrowed qua `add_string_parts_borrowed`, và gửi `input_fingerprint` bằng `set_fts_group_key`.
   - `rust/crates/zg-engine/src/extraction/service.rs:307-388`: metadata lines + content slice được trả về dưới dạng borrowed parts; byte-range content không copy ở nhánh này.
   - `rust/crates/zvec-rust/src/doc.rs:182-207`: tạo mảng `ZvecStringPart` cố định, tối đa `MAX_STRING_PARTS = 12`.
   - `native-work/rebuild-source/src/binding/c/c_api.cc:3575-3609`: native **vẫn phải** nối các part thành một `std::string` vì Doc cần lưu field text; đồng thời thay `\0` bằng space và set vào map field. Đây là một lần copy tất yếu cho persisted field, không phải copy dư thừa nếu giữ nguyên schema/format.

2. **Chi phí Rust có thể loại bỏ:**
   - `estimated_fragment_bytes` gọi `slice_fragment_content` để ước lượng byte window:  
     `rust/crates/zg-engine/src/storage/types.rs:60-77` → `service.rs:457-479`. Với `Range::Byte`, hàm này gọi `slice_text(...).to_owned()` tạo `String` copy dù đường encode thật đã dùng borrowed parts. Diagnostic counts có **86.819 byte-range fragments** trên corpus; đây là allocation/copy dư thừa theo từng entry/chunk.
   - `set_fts_group_key` gọi `to_cstring(group_key)` mỗi row:  
     `rust/crates/zvec-rust/src/doc.rs:217-222`.
   - Native `Doc::set_fts_group_key` linear scan vector `fts_group_keys_` và copy 64-byte key:  
     `native-work/rebuild-source/src/include/zvec/db/doc.h:150-172`, `416-417`.
   - `add_string_parts_borrowed` không copy payload ở Rust nữa, nhưng native vẫn copy tổng string một lần; đó là chi phí boundary/representation.

3. **Fingerprint/duplicate key semantics:**
   - Key là `input_fingerprint` của embedding input (v3, gồm model prefix + content parts):  
     `rust/crates/zg-engine/src/pipelines/indexing/prepare/reuse.rs:142-165`, `173-199`.
   - Vì vậy cùng lexical text nhưng khác model/config prefix có thể ra key khác; native chỉ reuse khi key trùng **và** exact lexical text trùng.
   - Native xác minh full text equality trước khi share: `collection.cc:695-740`, đặc biệt `candidate_text != *text` tại `700-704`.

### 3.2 Native staging preparation

- `prepare_staging_batch`: `collection.cc:640-1152`.
- Mỗi field/batch tạo:
  - `field_batch.rows.resize(docs.size())` (`663`);
  - `grouped_text_cache` (`669`);
  - `meta_cache` (`670`);
  - budget 64MiB staging preparation (`92`, `274-277`).
- Duplicate reuse:
  - `collection.cc:686-754`: lookup `grouped_text_cache` theo `fts_group_key`, linear scan candidate list, compare toàn bộ text, chuyển candidate sang `shared_ptr<PreparedFtsGrouped>` nếu cần, gán `row.shared_grouped`.
  - Counter xác nhận reuse rows skip tokenize/group.
- Metadata prefix reuse:
  - `collection.cc:771-986`: tách `text->substr(0, prefix_len)` và `substr(prefix_len)` (`810`, `878`), hash prefix, tìm/verify `meta_cache` (`789-804`), tokenize/group prefix một lần, tokenize/group suffix, rồi gọi `merge_fts_metadata_and_content` (`946`).
  - `merge_fts_metadata_and_content`: `collection.cc:197-259` — với mỗi row copy term string/positions; meta-only copy `source.term` (`222`), positions copy (`226-227`, `236-237`, `248-255`).
  - Nhánh này chỉ chạy nếu `pipeline->preserves_newline_boundary()` và có `fts_prefix_length` hint (`773-776`).
- Standard no-hint path:
  - tokenization: `collection.cc:988-995` (`pipeline->process(*text)`);
  - init order + `std::sort` theo term/position: `1038-1050`;
  - đếm group/term bytes: `1052-1065`;
  - budget check và group: `1066-1126`;
  - move first term string của group, push positions: `1110-1125`.
  - Hàm `group_sorted_fts_tokens` hiện tại **tính lại `group_count`** thêm một pass (`161-176`) dù caller vừa tính ở `1052-1065`; đây là code-level redundancy, chưa đo lợi ích nếu bỏ.
- Sau field: `meta_cache.clear()` rồi gọi `build_prepared_fts_sorted_runs` (`1135-1145`).

### 3.3 Sorted-run construction

`build_prepared_fts_sorted_runs`: `collection.cc:279-528`.

Các pass hiện tại:
1. Pass validate rows + đếm `term_count`, `old_term_bytes`, map `shared_grouped` pointer: `292-321`.
2. Cấp `std::vector<TermRef> refs(term_count)` và fill refs theo row: `345-354`.
3. Kiểm tra từng row đã sorted: `383-393`.
4. Multiway heap merge theo row cursor hoặc `std::sort(refs)` fallback: `394-428`.
5. Đếm `run_count` bằng so sánh term string: `430-435`.
6. Quét lại refs để tính `copied_run_term_bytes`: `444-455`.
7. Tạo postings/runs: `468-498`; nếu row là `shared_grouped` thì copy term string vào `run.term` (`481-486`), nếu không thì move (`485`).
8. Clear terms khỏi rows, cập nhật budget: `504-519`.

Chi phí proven ở code level: nhiều lần quét `refs`/term string compare, `TermRef` vector kích thước `term_count`, copy term cho shared duplicate, rồi sau đó `segment.cc` lại map prepared rows/lane và `insert_bulk_sorted_runs` lại copy positions/validate.

### 3.4 Dispatch, accumulate, spill, finish

- `segment.cc:1735-1835`: gom `segment_doc_ids`, `prepared_values`, `prepared_row_doc_ids`; gọi `indexer->insert_bulk_batch(...)`.
- `FtsColumnIndexer::insert_bulk_batch`: `fts_column_indexer.cc:908-1260`.
  - Mapping validate lần thứ nhất: `943-984`.
  - `insert_bulk_sorted_runs`: validate range/rows lần nữa: `1110-1142`; sau đó validate từng posting positions lần nữa: `1214-1230`.
  - `bulk_positions_.reserve` + copy toàn bộ positions của **mọi row** vào `bulk_positions_`: `1151-1168` — kể cả row duplicate đang share `PreparedFtsGrouped`.
  - Loop runs: `bulk_terms_[run.term]` hash lookup/insert (`1211`), tạo `BulkEntry` cho từng posting, cộng estimator (`1238-1240`).
  - `finish_bulk_doc`: `1262-1280`; spill khi `bulk_est_bytes_ > 128MiB`.
- `bulk_spill`: `1282-1413`.
  - `terms` vector + sort term pointers (`1316-1343`);
  - nếu doc ids chưa ordered thì sort entries theo doc_id;
  - serialize term + entries + delta-varint positions (`1351-1388`);
  - 1MiB stdio buffer (`1305`); clear `bulk_terms_`/`bulk_positions_` (`1408-1410`).
- `bulk_finish`: `1415-2000`.
  - 7 memory indexer + 1 spill indexer; `kBulkBudgetBytes=128MiB`, `kBulkBatchBytes=16MiB`, `kBulkMergePointerBytes`/`kBulkMergeEntryBytes=1MiB`: `fts_column_indexer.h:328-333`.
  - Final memory run encode position delta-varint lại: `1549-1559` (memory reader) và `1737-1755`;
  - Spill reader validate varint in-place: `1614-1641`;
  - k-way heap merge + WriteBatch positions/postings: `1824-1909`;
  - ghi stats, `ctx_->flush()`, ghi sealed marker, `ctx_->flush()` lần hai: `1941-1979`.
- Patch 0087 đã sửa bug accounting thật của `bulk_est_bytes_`: term key bytes chỉ được charge khi entry đầu tiên của term xuất hiện, không charge per posting (`1056-1057`, `1100-1102`, `1238-1240`). Trước 0087, việc cộng `term.size()` cho mỗi posting làm estimator phồng, có thể gây spill sớm. Đây là proven source-level accounting bug, khác với `+64` của WriteBatch throttle.

---

## 4. Số liệu raw chính

### 4.1 E2E 0073 / 0078 / 0081 — chỉ dùng counters, không kết luận wall

| Run | Wall (`/usr/bin/time`) | User CPU | Sys CPU | Max RSS | `fts_prepare` wall/CPU | `fts_tokenize` wall/CPU | `fts_group` wall/CPU | `fts_prepare_runs` wall/CPU | `fts_finish` wall/CPU |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 0073 | 130.85s | 1333.17s | 19.29s | 2,025,640 KiB | 39.19 / 30.23s | 12.00 / 9.57s | 10.95 / 8.73s | 13.60 / 10.58s | 22.68 / 11.95s |
| 0078 | 108.21s | 1112.16s | 11.05s | 2,142,880 KiB | 32.47 / 25.52s | 10.22 / 8.01s | 7.49 / 6.12s | 8.76 / 7.13s | 19.58 / 10.50s |
| 0081 | 139.93s | 1460.24s | 17.30s | 2,069,420 KiB | 42.69 / 32.27s | 12.24 / 9.26s | 9.97 / 7.93s | 12.17 / 9.31s | 22.62 / 11.92s |

Lưu ý nguồn: các run này có host load/PSI thay đổi và không được chạy theo thiết kế A/B cân bằng:
- 0073: start load 2.50, end 18.71; CPU PSI `some avg10` từ 0 lên ~20.
- 0078: start load 1.99, end 17.22; CPU PSI end ~9.57.
- 0081: start load 3.56, end 25.42; CPU PSI end ~22.15.
- 0081 dùng SDK 0081 + binary Rust `runtime_starvation-03c148...` của nhánh experiment gửi hinted prefix/source-span. Rust worktree hiện tại **không gọi** `set_fts_source_span`/`set_fts_prefix_length`; vì vậy số liệu overlap/meta-prefix của 0081 **không phải hành vi mặc định hiện tại**.

### 4.2 E2E 0081 — counters reuse và IO

Cùng profile 0081:

- `staging_batches=5608`, `staging_docs=883419`
- `fts_grouped_rows=388382`, `fts_group_key_rows=468569`, `fts_duplicate_reuse_rows=79932`
- `fts_duplicate_reused_tokens=5165563`, `fts_duplicate_reused_terms=1907032`
- `fts_unprepared_rows=255`, `fts_token_fallback_rows=0`
- `fts_prepared_tokens=36103748`, `fts_prepared_terms=17798892`
- `fts_source_span_rows=468569`
- Overlap: `fts_overlap_reuse_rows=155404`, `fts_overlap_reused_tokens=21083057`, `fts_overlap_boundary_tokens=1428992`, `fts_overlap_cache_sources=28711`, `fts_overlap_cache_tokens=21767797`, `fts_overlap_fallback_rows=232978` (~49.7%)
- Meta prefix: `fts_meta_prefix_reuse_rows=77530`, `fts_meta_prefix_reused_tokens=7235933`, `fts_meta_prefix_reused_terms=4416277` (~16.5% rows)
- `fts_input_postings=22318246`, `fts_merge_postings=24544758`
- Spill: `fts_spill_calls=4`, `fts_spill_bytes=255117131`, `fts_merge_bytes_read=255117131`
- `fts_final_buffer_estimated_bytes=515793106`
- `fts_finish_memory_indexers=7`, `fts_finish_spill_indexers=1`
- `fts_finish_batch_write_bytes=2056350138`

Reconciliation cơ bản cho 0081: `388382 grouped + 79932 duplicate reuse + 255 unprepared = 468569` rows. Các nhóm overlap/meta/duplicate không phải tập rời hoàn toàn; không cộng dồn chúng.

### 4.3 A/B 0083–0084 — `fts-lazy-cache-ab-rerun-20261217`

Tất cả arm dùng cùng Rust binary SHA `7958efdc...`:
- baseline83: arms 01/04/05, SDK SHA `42aa386f...`
- candidate84: arms 02/03/06, SDK SHA `955a711f...`

| Arm | Label | Load start→end | Wall | User CPU | Sys | RSS (KiB) | `fts_prepare` CPU | `fts_finish` wall | Duplicate reuse rows |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 01 | baseline83 | 0.92→15.51 | 109.72s | 1158.15s | 10.97s | 1,904,436 | 23.45s | 18.57s | 79,919 |
| 02 | candidate84 | 15.51→16.34 | 134.81s | 1431.24s | 13.36s | 1,898,088 | 32.89s | 21.66s | 79,884 |
| 03 | candidate84 | 16.34→17.48 | 128.75s | 1334.52s | 12.48s | 2,098,992 | 29.10s | 23.78s | 79,866 |
| 04 | baseline83 | 16.40→19.50 | 123.08s | 1318.09s | 13.43s | 2,215,036 | 28.86s | 20.29s | 79,815 |
| 05 | baseline83 | 19.50→18.74 | 127.87s | 1388.32s | 12.91s | 2,168,696 | 30.90s | 22.12s | 79,787 |
| 06 | candidate84 | 18.74→19.18 | 124.64s | 1389.25s | 12.70s | 2,319,076 | 31.88s | 20.98s | 79,491 |

Median (chỉ để mô tả, **không dùng kết luận**): baseline83 wall 123.08s / user 1318.09s / RSS 2,168,696 KiB; candidate84 wall 128.75s / user 1389.25s / RSS 2,098,992 KiB. Candidate luôn chạy trong giai đoạn load/PSI cao, trong khi baseline có arm 01 chạy ở load 0.92; đường điều kiện không cân bằng giữa hai nhãn. So sánh các arm cùng mức load cao (baseline05 user 1388.32s vs candidate06 user 1389.25s) gần như bằng nhau.

**No-hint path có gì:**
- Mọi arm có `fts_source_span_rows=0`, `fts_overlap_*=0`, `fts_meta_prefix_*=0`.
- `fts_group_key_rows=468569`; duplicate reuse vẫn hoạt động (~79,5–79,9k rows).
- Các file/batch vẫn tạo `field_batch.rows(docs.size())`, `grouped_text_cache`, `meta_cache`, tokenize/group/sorted runs như trong `collection.cc:640-1152`.
- Điểm khác duy nhất của patch **0084** so với 0083 là:
  - vector `overlap_doc_caches` không còn được cấp `std::vector<std::shared_ptr<...>>(docs.size())` vô điều kiện ở `collection.cc` gần `899-903`;
  - chỉ `resize` khi thực sự thấy valid source-span hint trong `prepare_fts_overlap_caches`;
  - thêm bounds check `i < overlap_doc_caches.size()` ở hai use site.
  - Patch `native/patches/0084-lazy-fts-overlap-cache-without-span-hints.patch` chỉ có 3 hunk liên quan overlap cache; không thay đổi tokenizer, grouping, duplicate cache, sorted-run, spill hay finish.
- Vì vậy **0084 không thể là nguyên nhân của khác biệt CPU/wall lớn**. Kết luận đúng là **insufficient data để nói regression hoặc speedup**; chênh lệch chủ yếu hợp lý bởi điều kiện đo/order/scheduling. 0084 vốn là micro-fix vô hại; sau 0085 overlap bị xóa nên thay đổi này cũng không còn ý nghĩa perf.

### 4.4 A/B 0085–0086 — `fts-sorted-run-ab-20261217`

Cùng Rust binary `7958efdc...`; baseline85 SDK `64f869b0...`, candidate86 SDK `b25aeec6...`.

| Arm | Label | Load start→end | Wall | User CPU | RSS (KiB) | `fts_prepare` CPU | `fts_finish` wall |
|---|---|---:|---:|---:|---:|---:|---:|
| 01 | baseline85 | 2.51→16.14 | 131.34s | 1243.91s | 1,946,212 | 29.91s | 23.50s |
| 02 | candidate86 | 16.14→24.58 | 148.28s | 1336.73s | 1,783,168 | 36.19s | 27.36s |
| 03 | baseline85 | 22.77→24.81 | 160.51s | 1592.37s | 2,016,256 | 37.19s | 27.44s |
| 04 | candidate86 | 24.81→22.19 | 195.21s | 1749.17s | 1,525,552 | 45.96s | 36.49s |
| 05 | baseline85 | 22.19→20.20 | 158.47s | 1490.95s | 1,929,368 | 36.22s | 27.40s |
| 06 | candidate86 | 20.20→17.69 | 144.37s | 1487.65s | 2,015,224 | 34.05s | 24.47s |

Counters công việc gần như identical giữa các arm: `fts_input_postings=22167620`, `fts_merge_postings=24544758`, `fts_spill_calls=4`, `fts_spill_bytes=255117131`, `fts_final_buffer_estimated_bytes=515793106`, duplicate reuse ~79,8–80,0k rows. Patch 0086 có thay đổi code-level rõ ràng (bỏ fill `refs` ban đầu, bỏ `rows_sorted` scan, truyền `group_count`), nhưng đo bị confound bởi load/PSI và thứ tự arm; 0087 đã revert 0086 vì chưa có bằng chứng đo sạch. Kết luận: **không dùng A/B này để khẳng định 0086 nhanh/chậm**; có thể giữ ý tưởng code-level nhưng phải đo lại trong điều kiện cân bằng.

---

## 5. Đánh giá từng cơ chế reuse / patch 0070–0084

| Patch / cơ chế | Đánh giá | Bằng chứng và lý do |
|---|---|---|
| **0070** — scalar prepare chỉ field INVERT | **Keep** | Proven loại công việc nguồn: `scalar_prepared_rows` 6.860.632 → 3.682.847 (−46,3%), `scalar_prepare` CPU 2,40 → 1,79s trong diagnostic E2E; không đổi semantics. |
| **0071** — shared grouped exact duplicate | **Keep phần duplicate, nhưng cần tối ưu** | Counter chứng minh giảm tokenize/group thật (~5,15M tokens trong A/B current); exact full-text compare là cần thiết cho correctness. Tuy nhiên còn copy term string khi tạo run cho shared row (`collection.cc:481-486`), copy positions cho mọi row duplicate (`fts_column_indexer.cc:1151-1168`) và convert `shared_ptr`/cache overhead. Chưa có A/B sạch đo net CPU tổng. |
| **0071** — metadata prefix reuse | **Chưa proven net win; nên disable/xóa khỏi active path hoặc redesign zero-copy** | Chỉ có số liệu hinted 0081: 77.530 rows (~16,5%); `text->substr` hai lần (`collection.cc:810,878`), hash/verify prefix, `merge_fts_metadata_and_content` copy term + positions mỗi row (`197-259`). Rust hiện tại không gửi prefix hint nên path không chạy; giữ code là dead/near-dead weight. |
| **0074** — Rust hints + source-span overlap reuse | **Overlap: remove/không dùng; group key: giữ nhưng giảm overhead** | E2E hinted 0081: overlap reuse 155.404 rows, boundary 1.428.992 tokens, cache 28.711 sources / 21.767.797 tokens, fallback 232.978 rows (~49,7%); copy token từ cache và fallback/tokenize boundary vẫn trả giá. 0085 đã xóa overlap experiment khỏi native. Source-span API hiện không được Rust gọi. |
| **0072/0073/0075/0076/0077/0078/0080/0082** — fault injection, scalar atomicity, FTS seal failure propagation, tests | **Keep** | Các patch correctness/fault-injection; không phải reuse perf. 0077/0080/0083 bảo vệ recovery/tombstone/retry semantics, cần giữ test parity. |
| **0079** — reuse counters + k-way merge + sorted-offset/overlap optimizations | **Keep phần counters và k-way merge; overlap parts đã bị thay thế/xóa** | `collection.cc:394-428` k-way heap merge giữ tie order `row_index/term_index`; counters giúp truy vết. Overlap optimization gắn với path đã bỏ ở 0085. Chưa có A/B sạch tách riêng lợi ích k-way merge. |
| **0081** — full-range sorted-run fastpath | **Keep** | `fts_column_indexer.cc:1180-1206`: bỏ hai `lower_bound` khi `consumes_all_rows`; chỉ là giảm tìm kiếm, output semantics giữ nguyên. Lợi ích nhỏ, đo trong các run bị load confound nên chưa có con số tin cậy. |
| **0083** — reopen empty bulk trailing mutable | **Keep** | Sửa correctness/reopen, không phải perf. |
| **0084** — lazy overlap cache vector | **Micro-fix; sau 0085 không còn cần thiết. Không có bằng chứng regression** | Patch chỉ bỏ allocation vector `shared_ptr` theo `docs.size()` khi không có source-span hint và thêm bounds checks; counters/behavior identical. Candidate median cao hơn do điều kiện đo không cân bằng. |
| **0085** — xóa overlap experiment | **Keep việc xóa** | Xóa native overlap code + source-span API/counters; phù hợp kết quả không chứng minh net win trên corpus này. |
| **0086** — group-merge fastpath | **Revert (đã làm ở 0087), chỉ xem lại sau khi đo sạch** | Bỏ fill `refs`/scan và truyền `group_count` là hướng hợp lý về code, nhưng A/B bị load/order confound, counters identical; 0087 revert là đúng về evidence discipline. |
| **0087** — sửa term accounting + drop unproven fastpath | **Keep** | Sửa bug `bulk_est_bytes_` charge term bytes mỗi posting → chỉ một lần per term; đây là accounting correctness thực sự, ảnh hưởng thời điểm spill. |

---

## 6. Phân loại proven / hypothesis / insufficient data

### Proven

- Toàn bộ luồng tokenize/group/sorted-run/spill/merge/persist và các line source ở mục 3.
- `0084` chỉ thay đổi lazy allocation vector overlap cache + bounds check, không thay đổi các nhánh tokenize/group/duplicate/sorted-run/spill/finish.
- Trong A/B 0083/0084 no-hint: `source_span=0`, `overlap=0`, `meta_prefix=0`; duplicate reuse vẫn chạy ~79,9k rows; counters công việc gần như y hệt.
- Trong sync 0085/0086: counters công việc gần như y hệt; host load/CPU PSI thay đổi mạnh theo thứ tự arm.
- `0081` hinted có overlap fallback ~49,7%, meta prefix hit ~16,5%; `0085` đã xóa overlap.
- `bulk_est_bytes_` term accounting bug đã sửa ở 0087.
- `fts_finish_batch_write_bytes` bị chi phối bởi `+64` byte/posting accounting, không phải dữ liệu ghi thật.
- Rust `estimated_fragment_bytes` materialize `to_owned()` cho byte-range fragment; `set_fts_group_key` tạo `CString` mỗi row; native hint vector linear scan/copy.
- 0070 giảm rõ scalar prepared rows và CPU prepare.

### Hypothesis / cần đo sạch

- Mức tiết kiệm CPU/tổng wall của exact duplicate reuse sau khi trừ overhead cache/compare/copy/positions chưa được isolate.
- Lợi ích của streaming k-way merge trực tiếp, bỏ `refs`/multiple scans, bỏ group_count pass, remove validation trùng.
- Lợi ích của arena/`string_view` thay `std::string` per token/term.
- Lợi ích của gộp `flush()` cuối (stats + sealed marker) và giảm re-encode positions ở memory final run — phải giữ recovery contract.
- Ảnh hưởng thực của metadata prefix zero-copy redesign; hiện tại chỉ có số liệu cho implementation cũ có overhead.
- Mức độ ảnh hưởng cụ thể của host/order/PSI tới chênh lệch wall/CPU trong A/B 0083/0084 và 0085/0086; biết là confound nhưng không định lượng được do thiếu thiết kế cân bằng.

### Insufficient data / không dùng

- Per-allocation/heap profiler: chưa có `perf`, jemalloc/heap profile, nên không quy kết chính xác số allocation cho từng hàm; chỉ có source-level mechanism và counters.
- Không có A/B sạch hiện tại cho hành vi Rust hiện tại với prefix/overlap hints — chúng đang dormant; số 0081 là binary hinted khác.
- `fts-hints-off-ab-20261217` không hợp lệ; không dùng kết luận.
- Không có clean repeat để chứng minh 0084 regression hay 0086 speedup.

---

## 7. Đề xuất cải tiến kiến trúc/thuật toán, ưu tiên từ nguồn

### P0 — Loại bỏ công việc dư thừa rõ ràng, ít rủi ro

1. **Rust: bỏ allocation `to_owned()` khi estimate fragment bytes**
   - `storage/types.rs:60-77` hiện gọi `slice_fragment_content`; với byte range tạo `String` copy trong `extraction/service.rs:470-474`.
   - Thay bằng hàm `lexical_fragment_text_len(owner, fragment)` tính metadata length + slice length trực tiếp, không materialize `Content`/`String`.
   - Giữ nguyên window logic `BULK_INGEST_NATIVE_ROW_LIMIT=1024`, `BULK_INGEST_NATIVE_BYTE_LIMIT=32MiB` (`types.rs:15-21`); không đổi estimates semantics ngoài việc bỏ copy.
   - Expected: giảm allocation/copy cho byte-range fragments (diagnostic: 86.819 fragment byte-range); chưa có số CPU đo riêng.

2. **Rust/native: bỏ `CString` per row cho FTS group key**
   - `zvec-rust/src/doc.rs:217-222`: `to_cstring(group_key)?` mỗi row; dùng API length-delimited/borrowed hoặc reuse buffer; native `doc.h:150-172` tránh linear scan bằng field index cố định hoặc small fixed cache.
   - Không đổi group key semantics hay exact compare.

3. **Xóa hoặc gate dead experiment khỏi active native path**
   - Rust hiện tại không gọi `set_fts_prefix_length`/source-span; overlap đã bị 0085 xóa.
   - Cân nhắc xóa metadata-prefix code/API `meta_cache` + `merge_fts_metadata_and_content` khỏi build production nếu chưa có thiết kế mới, tương tự 0085; ít nhất giữ sau gate rõ ràng và không tính là tối ưu perf.
   - Giữ exact duplicate reuse vì có counter giảm work thật.

4. **Native: thay multi-pass sorted-run builder bằng streaming k-way merge trực tiếp**
   - `collection.cc:279-528` hiện tạo `refs(term_count)`, fill refs, scan `rows_sorted`, heap/sort, scan `run_count`, scan `copied_run_term_bytes`, rồi build postings/runs.
   - Thiết kế một pass: heap các cursor `(row_index, term_index)` trên các row đã có terms sorted sẵn; so sánh `(term, row_index, term_index)` đúng thứ tự hiện tại; emit trực tiếp `PreparedFtsTermRun` và `PreparedFtsPostingRef` khi term đổi; không cần `refs` vector và không quét lại terms nhiều lần.
   - Vẫn xử lý `shared_grouped` chính xác: term string có thể giữ pointer/view/copy một lần ở run; không copy positions; cập nhật `prepared_bytes` theo budget trước khi mutate.
   - Đây là mục tiêu trực tiếp vào `fts_prepare_runs` (E2E 0081: 12,17s wall / 9,31s CPU; chưa tách riêng pass nào nhưng là hot path).

5. **Native: gộp validation trùng và giảm copy positions cho duplicate**
   - `insert_bulk_batch` validate mapping `943-984`, rồi `insert_bulk_sorted_runs` validate range/rows `1110-1142` và validate positions từng posting `1214-1230`; chỉ nên validate một lần ở boundary tin cậy hoặc debug-only assert cho internal path.
   - Với row `shared_grouped` (exact duplicate), positions giống hệt nhau; hiện `bulk_positions_.insert` copy toàn bộ positions cho mọi row (`1151-1168`). Có thể cấp một vùng positions dùng chung theo `shared_grouped` pointer/offset và cho `BulkEntry.pos_off` trỏ vào vùng chung, vẫn giữ `doc_id` riêng từng row. Cần test parity positions/doc mapping.
   - Bỏ pass tính lại `group_count` ở `group_sorted_fts_tokens` (`167-176`) bằng cách truyền `group_count` từ caller hoặc trả stats trong một pass; không lặp lại thay đổi 0086 khi chưa benchmark sạch.

### P1 — Giảm chi phí representation và spill/finish

6. **Biểu diễn token/term bằng arena/string_view thay vì `std::string` từng token/term**
   - Hiện `fts::Token`/`PreparedFtsTerm` (`fts_prepared.h:26-36`) chứa `std::string`; 43,5M tokens/20,96M terms trong no-hint A/B tạo rất nhiều allocation/free/move.
   - Có thể dùng một arena char buffer + offset/length hoặc intern term ID trong phạm vi batch; group/sort trên view; chỉ copy/ghi term string khi emit run hoặc spill. Không đổi persisted postings/positions format.
   - Rủi ro trung bình: phải giữ exact lexicographic order, budget accounting 64MiB, và vòng đời `shared_grouped`/run. Cần đo RSS/CPU và tests parity sort tie order.

7. **Nếu muốn giữ metadata-prefix reuse: redesign zero-copy**
   - Không dùng `text->substr` hai lần và `merge_fts_metadata_and_content` copy term/positions cho từng row.
   - Tokenize metadata prefix một lần theo entity/batch (hoặc nhận prefix token range từ Rust), giữ immutable token/term representation; suffix tokenize riêng; tạo sorted-run row bằng cách merge metadata term refs + suffix term refs với position base, không tạo full `PreparedFtsGrouped` trung gian và không copy term string.
   - Chỉ hợp lệ với tokenizer `preserves_newline_boundary()` và exact newline boundary; nếu hit rate vẫn thấp hoặc phức tạp vượt lợi ích, xóa path thay vì giữ cache.

8. **Spill/finish: giảm encode/validate/flush dư thừa**
   - Memory final run hiện decode/encode delta-varint ở `1549-1559`/`1737-1755`; có thể chuẩn bị packed positions một lần hoặc dùng representation packed khi finish; cân nhắc memory budget, không tăng mặc định.
   - Spill reader validate varint in-place (`1614-1641`) và spill ghi packed positions (`1367-1380`): giữ validation để bảo vệ corruption/fault tests, nhưng có thể tránh re-encode/validate lại khi không cần.
   - Hai `ctx_->flush()` (`1957`, `1974`) tạo chi phí wall/IO; E2E 0081 `fts_finish` wall 22,62s > CPU 11,92s. Chỉ thử gộp stats + sealed marker vào cùng cơ chế flush nếu chứng minh được recovery contract bằng crash/fault tests; không được làm yếu durability.
   - Trong `bulk_finish` tránh `bulk_terms_[*term_ptr]` lookup thừa sau sort pointer (`1355`) và tối ưu buffer writes; đây là micro-optimization sau khi đo lại.

### P2 — Giảm work từ nguồn ở mức extraction/batch

9. **Tái sử dụng duplicate rộng hơn trong upstream window hiện có, không thêm persistent cache**
   - Duplicate reuse hiện chỉ trong staging batch; Rust gom window 1024 rows / 32MiB (`storage/types.rs:15-21`, `storage/write.rs:270-339`), nên chỉ bắt ~17% rows dù diagnostic exact duplicate là 223.551 rows / 47,71%.
   - Có thể nghiên cứu group các fragment theo `input_fingerprint`/lexical hash ngay trong planning/extraction buffer hiện có để các bản trùng nằm cùng staging batch, hoặc giảm duplicate compare; không thêm cross-batch persistent cache, không tăng memory budget nếu chưa đo.
   - Metadata chiếm 28,15% lexical bytes và bị lặp per fragment; factorization metadata tokenization ở mức entity/runs có thể giảm tokenize/group mà vẫn giữ persisted text/schema và positions/phrase semantics nếu kiểm chứng tokenizer boundary. Đây là hướng kiến trúc lớn hơn, cần parity tests trước.

10. **Giữ nguyên các correctness patch** 0076/0077/0080/0082/0083 và fault tests; không đánh đổi recovery semantics để lấy perf.

---

## 8. Giới hạn và quyết định cần owner

- Báo cáo này là **investigation-only**; không có source production nào bị sửa, không chạy benchmark mới. Các kết luận perf dựa trên raw artifacts hiện có, và các A/B 0083/0084, 0085/0086 **không đủ điều kiện cân bằng** để kết luận nhân quả.
- Cần owner quyết định:
  1. Có xóa hẳn metadata-prefix/prefix-length API và các phần code dormant khỏi native không, hay giữ để redesign zero-copy;
  2. Có chấp thuận hướng tối ưu P0 (no-alloc estimate, bỏ `CString`, streaming sorted-run, remove validation/copy positions) để triển khai và đo lại trong môi trường cân bằng không;
  3. Có muốn giữ exact duplicate reuse hiện tại khi chưa có A/B sạch đo net gain, hay chỉ giữ sau khi tối ưu representation/downstream copy.
- Đề xuất phép đo tiếp theo nếu được phép: cùng một Rust binary/SDK, cân bằng thứ tự arm hoặc chạy cô lập, ghi CPU time + counters + allocator profile; ưu tiên đo tách `fts_prepare_runs`, duplicate verify/copy, spill/finish wall; không dùng wall/user trong điều kiện load lệch.
