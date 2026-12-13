# Giảm bottleneck Rust mà không tăng tài nguyên mặc định

**Quyết định:** gom ghi fragment xuyên file trước; tách khóa rebuild khỏi khóa publication thành thay đổi độc lập; chỉ giữ builder rollover nếu thắng trên cả wall và trần RAM. Không đổi số slot, concurrency hay format lưu trữ mặc định trong bước đầu.

## Bằng chứng và phạm vi

- Run15/16: receipts `/tmp/zgprof-e2e-run{15,16}/{test.log,gate.txt,resource.jsonl,out.jsonl}`; build `dd3d1a9d74cf`, SDK `35391153854a5c678d87f8936478d4948c0bd2eda6fe27ba0b1ec21a6b769002`. Hai run cùng rebuild Ricons (26.170 file, 1.166.508 entities), cùng truy vấn **chính workspace đó** (`/tmp/run{15,16}.sh:19`), không phải hai workspace độc lập.
- Wall toàn pass: 404,7 / 433,9 s; streaming: 387,9 / 388,2 s; fragment write: 465,28 / 471,99 s **cộng dồn**, khoảng 89% timer commit (522,8 / 528,7 s), 26.415 lần gọi đo tại Rust. Không cộng thời gian các slot thành wall; timer write chứa cả native work và chờ. Embedding 13,6 / 13,5 s cộng dồn; plan 4,3 s ở run16 (scan nằm trong plan).
- Run15 query profile: wait khoảng 30,000 s cho một mẫu lỗi, khoảng 0,1 ms cho mẫu lấy được khóa cuối run. Harness gộp lỗi thành `hits=0`; không đọc mọi mẫu rỗng như truy vấn thành công. Run15/16 là baseline trước 0026; kết quả hậu-0026 ở dưới.

### Run17 — quan sát sau khi chuyển rollover build xuống nền (2026-12-13)

Run hoàn tất lúc 02:37 (`exit=0`, `GATE PASS`). Profile Rust `f2fa677a228a`;
`ldd` của ELF resolve SDK tại `dist/native/linux-x86_64/libzvec_c_api.so`, SHA-256
`2b2816c8afcb06d883c6fa8705373ad92a52fd54818d157512b3ab243871de72`.
SHA file hiện tại khớp receipt. `.stamp` khớp key của đúng 22 patch được track
ở `f2fa677a` (bao gồm 0026), không khớp bộ 26 patch trong working tree.
Cùng root và query như 15/16, cùng 20 runtime workers, 26.170 file và 1.166.508
entities. Cardinality khớp, không phải chứng minh toàn bộ nội dung index tương đương.

| Chỉ số | Run15 | Run16 | Run17 |
|---|---:|---:|---:|
| Wall cả pass (s) | 404,7 | 433,9 | **381,0** |
| Streaming wall (s) | 387,9 | 388,2 | **360,1** |
| Commit cộng dồn (s) | 522,8 | 528,7 | **419,9** |
| Fragment write cộng dồn (s) | 465,28 | 471,99 | **330,58** |
| Fragment write caller CPU cộng dồn (s) | 153,61 | 150,71 | 161,78 |
| Fragment write calls (wrapper Rust) | 26.415 | 26.415 | 26.415 |
| `VmHWM` lớn nhất ghi nhận (MiB) | 2.412 | 2.309 | **1.867** |
| PSS mẫu lớn nhất (MiB) | 2.246 | 1.737 | **1.588** |
| `VmSwap` mẫu lớn nhất (MiB) | 0 | 1.029 | 580 |
| Query rỗng hoặc lỗi / tổng | 13/14 | 14/15 | **12/13** |

Memory lấy cùng nguồn `resource.jsonl` của PID test (không lấy `sampler.tsv`:
sampler dò theo tên executable, không ràng PID con). Các đỉnh có thể ở thời
điểm khác nhau; không cộng `VmHWM`, PSS và swap. Load 1/5/15 phút ngay trước/sau
run17: `7.57/21.94/22.43 → 9.94/12.94/17.59`; host load, swap, SDK và revision
khác giữa các lần chạy. Chênh quan sát: wall giảm **5,9–12,2%**, fragment timer
cộng dồn giảm **29–30%**, còn caller CPU không giảm. Phù hợp với việc giảm chờ
trên đường ghi, **không** đo được worker CPU, thời gian publish/drain hay độ sâu
queue; chưa quy toàn bộ chênh cho 0026 hoặc kết luận đã có trần RAM.

Query cùng workspace **chưa được sửa**: `workspace_search_lock_wait` ở mẫu đầu
là **30,0013 s**; mẫu có kết quả cuối đợi **0,063 ms**, trả 10 hits. Harness gộp lỗi
thành 0 hits; PASS chỉ kiểm ngưỡng wake p99 (<250 ms), không kiểm SLO query.
Run17 wake p99 **3,382 ms**. Không dùng run17 để bác bỏ P1/P2: số lần ghi wrapper
vẫn nguyên và query vẫn kẹt admission. P3 coi 0026 là ứng viên đáng giữ để so,
chưa chốt mặc định trước khi có đối chứng bỏ hook và đo backlog/correctness.

Receipts: `/tmp/run17.sh`; `/tmp/zgprof-e2e-run{15,16,17}/` (`gate.txt`,
`test.log`, `resource.jsonl`, `out.jsonl`, `profile.index-1.jsonl`,
`profile.workspace-search-{2,4}.jsonl`, `uptime-{before,after}.txt`). Không chạy
thêm benchmark trong lần cập nhật này.

## P1 — Gom ghi fragment theo collection

[`bulk_ingest_files`](../crates/zg-engine/src/storage/store/mod.rs#L835) nhận batch nhiều file nhưng ghi fragment theo file/model; [`write_docs`](../crates/zg-engine/src/storage/zvec.rs#L452) lại chia native batch. Gom xuyên file theo collection/model, flush theo giới hạn row **và byte**, giữ single writer. Đo số lần gọi ở biên native thật, không dùng số lần gọi wrapper làm kết quả. Không gom nguyên segment, không nhân đôi `Doc`/vector đã hiện hữu; nếu cửa sổ không đủ headroom thì flush sớm.

Giữ thứ tự trên từng collection, kiểm tra ID/ownership và status từng row; không publish file record trước khi các row của nó thành công. Kiểm tra failure giữa batch, file lớn, nhiều collection, cancellation và crash/reopen. So cardinality, IDs, FTS/vector, wall và RSS. Nếu số call giảm mà wall không giảm thì dừng tăng batch size; chia timer native thành rollover/build/publish, FTS, forward, id-map. Append-only fresh build chỉ đáng thử nếu native trace chứng minh `upsert` làm việc replace thừa; incremental giữ `upsert`.

## P2 — Cho query đọc generation cũ trong lúc rebuild

[`indexing/service.rs`](../crates/zg-engine/src/pipelines/indexing/service.rs#L130) giữ exclusive admission trong cả pass. Nhưng rebuild **đã có staging và journal**; [`publish_build`](../crates/zg-engine/src/workspace/index.rs#L275) mới đổi thư mục và replace manifest. Tách quyền loại trừ writer (giữ suốt rebuild, chặn writer/drop/recovery cạnh tranh) khỏi admission barrier (chặn reader và drain native handle/cache chỉ lúc publish). Giữ layout, không thêm bản sao dữ liệu. Không áp dụng cho incremental sửa tại chỗ.

Chỉ cho `off`/`background` đọc generation đang publish, không đọc stage. `wait` vẫn giữ hợp đồng freshness; lần build đầu không có snapshot thì báo trạng thái rõ hoặc lexical fallback nếu hợp đồng cho phép. Kiểm tra same-root direct/daemon, query trong lúc build và đúng đoạn swap, cancellation, kill/crash trước/sau manifest swap, recovery/drop và native handle trên các OS hỗ trợ. Không tăng timeout như một cách chữa bottleneck.

## P3 — Thử bỏ hook rollover, trước khi giữ worker nền

[0026](../../native/patches/0026-rollover-builder-thread.patch) chuyển build lên builder nền, nhưng queue chưa có giới hạn theo segment/byte, `optimize` drain backlog và publish vẫn flush version metadata. Đối chứng tối giản: bỏ rollover build, giữ release-on-seal và contract seal-only/cold reload của 0023/0025 (cần tách phần patch phụ thuộc rồi kiểm tra cả series). Đo wall toàn pass, streaming, tail, peak RSS/PSS, backlog và parity; không xếp hạng chỉ dựa vào seal time. Bỏ hook/builder nếu bản đơn giản giữ được trần RAM và wall không kém; nếu giữ builder thì đặt hard cap và đo cả thời gian chờ publish/drain.

**Không làm ở bước đầu:** tăng slot, tăng concurrency model, kéo dài deadline, đọc writer stage, bỏ fingerprint/checksum, hoặc đổi format index. Tình trạng (2026-12-13): P1 và P2 vẫn là phương án chưa triển khai; P3 đã đo A/B — giữ builder + hard cap 8 (biến thể tắt builder nhanh hơn về wall nhưng RSS đỉnh +72%; ghi tại receipt Phase 8 trong `refactor-audit-plan-20261209.md`).
