# Cơ hội thuật toán trong native — 2026-12-13

**Trạng thái:** phân tích + đề xuất lúc viết; **chưa có thay đổi code nào cho các mục ở đây tính đến cuối ngày 2026-12-13** (đợt việc hôm đó chỉ gồm các bản sửa W1/W3/G1/G3/F4 đã ghi trong io-audit/post-snapshot — không mục thuật toán nào trong tài liệu này được triển khai). Mục 1 (HNSW) vẫn là ứng viên số 1 cho phần CPU chưa rõ nguyên nhân; con số 74% CPU chưa giải thích vẫn chưa có phép đo tách riêng.
**Mục đích:** trả lời "có chỗ nào dùng thuật toán để cải thiện hiệu năng không", dựa trên code tại pin `8f6d600` + patch tới 0028 và số đo run18/run19.
**Liên quan:** [audit IO đường ghi](native-write-path-io-audit-20261213.md) (W1–W6), [audit waste](native-and-rust-waste-audit-20261213.md), [bottleneck design](bottleneck-design-rust.md).

Nhãn: **[đo]** số đo từ artifact; **[code]** đọc source; **[suy luận]** giả thuyết chưa tách được bằng số đo.

---

## 0. Ràng buộc xuất phát

- Run18/run19: pass ~470 s, streaming 425–444 s; chuỗi commit **gần đơn luồng** (song song công việc 1,08), CPU/elapsed 0,56.
- CPU process 2.343 core·s (run18) nhưng chỉ ~26% có timer ⇒ **~74% CPU không biết thuộc stage nào** [suy luận: vector build + RocksDB + Arrow + thread pool].
- 39–42 commit rollover giữ 115–132 s wall với CPU gần 0 ⇒ phần lớn là chờ I/O, không phải tính toán.
- Index 4,3 GB: `scalar.*.ipc` 2,22 GB, `proxima` 1,16 GB, rocksdb `sst` 0,93 GB.

Hệ quả: thuật toán chỉ đáng làm nếu nó **giảm CPU** (74% chưa rõ) hoặc **giảm byte/IO trên đường ghi** (phần đã rõ). Dưới đây xếp theo mức bằng chứng.

---

## 1. HNSW build — ứng viên số 1 cho CPU chưa rõ

**Hiện trạng [code].**

- Fragments dùng `IndexParams::hnsw(metric, 50, 500)` — **M = 50, efConstruction = 500** (`rust/crates/zg-engine/src/storage/fragments/mod.rs:877`). Entities không có vector field.
- Build là chèn từng node theo kiểu FAISS (`src/core/algorithm/hnsw/hnsw_algorithm.h:63 add_node`, level sinh theo `get_random_level`).
- `HnswDistCalculator` đã mang sẵn `batch_distance_` (`hnsw_dist_calculator.h:60`) nhưng đường build không thấy dùng.

**Chi phí kỳ vọng [suy luận].** Chi phí insert ∝ `efConstruction × log N`; bộ nhớ/kích thước ∝ `M`. Với M=50, link chiếm ~2M×4 B = 100 link/node ≈ **~400 MB** trong 1,16 GB `proxima` của run18 — đây cũng là nguồn reserve/zero-fill (W2).

**Các đòn thuật toán.**

| # | Đòn | Kỳ vọng | Rủi ro | Đo bằng |
|---|---|---|---|---|
| A1 | **Batched/blocked distance** trong build: tính distance cho tập candidate 16–32 bằng `batch_distance_`/SIMD thay vì từng cặp | 2–4× CPU build, **recall không đổi** | thấp | CPU build, recall@k giống hệt |
| A2 | **Bulk graph construction** (NN-descent, hoặc Vamana two-pass: random init → refine + α-pruning) thay insert tuần tự | 2–5× build, cùng bộ nhớ cho recall tốt hơn | trung bình–cao (đổi builder) | build CPU, recall@k, size |
| A3 | **M=32/efC=200** (kèm A1/A2) | build nhanh hơn, `.proxima` nhỏ ~250 MB ⇒ IO giảm | thấp, **phải đo recall** | recall@k, latency, size |
| A4 | **Quantized construction** (SQ8/RabitQ) cho pha candidate, rerank full-precision top-k | giảm bandwidth, build + query nhanh | trung bình (recall) | recall@k, latency |

Thứ tự: A1 → A3 → (A2 hoặc A4 tuỳ recall). Tất cả đều **không đổi format file**.

---

## 2. Mã hoá cột — giảm byte trên đường ghi

**Hiện trạng [đo]+[code].** `scalar.*.ipc` 2,22 GB = hơn nửa index, ~1 KB/doc cho ~65k doc/segment, ghi qua Arrow IPC không buffer (W3). Đây là forward data dạng cột nhưng **chưa dùng mã hoá columnar**.

**Đòn thuật toán (không đổi ngữ nghĩa đọc/ghi API):**

- **Dictionary encoding** cho cột chuỗi ít phân biệt (`kind`, `language`, model id, path segment) + **RLE** cho giá trị lặp.
- **Bit-packing** cho cột số (u32 → độ rộng thực) thay vì 4 B cố định.
- **Front-coding** cho danh sách đã sort (path, term dictionary): chia sẻ prefix.
- **Elias-Fano / bitpacked positions** thay varint cho posting list dài (FTS): giảm byte và decode nhanh hơn cho list lớn.

**Kỳ vọng:** 30–60% trên 2,22 GB ⇒ giảm trực tiếp byte ghi (đang là nút thắt) và giảm page-cache pressure. **Đánh đổi thật**: CPU encode/decode tăng; phải đo cả hai chiều trên harness nhỏ.

---

## 3. Trùng lặp text giữa `entities` và `fragments` — đòn cấu trúc

**[đo]** entities 1,3 GB + fragments 3,0 GB; text/field xuất hiện ở cả hai. Về thuật toán đây là bài **normalize + reference**: fragment trỏ `(entity_id, byte_range)` vào forward block của entity, hoặc dùng chung chunk dictionary.

Tiết kiệm lớn nhất trong tất cả mục, nhưng là **đổi format + migration** (đọc index cũ, rollback, parity). Chỉ làm như dự án riêng, không trộn vào tối ưu IO/CPU.

---

## 4. Thuật toán điều khiển (scheduling), không phải tính năng

- **Group metadata commit:** gộp N publish thành một version write. Hiện `VersionManager::flush()` (`src/db/index/common/version_manager.cc:277`) tạo MANIFEST mới rồi xoá file cũ **mỗi rollover** ⇒ create/delete trên CoW fs, cộng vào chi phí stall W5.
- **Adaptive segment sizing:** `segment_max_docs` cố định 65.536 (`rust/crates/zg-engine/src/domain/workspace.rs:15`). Chọn theo tốc độ ghi và chi phí seal đo được; hoặc **deferred seal** (state machine "sealed-but-building") để lấy lại ~20% wall.
- **Cost-model flush policy** trong `CommitSink` (Rust): hiện flush theo ngưỡng row/byte cố định; dùng latency quan sát để quyết định gộp batch và giảm stall biên.

---

## 5. Query: thuật toán đồng thời

15/16 query chạm trần 30 s trong run18/run19. Đây là bài **MVCC/generation**: reader đọc version đã publish trong khi builder ghi version mới, dùng segment list + refcount đã có ở native, thay cho admission barrier độc quyền (P2). Phần native cần một **snapshot handle bất biến**, không phải feature người dùng.

---

## 6. Không nên làm

- Viết ANN mới từ đầu, hoặc đổi format index trong cùng thay đổi với tối ưu.
- Chỉ lượng tử hoá mà bỏ rerank full-precision (mất recall không đo được).
- Bật nén mặc định: receipt cũ `fresh-build-20261212-v4` cho RSS −21,8% nhưng wall +32,2%.
- Tối ưu theo cảm giác trước khi biết 1.700 core·s nằm ở đâu.

---

## 7. Thí nghiệm đề xuất (rẻ → đắt), kèm tiêu chí chấp nhận

| Bước | Việc | Corpus | Chấp nhận |
|---|---|---|---|
| E1 | Đo **CPU theo thread** (`/proc/PID/task/*/stat` + `comm`) trong 1 run có profile | Ricons hoặc 3k file | biết % CPU của HNSW build vs RocksDB vs Arrow vs pool |
| E2 | A/B HNSW (50,500) vs (32,200) | tập fragment cố định (~100k vector) | build CPU, size, **recall@k**, latency; recall không giảm quá ngưỡng đã đặt trước |
| E3 | Bật `batch_distance_` trong build, giữ nguyên tham số | như E2 | CPU giảm, recall **giống hệt** (cùng graph) |
| E4 | Prototype dictionary+RLE cho 2 cột scalar | 1 segment | size, read latency, roundtrip parity |
| E5 | Group commit metadata (gộp version write) | harness nhỏ có rollover | stall count/blocked seconds giảm, crash/reopen đúng |

**Không** dùng wall tuyệt đối để xếp hạng khi host còn tải (run18/19 load 4–13); dùng structural counter (`syscw`, bytes, blocked seconds, build CPU, recall) trước, rồi một e2e có gate.

---

## 8. Gap đo

- Chưa có per-thread attribution của ~1.700 core·s (E1 là điều kiện tiên quyết của A1–A4).
- Chưa có recall@k baseline trên corpus Ricons ⇒ mọi thay đổi HNSW hiện chưa có ngưỡng chấp nhận; phải chốt query set + ngưỡng **trước** khi đổi tham số.
- `proxima` 1,16 GB: chưa tách link table vs vector data vs reserve (cần đọc header/meta của file).
- Mọi so sánh run vẫn là 1 run/điều kiện.

---

## 9. Trade-off của từng đòn (bổ sung sau khi bị hỏi)

Không có đòn nào miễn phí. Bảng dưới ghi cái **mất**, không chỉ cái được.

| Đòn | Được | Mất / rủi ro | Không đáng khi |
|---|---|---|---|
| **A1** batch distance | giảm hằng số vòng trong (efC=500 × log N lần so sánh) | phải gom vector candidate vào buffer liền mạch (copy/indirection có thể ăn mất lợi ích SIMD); +buffer mỗi inserter × 20 worker; kernel SIMD đổi thứ tự cộng ⇒ **graph có thể khác**, recall không còn "giống hệt" | E1 cho thấy HNSW build <15–20% CPU, hoặc distance bị chặn bởi random access chứ không phải ALU |
| **A2** bulk construction | 2–5× build, chất lượng graph tốt hơn ở cùng efC | cần **toàn bộ** vector + adjacency trong RAM (đúng hướng ngược với P3: variant bỏ builder nhanh hơn nhưng RSS +72%); mất đường insert tăng dần ⇒ phải duy trì 2 builder (fresh bulk vs segment có upsert); segment chưa build xong thì chưa search được (dính deferred seal) | chưa có ngân sách RSS; hoặc chưa chứng minh build là phần lớn CPU |
| **A3** M=32/efC=200 | build nhanh ~2,5×, link bytes −~36% | **recall giảm** ở cùng efSearch (M chặn trần kết nối, không bù được hoàn toàn bằng efSearch); query có thể phải tăng efSearch ⇒ mất lại latency; index cũ phải rebuild; so sánh với run18/19/21 mất hiệu lực | chưa có baseline recall@k trên query set cố định — hiện **chưa có**, nên A3 chưa được phép chạy |
| **A4** quantized build | giảm bandwidth, build/query nhanh | chọn candidate trên distance xấp xỉ ⇒ graph xấu hơn; cần rerank full-precision (thêm CPU); thêm bộ nhớ bản quantized + training/calibration; cộng dồn với A3 thành mất recall kép | chưa chứng minh memory-bandwidth là nút thắt (E1) — hiện chưa có bằng chứng |
| **Mã hoá cột** | 30–60% byte `scalar*.ipc` (con số này là ước lượng, chưa đo) | CPU encode khi ghi **và decode khi đọc**; đổi format ⇒ cần version/migration/rollback, và có thể phá giả định mmap/CRC của W2; dictionary vô dụng với cột cardinality cao (`path`, `pk`, text), front-coding cần thứ tự sorted mà cột không có; **cùng loại trade với nén đã bị loại** (RSS −21,8%, wall +32,2%) | sau W1/W3, syscall ghi không còn là nút thắt ⇒ lợi ích còn lại chỉ là page-cache/đĩa; nếu mục tiêu là dung lượng thì đó là việc ops, không phải thuật toán |
| **Dedup text entity/fragment** | tiết kiệm lớn nhất về byte | indirection khi đọc; entity đổi text ⇒ range trong fragment thành dangling (cần CoW/relocation); GC/compaction bị ghép vòng đời hai cấu trúc; phá tính độc lập segment (drop fragment phải kiểm ref); migration + rollback | làm chung với bất kỳ tối ưu IO/CPU nào — phải là dự án format riêng |
| **Group metadata commit** | bớt create/delete MANIFEST trên CoW fs mỗi rollover | **ít điểm publish bền** hơn ⇒ crash mất nhiều việc hơn/redo lâu hơn; dữ liệu mới hiện ra muộn hơn; trần lợi ích = 39–42 rollover × cost/write (nếu ~50 ms thì chỉ ~2 s) | chưa có test crash/reopen đúng (chính là cổng W5 đã đặt) |
| **Adaptive segment size** | giảm stall rollover hoặc giảm seal | segment lớn ⇒ seal lâu + RSS cao hơn; nhỏ ⇒ nhiều stall; controller dễ dao động khi tải đồng cư 4–13; layout đĩa đổi ⇒ so sánh benchmark mất hiệu lực; tương tác với cap builder (P3) | chưa có cost model đo được của seal/rollover |
| **Cost-model flush (Rust)** | giảm stall biên, gộp batch tốt hơn | đánh đổi tail latency ↔ throughput; dưới tải biến thiên controller khó ổn định; thêm state phải suy luận trong đường crash; queue hiện đã bounded nên trần lợi ích nhỏ | chưa đo được stall biên thực tế lớn hơn nhiễu |
| **MVCC/query snapshot** | bỏ admission barrier, query không chờ pass | hai generation cùng resident (RSS); refcount/GC khi reader giữ snapshot; crash consistency của generation; **đổi ngữ nghĩa**: đọc stale là quyết định sản phẩm, không phải patch hiệu năng; không sửa nguyên nhân (writer lock giữ cả pass) | khi owner chưa chốt stale-read semantics — hiện đúng là chưa chốt |

**Sửa lại hai nhận định quá mạnh trong bản trước:**

- A1 "recall không đổi" và E3 "cùng graph": chỉ đúng nếu kernel batch cho distance **bit-identical** với đường scalar (cùng accumulator, cùng FMA, cùng thứ tự). Thực tế thường không đảm bảo ⇒ tiêu chí phải là "recall@k không giảm quá ngưỡng + so edge-set", không phải "giống hệt".
- A3 "rủi ro thấp": sai — recall là rủi ro sản phẩm, không phải kỹ thuật. Chỉ được coi là thấp sau khi có baseline recall và ngưỡng chấp nhận.

**Trade-off xuyên suốt:** mọi đòn đổi chất lượng (A2–A4, mã hoá cột, dedup) đều làm số run18/19/21 **hết so sánh được**; và vì 74% CPU chưa được quy stage, làm A1–A4 trước E1 có rủi ro tối ưu một phần nhỏ. E1 vẫn là cổng đầu tiên, không phải bước tùy chọn.
