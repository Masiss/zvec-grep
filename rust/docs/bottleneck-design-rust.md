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

[`bulk_ingest_files`](../crates/zg-engine/src/storage/store/write.rs#L67) nhận batch nhiều file nhưng ghi fragment theo file/model; [`write_docs`](../crates/zg-engine/src/storage/zvec/open.rs#L280) lại chia native batch (WRITE_BATCH=1024). Gom xuyên file theo collection/model, flush theo giới hạn row **và byte**, giữ single writer. Đo số lần gọi ở biên native thật, không dùng số lần gọi wrapper làm kết quả. Không gom nguyên segment, không nhân đôi `Doc`/vector đã hiện hữu; nếu cửa sổ không đủ headroom thì flush sớm.

Giữ thứ tự trên từng collection, kiểm tra ID/ownership và status từng row; không publish file record trước khi các row của nó thành công. Kiểm tra failure giữa batch, file lớn, nhiều collection, cancellation và crash/reopen. So cardinality, IDs, FTS/vector, wall và RSS. Nếu số call giảm mà wall không giảm thì dừng tăng batch size; chia timer native thành rollover/build/publish, FTS, forward, id-map. Append-only fresh build chỉ đáng thử nếu native trace chứng minh `upsert` làm việc replace thừa; incremental giữ `upsert`.

## P2 — Cho query đọc generation cũ trong lúc rebuild

[`indexing/service.rs`](../crates/zg-engine/src/pipelines/indexing/service.rs#L113) giữ exclusive admission trong cả pass. Nhưng rebuild **đã có staging và journal**; [`publish_build`](../crates/zg-engine/src/workspace/index.rs#L292) mới đổi thư mục và replace manifest. Tách quyền loại trừ writer (giữ suốt rebuild, chặn writer/drop/recovery cạnh tranh) khỏi admission barrier (chặn reader và drain native handle/cache chỉ lúc publish). Giữ layout, không thêm bản sao dữ liệu. Không áp dụng cho incremental sửa tại chỗ.

Chỉ cho `off`/`background` đọc generation đang publish, không đọc stage. `wait` vẫn giữ hợp đồng freshness; lần build đầu không có snapshot thì báo trạng thái rõ hoặc lexical fallback nếu hợp đồng cho phép. Kiểm tra same-root direct/daemon, query trong lúc build và đúng đoạn swap, cancellation, kill/crash trước/sau manifest swap, recovery/drop và native handle trên các OS hỗ trợ. Không tăng timeout như một cách chữa bottleneck.

## P3 — Thử bỏ hook rollover, trước khi giữ worker nền

[0026](../../native/patches/0026-rollover-builder-thread.patch) chuyển build lên builder nền, nhưng queue chưa có giới hạn theo segment/byte, `optimize` drain backlog và publish vẫn flush version metadata. Đối chứng tối giản: bỏ rollover build, giữ release-on-seal và contract seal-only/cold reload của 0023/0025 (cần tách phần patch phụ thuộc rồi kiểm tra cả series). Đo wall toàn pass, streaming, tail, peak RSS/PSS, backlog và parity; không xếp hạng chỉ dựa vào seal time. Bỏ hook/builder nếu bản đơn giản giữ được trần RAM và wall không kém; nếu giữ builder thì đặt hard cap và đo cả thời gian chờ publish/drain.

**Không làm ở bước đầu:** tăng slot, tăng concurrency model, kéo dài deadline, đọc writer stage, bỏ fingerprint/checksum, hoặc đổi format index. Tình trạng (2026-12-13): P1 và P2 đã được triển khai trong session đêm 2026-12-13 (xem mục cập nhật cuối tài liệu này); P3 đã đo A/B — giữ builder + hard cap 8 (biến thể tắt builder nhanh hơn về wall nhưng RSS đỉnh +72%; ghi tại receipt Phase 8 trong `rust/docs/refactor/refactor-audit-plan-20261209.md`).

**Xem thêm (2026-12-13):** [audit IO đường ghi native](native-write-path-io-audit-20261213.md) — số đo chi tiết cho P1/P3 phía native: 39 rollover giữ 115,3 s (57% thời gian blocked của đường commit), app 4,75 GB → device 7,58 GB, và ba nguồn ghi 4 KB (FTS spill, `.proxima`, Arrow IPC).


---

## Cập nhật cuối ngày 2026-12-13 — trạng thái sau đợt refactor + native 0027–0031

Phần này chỉ bổ sung trạng thái; không sửa các kết luận/giá trị đo ở trên (gồm cả các dòng cập nhật run18/run19 của phiên khác trong ngày).

- **Refactor đã đóng** ở ngưỡng 600 dòng production (xem `PLAN.md` mục closure và `rust/docs/refactor/refactor-audit-plan-20261209.md` §9): đường ghi đã được tách thành các module `indexing/{entry,prepare,planning,service,commit_sink,pipeline/helpers}` + các submodule store/fragments/lexical... — đây là thay đổi cấu trúc thuần cơ học, các timer/gate của tài liệu này không đổi ngữ nghĩa sau khi tách.
- **P1 (gom ghi fragment theo collection)** và **P2 (một lần ghi xuyên suốt cả pass)**: **chưa triển khai** — vẫn là việc của session sau, kèm gate A/B như đã ghi ở trên. Native phía dưới đã có 0027 (chuẩn bị vector một lần + rollover build nền), 0028 (owned upsert/preflight/bulk fetch/FTS flush giữa chừng), 0029 (W1), 0030 (W3), 0031 (string_view + buffer 256 KiB), nhưng P1/P2 ở tầng Rust chưa làm nên không kết luận được đóng góp riêng.
- **P3**: quyết định giữ nguyên như đã ghi (builder rollover + queue cap 8 trong `MAX_IN_FLIGHT_FLUSHES=2`) — không đổi trong đợt này.
- **Query timeout 30 s dưới tải đồng cư**: vẫn mở. Các run gần nhất (run19/run21) vẫn ghi nhận harness query 15/16 rỗng khi tải cao; đây là việc chẩn đoán khoá trên đường query, tách riêng khỏi tối ưu tốc độ build.
- **E2E mới nhất**: run21 trên SDK 0031 PASS (entities 1.166.508 đúng tuyệt đối, RSS đỉnh 2.240 MiB, seal 7,9 s) — số liệu đầy đủ ở `post-snapshot-audit-20261213.md` §1. Wall vẫn nhiễu bởi tải đồng cư nên không dùng để xếp hạng từng patch.

Việc còn mở cho session sau (chi tiết ở `PLAN.md` mục closure và §13 của io-audit): W2 (`.proxima`), W5 (version flush/seal), W6 (tham số RocksDB), F3 (test đường native), F6 (SIGBUS flake), G4 (recipe parity `.ipc`), P1/P2 ở trên.

---

## Cập nhật session fix 2026-12-13 (tối) — chỉ bổ sung trạng thái

Phần này chỉ nối thêm; không sửa các dòng trên (kể cả cập nhật cuối ngày của phiên trước).

- **W2 đã sửa** (native 0032, xem io-audit §13): `.proxima` không còn ghi zero 4 KiB (1.036 → 8 write trên harness 80 file). Không đổi kết luận P1–P3.
- **P1/P2 vẫn chưa triển khai** — session này không đụng vào thiết kế khoá/generation; query-30s (P2) giữ nguyên chẩn đoán ở trên: reader admission bị write-intent lock giữ suốt rebuild, chưa có generation-pinned read. Không tăng timeout như cách chữa.
- **P3 giữ nguyên** quyết định cũ (builder rollover + cap).
- **E2E đầy đủ mới nhất vẫn là run21** (SDK 0031). SDK 0032/0033 mới kiểm chứng bằng harness nhỏ (entities 1.140 đúng tuyệt đối trên cả ba lần build, search parity) + suite `zvec-rust`/`zg-engine`, chưa chạy e2e gate 8 phút trên 0033 — việc này còn mở cùng W5/W6/F6 trong `PLAN.md` mục closure.

## Cập nhật sau e2e run22 trên SDK 0033 (2026-12-13 tối, session fix)

Chỉ nối thêm, giữ nguyên các dòng trên.

- **E2E run22 PASS trên dist 0033** (`runtime_starvation::real_workspaces_co_resident`, release, `/tmp/zgprof-e2e-run22/test.log`): rebuild HIS_EMR pass 278,9s, 13.912 file / **398.412 entities**, 41 query co-resident không rỗng (p50 5,65s, max 15,5s — không chạm timeout 30s lần này), wake p99 2.987µs. Test binary resolve đúng dist (`810b29da…`).
- **Không tương đương trực tiếp với run21**: run21 quét 26.170 file / 1.166.508 entities; `git ls-files` hiện tại của HIS_EMR vẫn 25.986 file nên khác biệt nằm ở phạm vi quét tại thời điểm chạy (scan rules/tree lúc đó; manifest workspace đã bị run22 ghi đè nên không đối chiếu ngược được). Con số entities của run22 chỉ đúng trong phạm vi quét của chính nó (`zg --status`: 13.911/13.912 file, 1 file failed).
- P1/P2/query-30s và kết luận P3 giữ nguyên như trên; run22 không đo riêng đóng góp của 0032/0033 nên không dùng để xếp hạng patch.

## Cập nhật session P2/P1/W5/F3 — 2026-12-13 (đêm)

Chỉ nối thêm, giữ nguyên các số đo lịch sử ở trên. Các dòng “chưa triển khai” ở các mục cập nhật trước đã bị mục này thay thế.

- **P2 đã triển khai** (commit `403b1eb7`): rebuild dùng `LockMode::Rebuild` — write-intent giữ exclusive suốt pass (writer/drop/maintain cạnh tranh vẫn xếp hàng trên intent), còn workspace/read-cache barrier được nhả trong lúc staging và khoá lại bằng publish-barrier trước khi đổi thư mục. Reader admission vào fallback đọc generation đã publish chỉ khi build-record còn ở staging (chưa vào publication, có index cũ + manifest); incremental vẫn loại trừ reader bằng workspace lock như cũ. `wait`-refresh giữ nguyên hợp đồng freshness (đi đường writer, chờ build mới) nên mẫu lỗi 30 s kiểu wait không được P2 “chữa” — phần còn mở của query-30s là quyết định chính sách cho wait, không phải khoá; timeout không tăng. Coverage: test khoá ở tầng lock (staging admission, publish-barrier drain, từ chối khi publishing/incremental/first-build) + các suite workspace/index/lock/service/read-session xanh.
- **P1 đã triển khai** (commit `9b8022b4`): phase 2 của `bulk_ingest_files` gom entity/fragment xuyên file vào cửa sổ ghi native theo từng collection (fragment theo model), flush ở cả giới hạn row (1024) lẫn byte ước lượng (32 MiB, estimator ở `storage::types`); thứ tự từng collection giữ nguyên, lỗi encode/ghi vẫn abort trước khi publish file record. Đo ở biên ghi thật bằng resource-profile trên corpus 4.032 file / 69.608 entities: entity_write calls **4032 → 208**, fragment_write calls **4032 → 208**, entities khớp tuyệt đối; wall cộng dồn tương ứng 1,45→0,95 s và 15,16→14,12 s. Không tăng giới hạn batch sẵn có; per-file chunk chuẩn bị (owners/fragment-index) giữ nguyên.
- **Liên quan P3/W5**: câu “publish vẫn flush version metadata” ở mục P3 nay đã đổi một phần — patch `0034` gộp flush ở cold-publish của rollover builder (mỗi 8 publish + flush khi builder dừng, flush ở optimize-entry chặn đuôi), dựa trên đường hồi phục sẵn có khi persist lỗi (commit `541a67dd`). Bản flush-khi-idle bị loại bằng đo đếm (builder theo kịp tốc insert nên không giảm lần ghi nào). Đo bằng strace trên corpus tổng hợp segment-cap 1000: manifest creates của collection fragments 26→20 (publish flushes 7→1). Flush ở switch giữ nguyên. **W5 bậc (2)** — chuyển seal scalar/FTS ra khỏi write lock — **chưa triển khai**, chỉ có addendum thiết kế ở io-audit §6.
- **E2E run23 PASS trên SDK 0034** (`runtime_starvation::real_workspaces_co_resident`, release, `/tmp/zgprof-e2e-run23/test.log` + `resources.txt`): rebuild pass 275,0 s, **13.912 file / 398.412 entities — cùng phạm vi quét như run22** nên so sánh trực tiếp được; 39 query co-resident không rỗng (p50 5,99 s, p99/max 14,73 s; run22: 41 query, p50 5,65 s, max 15,5 s), wake p99 2.850µs (run22: 2.987µs). Đo kèm tài nguyên (tiến trình test, mẫu 2 s): wall tổng gồm build release 328,2 s (build 50,2 s), CPU tích luỹ 1.311 s (~4,8 core trung bình trong pass), peak RSS/PSS ≈ 5.099/5.100 MiB. Lưu ý một lần chạy duy nhất và máy có tải ngoại lai `cargo check` của session khác chạy suốt (load avg 3,6 trước → 10,7 sau) nên chênh lệch nhỏ so với run22 nằm trong nhiễu tải co-resident; không xếp hạng đóng góp riêng của P1/P2/0034 từ e2e này. Ngoài e2e: full suite `zg-engine` serial trên SDK 0034 **877 passed / 0 failed / 32 ignored**, `cargo check --workspace --all-targets` PASS.
- **F3** (chi tiết ở `unpushed-series-audit-20261213.md` §7): nhánh mid-term FTS flush đã có store test + mutation proof; hai nhánh cần fault-injection (fallback `has()`, lỗi ghi giữa chừng) đóng bằng inspection.

## Cập nhật lane A/B/C + e2e run24 — 2026-12-14

- **W5 bậc (2) đã land** (`0035`, xem io-audit §6): quá trình triển khai qua subagent trong exp worktree cách ly + review độc lập từng diff (stamp tự tính lại khớp, quy ước doc_id của reseal đối chiếu với đường tạo index gốc, enqueue trong switch + drain trước optimize phase-2). Residual giữ nguyên như io-audit ghi: reseal chưa chạy end-to-end, lazy-seal fail bị nuốt kèm LOG_ERROR.
- **Lane B (prepare) đã land phần nhỏ**: bỏ clone text khi fingerprint embedding-input (hash trực tiếp từ text mượn + metadata prefix, có test tương đương byte-exact với đường materialize), bỏ clone thừa trong `vector_content_for_fragment`, fast-path ASCII cho `utf16_len`. Timer mục tiêu (tương đối với parse timer không đổi): chunking 0,179→0,080 và code-emission 0,228→0,110 qua hai cặp kề nhau; fingerprint 0,159→0,149. Không tuyên bố thắng wall (cặp đo bị nhiễu tải máy).
- **Lane C (commit cost) âm tính có đo**: ứng viên duy nhất (gom ghi directory một-doc thành batch) đã implement + A/B trên cùng corpus — gap commit−store không đổi (+0,021s trong nhiễu), chi phí thực của ~1.176 write nhỏ ≲0,15s/63s nên đã revert. Baseline profile: `fragment_write` 6,15s/208 calls là công việc native per-row thật; gap ngoài checkpoint chỉ 2,0s. Kết luận: đường commit đã gom tới quantum batch native ở mọi nơi đáng kể.
- **E2E run24 PASS trên SDK 0035** (`/tmp/zgprof-e2e-run24/`): pass 221,1s (run23: 275,0s; cùng 13.912 file/398.412 entities), 40 query không rỗng (p50 4,46s, max 13,47s), wake p99 2.775µs; CPU tích luỹ 1.185,5s, peak RSS/PSS 5.066/5.052 MiB, tổng wall gồm build 248,0s. Một lần chạy, tải máy khác run23 (load 1-phút 2,0 trước chạy) nên không tách riêng đóng góp của từng thay đổi; hướng cải thiện khớp với cơ chế gỡ seal khỏi write path. Full suite trên dist chốt: **878 passed / 0 failed / 32 ignored**.
