# Audit IO đường ghi native — 2026-12-13

**Trạng thái:** điều tra + đo lúc viết; cập nhật xử lý W1–W6 và các mục liên quan đến cuối ngày 2026-12-13 ở §13 bên dưới (W1/W3 đã sửa từ 0029/0030, G1/G3 từ 0031).
**Phạm vi:** đường ghi của `native/` (segment dump/seal, FTS spill, scalar `.ipc`, vector `.proxima`, version metadata, RocksDB) và cách nó tương tác với driver Rust (`CommitSink`).
**Bằng chứng chính:** e2e run18 (`/tmp/zgprof-e2e-run18/`, SDK 0027) và run19 (`/tmp/zgprof-e2e-run19/`, SDK 0028), hai workload nhỏ tái lập có `strace`/resource profile, và code tại pin `8f6d600` + patch tới 0028.
**Bản lưu bằng chứng:** `~/.cache/zvec-grep/io-investigation-20261213/` (strace log, resource profile của workload nhỏ, trace test glibc).

Nhãn bằng chứng dùng trong tài liệu: **[đo]** = số đo trực tiếp từ artifact/trace; **[code]** = đọc source tại pin hiện tại; **[suy luận]** = giả thuyết chưa tách được bằng số đo.

---

## 0. Bối cảnh: wall của run18 nằm ở đâu

Run18 (release, gate PASS, entities 1.166.508 khớp tuyệt đối), pass 469,5 s:

| tầng | thời gian | ghi chú **[đo]** |
|---|---:|---|
| head (open + scan) | 16,5 s | `index_pipeline_start` → `scan_diff_complete` |
| streaming | 425,2 s | 16,54 → `candidate_ingest_end` 441,72 |
| tail | 27,7 s | finalize/seal 13,9 + close 1,3 + publish 12,0 |

Trong streaming, chuỗi commit gần như đơn luồng: 2.080 commit, `Σelapsed` 458,2 s, `Σthread_cpu` 257,7 s ⇒ **CPU/elapsed 0,56**, độ song song công việc 1,08 (458,2/425,2). Hai slot của `MAX_IN_FLIGHT_FLUSHES = 2` (`rust/.../pipelines/indexing/pipeline.rs:1673`) không tạo ra 2 luồng làm việc vì native serialize trên `write_mtx_`.

Thời gian "blocked" (elapsed − CPU) của đường commit: 200,6 s; **39 commit (1,9%) giữ 115,3 s** (>1 s mỗi lần). Các cụm này cách nhau ~131k row tổng = 2 collection × `DEFAULT_SEGMENT_MAX_DOCS = 65_536` (`rust/crates/zg-engine/src/domain/workspace.rs:15`) ⇒ chúng là **rollover**, không phải batch size. Commit tệ nhất: 5,5 s wall nhưng chỉ 0,18 s CPU.

### Run19 (SDK 0028) — cùng pattern

> **Cập nhật (0029/0030):** W1 và W3 đã được sửa và kiểm chứng lại — xem `post-snapshot-audit-20261213.md` (G1–G4) và mục trạng thái trong §2/§4 dưới đây. Run19 vì vậy không còn đại diện cho dist hiện tại (`f8e4124c`).

0028 thêm owned-upsert ABI, fresh-bulk preflight, bulk fetch và FTS mid-term batch flush; **không** đụng spill buffer, Arrow stream hay writer `.proxima` (kiểm patch: không có `setvbuf`/`FileOutputStream`/`proxima`).

| chỉ số | run18 (0027) | run19 (0028) |
|---|---:|---:|
| pass / streaming | 469,5 s / 425,2 s | 470,1 s / 444,3 s |
| `Σelapsed` / `ΣCPU` commit | 458,2 s / 257,7 s | 497,5 s / 269,3 s |
| blocked (elapsed − CPU) | 200,6 s (44%) | 228,2 s (46%) |
| commit >1 s blocked | 39 → 115,3 s | 42 → 132,4 s |
| app ghi trong ingest (`wchar`) | 4.747 MB | 4.756,8 MB |
| device (`write_bytes`) | 7.580 MB (1,60×) | 6.988,5 MB (1,47×) |
| write syscall | 1.260.888 | 1.266.261 |
| KB/write | 3,76 | 3,76 |

Kết luận: granularity 4 KB và stall rollover **không** phải hệ quả của 0027 và **không** được sửa bởi 0028; amp thay đổi giữa hai run là trạng thái FS/CoW, không phải code.

---

## 1. Tóm tắt phát hiện

| ID | Phát hiện | Bằng chứng | Chi phí đo được | Rủi ro sửa |
|---|---|---|---|---|
| **W1** | FTS spill xin buffer 1 MiB nhưng glibc cấp 4 KB → ghi 4 KB/lần | [đo]+[code] | ~250× số syscall của spill | thấp — **đã sửa 0029** |
| **W2** | `.proxima` ghi 4 KB và zero-fill phần reserve | [đo]+[code] | ~0,5 GB zero + ~125k syscall ở run18 | trung bình (read path) |
| **W3** | Arrow IPC dùng `FileOutputStream` không buffer | [đo]+[code] | ~150–270k syscall cho 2,22 GB `.ipc` | thấp — **đã sửa 0030** |
| **W4** | btrfs metadata DUP + fs 96% đầy khuếch đại device writes | [đo]+[suy luận] | app 4,75 GB → device 7,58 GB (1,60×); workload nhỏ 3,0× | vận hành |
| **W5** | `dump()` + seal scalar/FTS + version flush nằm trong `write_mtx_` | [code]+[đo] | 115,3 s/27% streaming | cao (correctness) |
| **W6** | RocksDB: nhiều SST 8 MB rời, `TODO: enable compression`, manifest 512 KB/DB | [code] | chưa tách được khỏi W4/W5 | thấp nhưng phải đo |

Tổng: app ghi 4.747 MB trong streaming nhưng device nhận **7.580 MB** với **1.260.888 write syscall = 3,76 KB/syscall** **[đo]**.

---

## 2. W1 — `setvbuf(out, nullptr, _IOFBF, 1<<20)` không có tác dụng

**Xác nhận trong code [code].** `src/db/index/column/fts_column/fts_column_indexer.cc:939` (spill, hàm `bulk_spill()` từ `:920`) và `:1142` (reader khi merge) đều:

```c
std::setvbuf(out, nullptr, _IOFBF, 1 << 20);
```

**Bằng chứng đo [đo].** Trên glibc của máy (2.44), chương trình 5 dòng:

```
setvbuf(f, NULL, _IOFBF, 1 MiB) → write(4096)×15 + write(61440)×15 + write(65536)
setvbuf(f, buf,  _IOFBF, 1 MiB) → write(1048576)×1
```

Khi `buf == NULL`, glibc cấp buffer theo `st_blksize` (4096) chứ không theo `size`. Trace workload nhỏ xác nhận đúng hệ quả: `bulk_runs/run_0.bin` = **332 lần write 4096** + 1 lần 175 byte cho file 1,36 MB **[đo]**.

**Tác động.** Spill là chặng ghi tuần tự lớn nhất của FTS; mỗi 4 KB là một syscall + một extent/CoW unit. Với run18, FTS `sst` cuối là 0,93 GB nên lượng spill cùng bậc **[suy luận]** — tức ~10⁵ syscall cho một file lẽ ra chỉ cần ~10².

**Cách sửa.** Cấp buffer thật (heap 1 MiB) và truyền con trỏ, hoặc dùng `std::ofstream` với `rdbuf()->pubsetbuf` cùng buffer; thêm assert `setvbuf(...) == 0`. Áp dụng cho cả reader `:1142` (đọc 4 KB/lần cũng làm tăng syscr).

**Kiểm chứng.** Byte-parity của run file (format spill v2), seal/merge ra cùng key/value, restart sau crash giữa spill, và số `syscw`/`wchar` của pha seal trước/sau. Harness ở §8 chạy ~5 s.

---

**Trạng thái (0029):** đã sửa — `bulk_spill` và `RunReader` truyền buffer tự cấp 1 MiB cho `setvbuf`, kiểm mã trả về, buffer reader sống cùng `FILE*`. **[đo]** harness 80 file trên SDK `f8e4124c`: spill run còn **2 write** (311 KB + 1 MiB) thay vì 332×4 KB; RSS tradeoff: 1 MiB/reader (xem G1).

## 3. W2 — `.proxima`: ghi 4 KB và zero-fill reserve

**Bằng chứng đo [đo].**
- Trace workload nhỏ: 512 lần `write(…, 4096)` vào `embedding.index.3.proxima`; **514/518 trang là toàn zero**.
- File thật trong workload nhỏ: 5,4 MB, **chỉ 6,6% byte non-zero**, có một run zero dài 3,2 MB.
- Index thật run18: `fragments_bf8b/3/embedding.index.7.proxima` 62,7 MB, 55,9% non-zero ⇒ trong 1,16 GB `proxima` có **~0,5 GB là zero được ghi thật** (~125k syscall).

**Xác nhận trong code [code].** `ailego::File::write` (`src/ailego/io/file.cc:209`) chỉ là một `write()`/lần gọi (chia block 1 GiB), nên granularity 4 KB do tầng gọi quyết định. Reserve capacity của vector index dùng hằng số dạng `kMinReserveDocCnt = 4096` / `kTriggerReserveCnt = 4096` (`src/core/algorithm/vamana/vamana_context.h:357-358`) và buffer tối thiểu 4 KB (`src/ailego/buffer/block_eviction_queue.cc:38`). **[suy luận]** đường ghi reserve đang đi qua writer trang 4 KB thay vì `ftruncate`/`fallocate`.

**Cách sửa.** (a) reserve bằng `ftruncate` (sparse; đọc trả zero như cũ) hoặc `fallocate`; (b) với fresh build đã biết chính xác số doc, cấp đúng capacity thay vì reserve 4.096; (c) gom write ≥256 KiB trước khi gọi `File::write`.

**Rủi ro.** Read path/`mmap` có thể dựa vào kích thước file và nội dung zero; sparse hole đọc ra zero nên tương đương về nội dung, nhưng phải kiểm tra: `mmap` + `MAP_POPULATE`, checksum/CRC có tính trên trang chưa ghi hay không, và hành vi khi file ngắn hơn reserve kỳ vọng.

**Kiểm chứng.** Hash file `.proxima` (hoặc hash index sau khi đọc lại) phải **giống hệt** trước/sau; search trả cùng kết quả; `st_blocks` giảm; `syscw` giảm.

---

## 4. W3 — Arrow IPC không buffer

**Xác nhận trong code [code].** `src/db/index/storage/chunked_file_writer.cc:30` và `src/db/index/storage/arrow_ipc_writer.cc:52,110` đều mở `arrow::io::FileOutputStream::Open(path)` — `FileOutputStream` của Arrow không buffer, mỗi buffer IPC = một write.

**Đo [đo].** Workload nhỏ: `scalar.N.ipc` 8,2 KB/write (entities 22,4 KB/write). Run18 có 2,22 GB `.ipc` ⇒ **[suy luận]** ~150–270k syscall.

**Cách sửa.** Bọc `arrow::io::BufferedOutputStream(stream, 1 << 20)` (hoặc `set_buffer_size`) trước khi tạo `MakeFileWriter`/`ArrowIpcWriter`. Format file không đổi ⇒ byte-parity phải giữ nguyên.

**Kiểm chứng.** `sha256` của từng `.ipc` trước/sau phải bằng nhau; đọc lại bằng Arrow reader; `syscw` giảm.

---

**Trạng thái (0030):** đã sửa — cả `ArrowIpcWriter` (insert + insert_batch) và `IpcChunkedWriter`/`ParquetChunkedWriter` bọc `FileOutputStream` trong `BufferedOutputStream` 1 MiB. **[đo]** cùng harness: `.ipc` còn **4 write** (4 KB–985 KB) thay vì 108×~8 KB. Lưu ý: `Close()` của buffered stream chỉ flush, fd đóng khi `shared_ptr` huỷ (G3); byte-parity là bằng chứng thủ công (G4).

## 5. W4 — btrfs là amplifier, không phải nguyên nhân gốc

**Đo [đo].**
- Run18 streaming: `wchar` 4.747 MB → `write_bytes` 7.580 MB (**1,60×**); seal 39 → 93 MB; publish 0 → 57 MB.
- Workload nhỏ trên btrfs (307 file, 2.227 entities, `ZG_SEGMENT_MAX_DOCS=1000`): app 33,83 MB → device **101,82 MB (3,0×)**; riêng `storage_opened` 1,18 → 12,24 MB (10,4×), `scalar_seal` 1,52 → 13,86 MB (9,1×).
- Đối chứng: ghi 200 MB tuần tự vào một file trên cùng fs, chunk 4 KiB / 64 KiB / 1 MiB ⇒ **amp 1,00× cả ba**. Vậy granularity một mình **không** tạo amp.

**Trạng thái FS tại thời điểm đo [đo].**

```
btrfs trên LUKS /dev/mapper/cryptroot   Data single, Metadata DUP (ratio 2,00)
metadata  4,82 / 6,00 GiB (80%)         data 428 / 448 GiB (95,6%)
device allocated 459,92 / 459,92 GiB    unallocated 1,00 MiB, free 19,65 GiB
```

**Diễn giải [suy luận].** Amp đến từ metadata/transaction/chunk-allocation trên fs gần đầy (metadata DUP ⇒ mọi metadata ghi 2 lần) chứ không từ chunk size. Nhiều file nhỏ + create/delete (mỗi rollover tạo MANIFEST mới, xoá file cũ — W5) làm số transaction item tăng, kéo theo metadata.

**Cách xử lý.** Vận hành: giải phóng dung lượng (fs đang 96% đầy, chỉ 1 MiB unallocated), hoặc đặt index trên subvolume riêng; cân nhắc `chattr +C` (nodatacow) cho thư mục index vì index rebuild được. Không phải thay đổi code, nhưng nó bóp méo mọi số đo wall/IO nếu bỏ qua.

---

## 6. W5 — seal + version metadata vẫn nằm trên write path (115,3 s)

**Xác nhận trong code [code].** `src/db/collection.cc:2169-2208` (`switch_to_new_segment_for_writing`) chạy **trong `write_mtx_`** của `write_impl` (`:2087-2100`):

```
writing_segment_->dump();                 // segment.cc:2517-2540
  flush_locked();                         // forward blocks
  invert_indexers_->seal();               // scalar
  dump_fts_indexers() -> seal_all();      // FTS merge spill -> sst  (:5197-5202)
segment_manager_->add_segment();
Segment::CreateAndOpen(...);
version_manager_->apply(version); version_manager_->flush();   // version_manager.cc:277
```

`VersionManager::flush()` ghi **MANIFEST mới rồi xoá file cũ** — mỗi rollover một cặp create/delete. 0026 chỉ chuyển **vector build** xuống builder nền; phần seal còn lại vẫn đồng bộ.

**Đo [đo].** 39 commit >1 s nằm đúng chu kỳ ~131k row; tổng 115,3 s, CPU ~0,1–1,5 s mỗi lần ⇒ chờ I/O. Đây là mục wall lớn nhất còn lại và trùng với **N3** trong [audit waste](native-and-rust-waste-audit-20261213.md) (mục N3) và **P3** trong [bottleneck design](bottleneck-design-rust.md) (mục P3).

**Hướng sửa (theo thứ tự ít rủi ro).**
1. Gộp version flush: chỉ ghi MANIFEST khi cần (theo byte/thời gian hoặc khi tail), hoặc dùng một version-log append-only + compaction định kỳ. Phải giữ ngữ nghĩa crash/reopen và lazy reload của 0023/0025.
2. Chuyển seal scalar/FTS ra khỏi `write_mtx_`: segment sau `dump()` ở trạng thái "sealed-but-building" (read path trả lỗi/lazy-seal rõ ràng hoặc đọc từ forward đã flush), builder nền hoàn tất rồi publish. Đây là **thay đổi ngữ nghĩa**, cần thiết kế trạng thái + test crash.
3. Chỉ khi (1)+(2) không đủ: giảm tần suất rollover (tăng `segment_max_docs`) — đổi hành vi/GC, phải đo cả RSS và tail.

**Tiến độ bậc (1) (2026-12-13 tối, session P2/P1/W5).** Đã land phần gộp flush an toàn duy nhất xác định được bằng đọc recovery path: flush ở cold-publish của rollover builder (`collection.cc` `build_and_publish_rolled_segment`, không phải flush ở switch) nay gộp theo đợt — chỉ flush mỗi 8 publish; builder-stop flush và flush ở optimize-entry (đường drain hiện hữu) chặn đuôi chưa persist. Cơ sở an toàn là chính comment/thiết kế hiện hữu tại điểm đó: output files đã bền, meta in-memory đi trước đĩa là trạng thái đã được chấp nhận khi persist lỗi, và reopen hồi phục qua meta cũ + seal-time build (0023/0025). Flush ở `switch_to_new_segment_for_writing` **không** gộp: meta của writing segment mới chưa có đường hồi phục tương đương khi MANIFEST còn trỏ segment cũ, và chưa có test crash chứng minh ngược lại. Các flush schema-change/init giữ nguyên (hiếm và là điểm bền ngữ nghĩa). Bản đầu của thay đổi này flush-khi-builder-idle bị loại bằng đo đếm (builder theo kịp tốc insert nên không giảm lần ghi nào); điều kiện chốt là mỗi-8-publish như trên. **Đo [đo]**: corpus tổng hợp 200 file/8.000 entities với `ZG_SEGMENT_MAX_DOCS=1000` (strace `openat O_CREAT` trên file `manifest.<n>` của VersionManager — tách khỏi MANIFEST của RocksDB con): collection fragments 26→20 lần ghi (publish flushes 7→1), entities/files/directories không đổi, tổng 51→45; entities khớp tuyệt đối 8.000 hai phía, suite bulk_rollover/service PASS trên SDK mới. Ở quy mô run18 (39 rollover) kỳ vọng tiết kiệm ~38 lần ghi manifest dưới `write_mtx_` trong lúc streaming; phần còn lại (switch/init/optimize flushes) không đổi.

**Tiến độ bậc (2) (2026-12-14, lane A/B/C qua subagent + review độc lập).** Đã land `0035-deferred-scalar-fts-seal` (commit `d8783010` trên main sau cherry-pick từ exp worktree): ở WAL-free writable (fresh-bulk) rollover, switch chỉ còn `dump_forward()` đồng bộ; scalar/FTS seal chuyển xuống rollover builder (trước vector build, publish meta đã seal theo khuôn cold-publish + bộ đếm flush 0034) hoặc lazy-seal ở lần chạm scalar/FTS đầu tiên (`seal_mtx_` serialize builder/lazy). Meta đã publish giữ writing-block rỗng làm sentinel pending-seal; crash trong cửa sổ đó → writable reopen chạy `reseal_indexes_from_forward` (quét forward, build block scalar/FTS mới, bỏ cả thư mục dở, swap meta một lần), read-only reopen từ chối lớn tiếng. Optimize switch cũng enqueue trong switch + drain lần hai trước phase 2 (lỗi này bị test bắt ở build đầu tiên của lane: segment pending vĩnh viễn nếu thiếu). Đo [đo]: harness cưỡng-rollover (segment=1000, debug, n=1): không thắng wall ở quy mô nhỏ (backlog ép ngược insert), entities khớp 69.608, reopen search đúng; e2e run24 trên SDK 0035 pass wall 221,1s vs run23 275,0s cùng phạm vi quét 13.912/398.412 (mỗi nhịp một lần, tải máy khác nhau — ghi nhận là cải thiện quan sát được, không tách riêng đóng góp). **Residual chưa phủ**: đường reseal-from-forward chưa chạy end-to-end lần nào (cửa sổ pending không tới được bằng kill-9 qua zg staging; đã đối chiếu quy ước doc_id với đường tạo index gốc và bắt được lỗi sentinel ở build đầu, nhưng cần native fault-injection test để khẳng định); lazy-seal fail bị nuốt (trả indexer chưa seal, search có thể thiếu hit của segment đó tới lần seal thành công kế tiếp, có LOG_ERROR); đọc read-only collection đang có segment pending sẽ fail mở cả collection (định nghĩa theo §6 mục 1). Lane B (prepare) và lane C (commit cost) cùng đợt: B land phần bỏ clone fingerprint/embed-input + fast-path utf16 (thắng ở timer mục tiêu, không tuyên bố wall); C âm tính có đo (batching directory writes không lợi ích, đã revert) — xem bottleneck-design.

**Addendum thiết kế cho bậc (2) — deferred seal (chưa triển khai, session W5 chỉ mới làm bậc (1)).** Hiện `SegmentImpl::dump()` = `flush_locked()` (forward xuống đĩa, đồng bộ, cần thiết trước switch) → `invert_indexers_->seal()` → `dump_fts_indexers()` (`seal_all()`), tất cả trong `write_mtx_`. Thiết kế đề xuất: tách `dump()` thành `dump_forward()` (đồng bộ như nay) + `seal_indexes()` chạy trên builder thread nền hiện có (hàng đợi rollover, cap 8): builder seal scalar+FTS cho segment, build vector như nay, rồi cold-publish cả ba meta theo đúng khuôn cold-publish vector hiện hữu. Trước khi code, bắt buộc kiểm chứng các điểm chưa rõ sau đây bằng test/đọc code — chúng quyết định thiết kế đọc trong cửa sổ building:

1. *Đọc trong lúc building*: scalar search và FTS search trên indexer chưa seal có được phục vụ từ memory indexer không, hay phải lazy-seal đồng bộ ở lần đọc đầu (độ trễ spike) / lỗi rõ ràng? Vector search đã có đáp án (đọc từ source indexer còn resident đến cold publish).
2. *Crash window*: forward đã bền nhưng output scalar/FTS chưa có; reopen phải re-seal từ forward blocks (xác định) theo khuôn cold-lifecycle của 0025 — đường này hiện chưa tồn tại cho scalar/FTS (0023 mới reload output đã persist), cần code mới + marker trạng thái (theo khuôn `reserved3`/capability marker của 0025).
3. *Trạng thái*: tách `sealed_` thành forward-dumped / indexes-sealed; `seal()` sau `flush_locked()` đã là thứ tự hiện tại nên precondition giữ nguyên nếu chỉ hoãn thời điểm.
4. *Lock order*: phần seal ở builder không giữ `write_mtx_`; publish vẫn theo thứ tự schema → write → segment như cold-publish hiện nay.
5. *Test bắt buộc trước khi land*: kill/crash sau dump-forward-trước-khi-seal-xong rồi reopen (search parity scalar/FTS/vector/fetch), query trong lúc đang seal, builder fail giữa chừng (segment còn đọc được không), mở đồng thời process thứ hai trong cửa sổ building. Gate đo: commit rollover >1s trong harness phải biến mất phần seal; entities/search parity; RSS bị giữ bởi hàng đợi (đã có cap 8).


**Audit fresh-build trong native (đề xuất 2026-12-14, chưa triển khai).** Các tối ưu cho fresh build đã có (bulk mode của FTS/IDMap, builder nền 0026/0027, deferred seal 0035) nhưng đường đi vẫn qua nhiều cơ chế của mutable database. Cần audit từng subsystem để loại **công việc dư thừa trong quá trình tạo index**, không bỏ index nào. Hiện trạng đối chiếu code: Forward store vẫn chuyển Doc→Arrow (`segment_helper.cc` RecordBatch) trên đường bulk; FTS tokenize→memory terms→spill ở ngân sách 128MiB→merge encode postings/positions (vòng spill là đánh đổi tiết kiệm RAM, không phải miễn phí bỏ được); Vector giữ Flat nguồn cùng tồn tại với HNSW output tới lúc cold-publish (cố ý cho khả năng đọc trong lúc build — staging của zg không cần đọc từ ngoài nhưng builder cần vector nguồn); Scalar qua hai pha buffer-in-memory rồi seal sang SST; IDMap đã batch-commit ở bulk mode (`id_map.cc`) nhưng preflight `multi_get` theo batch (`collection.cc:2115`) vẫn chạy — thừa so với bảo đảm duy nhất pk phía zg nhưng là hợp đồng upsert của native, bỏ thì cần API insert-only tường minh; lifecycle vẫn còn flush ở switch + `dump_forward` (giữ ngữ nghĩa durable cho collection dùng độc lập — zg staging vứt bỏ cả stage khi crash nên một staging-mode không-durability sẽ là quyết định ngữ nghĩa sản phẩm, không phải tối ưu thuần). Fresh build khác incremental ở chỗ: không row cũ cần cập nhật, không cần phục vụ query trên staging từ bên ngoài, biết trước schema/collection, publish một lần sau khi toàn bộ hợp lệ — audit phải dựa trên bốn tính chất này và đo trước khi sửa.

**Đính chính allocator của tree-sitter + giả thuyết subtree storage (2026-12-14).** API thực tế là `ts_set_allocator()` (`api.h:1508`) thay allocator ở phạm vi **global của thư viện** (con trỏ hàm `ts_current_malloc/realloc/free` trong `alloc.c`) chứ không phải theo từng parser. Reset toàn bộ vùng nhớ sau mỗi file là **không an toàn** với parser tái sử dụng: parser pool giữ lại stack/pool nội bộ trỏ vào vùng nhớ đó giữa các lượt parse (đây là lý do pooling đo được ~6%), và cây chưa drop vẫn giữ tham chiếu. Bump allocator với `free()` no-op cũng giữ lại mọi node trung gian đã chết tới cuối lượt parse — có thể giảm CPU nhưng **tăng peak RAM**, mâu thuẫn ràng buộc RAM-neutral. Vì vậy bump allocator thuần **không** được chốt làm hướng đi. Cần phân biệt allocation thực tế với allocation suy diễn: không phải mỗi reduction đều gọi realloc (chỉ khi capacity của children array không đủ — `subtree.c` `ts_subtree_new_node`), realloc không nhất thiết di chuyển/copy (glibc thường mở rộng tại chỗ), node nội bộ nhận ownership của children array thay vì copy sang mảng thứ hai; atomic refcount là có thật nhưng **inline subtree bỏ qua retain/release hoàn toàn** (early-return trong cả `ts_subtree_retain`/`ts_subtree_release`). Nếu allocation thật sự là bottleneck thì hướng đúng là **thiết kế lại subtree storage** nhằm giảm allocation nhỏ, fragmentation và pointer chasing mà không giữ lại toàn bộ allocation đã chết như bump allocator thuần túy. Đây là **giả thuyết kiến trúc, chưa phải thiết kế đã được chứng minh**: trước khi đụng vào cần đo allocation thực tế (số malloc/free/realloc, tỷ trọng CPU của chúng qua perf, peak RSS) trên harness và một prototype đo được, không mặc định thay malloc bằng bump allocator.

## 7. W6 — cấu hình RocksDB: ghi nhận, chưa sửa

**[code]** `src/db/common/rocksdb_context.cc`: `disableWAL = true` (`:98`, `:204` — tốt, tránh fsync), `disable_auto_compactions` chỉ khi caller yêu cầu (`:56`, dùng cho DB ghi-một-lần), `min_write_buffer_number_to_merge = 1` (`:258`) ⇒ mỗi memtable 8 MB (`:279`) thành **một SST riêng**, `manifest_preallocation_size = 512 KB` (`:295`), và `// TODO: enable compression?` (`:254`).

Chưa tách được ảnh hưởng của các tham số này khỏi W4/W5 **[suy luận]**. Ứng viên đo: `min_write_buffer_number_to_merge` 2–4 (giảm số SST rời), nén (giảm byte nhưng tăng CPU), và số CF/DB tạo ra (`65` thư mục rocksdb trong index run18 **[đo]**).

**Không sửa mù**: đổi các tham số này làm thay đổi số file, thời gian close/reopen và RSS; phải đo bằng harness nhỏ trước.

**Đo ứng viên merge=4 (2026-12-13 tối, session fix).** Workload 4.032 file (504 file `.rs` trong `rust/crates` ×8 bản), segment mặc định, dist 0033: baseline (merge=1) wall 94,7s / 72 SST / 88.031.674 B / index 399.160.172 B; variant (merge=4) wall 94,5s / 71 SST / 88.033.203 B / index 399.160.174 B; entities 69.608 cả hai. Mỗi điều kiện 1 run nên chỉ kết luận được "không có khác biệt lớn", đủ để **không land** thay đổi này; candidate và SDK variant được giữ làm receipt, dist khôi phục nguyên trạng (sha đối chiếu khớp).

---

## 8. Harness tái lập (~5 s/lần, không cần e2e 8 phút)

```bash
# corpus nhỏ, buộc rollover để chạm dump()/seal
mkdir -p /tmp/zio/src && find docs -name '*.md' | head -300 | xargs -I{} cp --parents {} /tmp/zio/src/
export ZG_SEGMENT_MAX_DOCS=1000            # min hợp lệ
export LD_LIBRARY_PATH=<repo>/dist/native/linux-x86_64 ZVEC_LIB_DIR=$LD_LIBRARY_PATH
export ZVEC_JIEBA_DICT_DIR=<repo>/native/prebuilt/jieba-dict
export ZG_INDEX_RESOURCE_PROFILE=/tmp/zio/resource.jsonl
strace -f -y -e trace=write,pwrite64,writev -o /tmp/zio/trace.log \
  <zg> --index /tmp/zio/src --mode direct --embedding local/potion-code-16m-v2 \
       --model-cache <model2vec cache>
```

Đọc: `resource.jsonl` cho `wchar`/`write_bytes`/`syscw` theo pha; `trace.log` cho size từng write và tên file. **Lưu ý:** `/tmp` là tmpfs — dùng cho phân tích syscall; muốn đo amp phải trỏ corpus sang btrfs.

---

## 9. Không nên "đập" theo trực giác

- **Không bật nén ngay** cho RocksDB/Arrow chỉ vì thấy byte lớn: đây đúng loại đánh đổi đã có receipt xấu (`fresh-build-20261212-v4`: RSS −21,8% nhưng wall +32,2%).
- **Không tăng batch size/queue** để "chữa" IO: 39 stall lớn nhất không phụ thuộc batch (chúng là rollover), và P1 đã có gate riêng.
- **Không bỏ zero-reserve** của `.proxima` trước khi kiểm tra read path/`mmap`/CRC và hành vi file ngắn hơn capacity.
- **Không bật WAL/fsync "cho chắc"**: `disableWAL` đang là lựa chọn đúng cho fresh build; bật lại sẽ nhân IO.
- **Không đổi format spill/sst/version** trong cùng một thay đổi với tối ưu IO.
- **Không kết luận từ một run**: run18 là 1 lần đo dưới tải host 4,2→13,4; wall không dùng để xếp hạng.

---

## 10. Thứ tự đề xuất và gate

| # | Việc | Gate chấp nhận |
|---|---|---|
| 1 | W1 buffer thật cho spill/reader | byte-parity run file; seal/merge cùng kết quả; `syscw` pha seal giảm ≥10× |
| 2 | W3 `BufferedOutputStream` cho Arrow | hash từng `.ipc` không đổi; `syscw` giảm ≥5× |
| 3 | W2 `ftruncate`/batch cho `.proxima` | hash index/`.proxima` không đổi; `syscw` và byte ghi giảm; search parity |
| 4 | W5 gộp version flush rồi tới deferred seal | crash trước/sau manifest, reopen/lazy reload, tail và stall giảm; không đổi format on-disk ngoài version |
| 5 | W4/W6 vận hành + tham số RocksDB | đo riêng từng thay đổi trên harness; không gộp vào PR code |

Mỗi bước đo trên harness nhỏ trước, sau đó **một** e2e có gate (hash SDK, ldd, entities) để xác nhận không đổi kết quả.

---

## 11. Gap đo (nói rõ để không overclaim)

- Chưa tách được **device writes theo từng file**: cần `blktrace`/`bpftrace` hoặc checkpoint native theo file. Con số 9,1× ở `scalar_seal` là suy luận từ trạng thái FS.
- Lượng spill của run18 **không** đo trực tiếp; chỉ suy từ kích thước `sst` cuối.
- Workload nhỏ chạy bằng binary `zg` build 12/12 + SDK 0027 (code native là 0027); phần Rust của binary đó không phải HEAD. Pattern syscall là app-level nên không phụ thuộc Rust.
- Trace syscall chạy trên tmpfs; amp đo trên btrfs ở workload khác (307 file).
- Mỗi điều kiện e2e vẫn chỉ 1 run.

---

## 12. Liên quan

- [Native và Rust waste audit](native-and-rust-waste-audit-20261213.md): **N3** (seal trên write path — W5), **N4** (FTS spill/positions — chạm W1), **N2** (copy `Doc` — chi phí CPU trong cùng đường ghi).
- [Bottleneck design](bottleneck-design-rust.md): **P1** (gộp ghi fragment xuyên file), **P3** (bỏ hook rollover trước khi giữ builder nền).
- [Time hotspots](time-hotspots-rust.md): các mục scanner/reconcile/publish; tài liệu này không lặp lại mà bổ sung phần native IO.

**Xem thêm:** [cơ hội thuật toán trong native](native-algorithm-opportunities-20261213.md) — HNSW M=50/efC=500, mã hoá cột cho 2,22 GB `.ipc`, scheduling metadata, MVCC cho query.

---

## 13. Trạng thái xử lý (2026-12-13 cuối ngày)

| Mục | Trạng thái |
|---|---|
| W1 FTS spill buffer 4 KB | **Đã sửa** (0029 `setvbuf` thật; 0031 giảm buffer merge reader xuống 256 KiB — G1 của post-snapshot-audit). Kiểm chứng lại bằng harness ở post-snapshot-audit §1.1: 2 write thay vì 332. |
| W2 `.proxima` 4 KB + zero-fill | **Đã sửa** (0032 `proxima-meta-padding-sparse`: `WritePadding` trong `index_mapping.cc` seek qua vùng padding thay vì ghi zero từng page — sparse hole đọc lại toàn zero qua `read()`/`mmap`, nội dung byte-parity). **[đo]** harness 80 file: `.proxima` còn **8 write** (header/footer) thay vì 1.036 (gồm 570 × 4 KB zero) trên SDK 0031; kích thước file giống hệt (5.402.624 B); search parity (top-k giống hệt) giữa index build bằng 0031 và 0033. Lưu ý: hash toàn file khác nhau giữa các lần build độc lập ngay cả cùng một SDK (graph build không xác định), nên gate hash từng byte trên hai build độc lập không áp dụng được — bằng chứng là syscall + size + search parity + cùng một độ lệch byte so với build cùng SDK. |
| W3 Arrow IPC không buffer | **Đã sửa** (0030 `BufferedOutputStream`; ghi chú ngữ nghĩa Close bổ sung trong 0031 — G3). Harness: 4 write thay vì 108. Recipe parity đã có: `rust/scripts/check-ipc-parity.py` (xem G4 ở post-snapshot-audit §6 — kết quả đo: parity byte giữa hai build độc lập bị phản chứng do thứ tự hàng, xem ở đó). |
| W4 btrfs/đầy đĩa | Vận hành — **đã đo lại (2026-12-13 tối), đính chính con số 225 GB ở bản trước là sai**: `df -h` cho **74 GB trống (84% đã dùng)**, `btrfs filesystem usage`: metadata DUP 4,54/6,00 GiB (75,7%), data 82,9%. Cải thiện hơn trạng thái 96% lúc run18 nhưng fs vẫn khá đầy; hệ số khuếch đại device-write của run18 vì vậy không còn đại diện nguyên vẹn, cũng chưa đủ sạch để coi là hết nhiễu. Không có thay đổi code cho mục này. |
| W5 version flush/seal trong `write_mtx_` | **Chưa làm** — rủi ro correctness cao, làm sau cùng theo §10; chưa có thay đổi nào trong đợt này. |
| W6 tham số RocksDB | **Đã đo, không land thay đổi**: ứng viên `min_write_buffer_number_to_merge` 1→4 đo trên workload 4.032 file / 69.608 entities (mỗi điều kiện 1 run, debug binary): wall 94,7s vs 94,5s, SST 72 vs 71 file (88.031.674 B vs 88.033.203 B), tổng index 399.160.172 B vs 399.160.174 B — không khác biệt đo được. Candidate patch bị loại (giữ tại `~/.cache/zvec-grep/w6-work/receipts/0034-rocksdb-merge-4-w6-candidate.patch`, SDK variant backup `fix-20261213/sdk-0034-merge4-backup`), dist khôi phục về merge=1 (sha `810b29da…` khớp trước đo). Các tham số khác (nén, manifest preallocation) vẫn chưa đo riêng và có receipt xấu từ trước cho nén. |

SDK hiện tại: 0033 (`810b29da…`/`25766eed…` — stamp đổi do `build.sh` cài thư viện bằng rename nguyên tử, thư viện byte-identical; gồm 0032/W2 và 0033 group-by C API). E2E đầy đủ trên 0033: **run22 PASS** (`runtime_starvation::real_workspaces_co_resident`, xem bottleneck-design mục cập nhật sau run22) — rebuild HIS_EMR trong phạm vi quét hiện tại 13.912 file / 398.412 entities, khác phạm vi 26.170 file của run21 nên không so entities trực tiếp. W6: ứng viên merge=4 đã đo và loại (xem §13). Patch thí nghiệm 0019–0022 đã được dọn khỏi `native/patches/` (bản giữ tại `~/.cache/zvec-grep/receipts-20261213/native-experimental-0019-0022/`): `build.sh --check` nay pass (F9/G9 đóng).
