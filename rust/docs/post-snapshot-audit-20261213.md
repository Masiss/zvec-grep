# Audit bổ sung sau mốc 04479f98 — 2026-12-13

**Phạm vi:** 4 commit landed sau audit trước (`47674236`, `a1125fdf`, `858426f1`, `621e1874`), HEAD `621e1874`, tổng 23 commit `origin/main..HEAD`.
**Thay thế:** §6 của `unpushed-series-audit-20261213.md` (bản cũ chỉ là ghi chú đọc nhanh).
**Trạng thái:** audit + kiểm chứng cục bộ lúc viết; trạng thái xử lý từng mục G1–G12 cập nhật cuối ngày 2026-12-13 ở §6 bên dưới.

Nhãn: **[đo]** đã chạy; **[code]** đọc source/diff; **[suy luận]** suy ra, chưa đo.

---

## 1. Kiểm chứng

| Việc | Kết quả **[đo]** |
|---|---|
| `cargo check --workspace --all-targets` @ `621e1874` | **PASS**, 31,6 s |
| Số `#[test]` (04479f98 → HEAD) | **1200 → 1200**, `#[ignore]` **0 → 0** |
| `cargo test -p zg-cli --lib install` | 28 passed |
| `cargo test -p zg-transport-mcp --lib` (test đã chuyển sang `src/tests.rs`) | 60 passed |
| `cargo test -p zg-engine --lib drains` | 4 passed |
| `cargo test -p zg-engine --lib -- --list` | **895 test**; `pipeline::tests::` **39**, `service::tests::` **38** (test đã chuyển vẫn được khám phá) |
| dist SDK | sha256 `f8e4124c…`, stamp `linux-x86_64-febd78a7…` |
| `native/verify.sh dist/…` | `SDK symbols OK` |
| `native/build.sh --check` | **exit 1** — xem G9 (không phải lỗi SDK) |
| e2e run21 (`/tmp/zgprof-e2e-run21`, gate PASS, copy sha `f8e4124c`) | pass **450,9 s**, streaming 425,6, commit 462,7, prepare 277,4, optimize 10,5, seal 7,9; entities **1.166.508 đúng tuyệt đối**; RSS đỉnh **2.240 MiB**; query harness vẫn 15/16 rỗng (timeout 30 s) |

### 1.1 Tái lập W1/W3 bằng harness riêng **[đo]**

Corpus 80 file `.md` (677 entities), `ZG_SEGMENT_MAX_DOCS=1000`, `strace -e trace=write,pwrite64`, SDK `f8e4124c`:

| file | số write | kích thước | trước (audit IO) |
|---|---:|---|---|
| `fts.N.rocksdb/bulk_runs/run_*.bin` | **2** | 311 KB, 1 MiB | 332 × 4 KB |
| `*.ipc` | **4** | 4 KB, 58 KB, 888 KB, 985 KB | 108 × ~8 KB |
| `embedding.index.N.proxima` | 517 | 512 × 4 KB | 512 × 4 KB (không đổi) |

⇒ W1 (setvbuf thật) và W3 (BufferedOutputStream) **có hiệu lực đúng như mô tả**; W2 đúng là chưa chạm. Con số tuyệt đối khác commit (300 file) nhưng tỉ lệ khớp.

---

## 2. Phát hiện

### G1 — (Thấp, bộ nhớ) W1 cấp 1 MiB cho **mỗi** RunReader, cộng 1 MiB mỗi lần spill

**[code]** `0029`: `bulk_spill` tạo `unique_ptr<char[]>(1 MiB)` mỗi lần gọi; `RunReader` giữ buffer riêng và **tất cả** reader được mở đồng thời trong `bulk_finish` để merge. Số run tỉ lệ số lần spill (budget 128 MiB/spill), nên RSS merge ≈ `1 MiB × số run` (ví dụ 10–20 run ⇒ 10–20 MiB), cộng 1 MiB churn mỗi spill.

**[suy luận]** Chấp nhận được ở quy mô hiện tại nhưng nên đo RSS lúc merge nhiều run; nếu cần, giảm buffer reader còn 256 KiB (vẫn amortize 64×) hoặc dùng một buffer thành viên dùng lại cho spill.

### G2 — (Thấp) Nhánh lỗi `setvbuf` trong `bulk_finish`

**[code]** Khi `setvbuf` fail: `fclose(reader.file)` rồi `merge_ok=false; break`. Các reader đã mở trước đó được đóng ở vòng cleanup cuối hàm, `fclose` không double-close (reader lỗi không được `push_back`). File run còn lại trên đĩa — cùng hành vi với mọi lỗi merge khác (không phải leak mới). Chỉ nên xác nhận caller/GC có xoá run temp khi segment bị bỏ.

### G3 — (Thấp) `BufferedOutputStream::Close()` chỉ flush, không đóng fd bên dưới

**[code]** `arrow_ipc_writer.cc::finalize()` và `chunked_file_writer::close()` gọi `writer_->Close()` rồi `sink_/out_file_->Close()`; với Arrow, Close của buffered stream flush toàn bộ buffer nhưng fd của `FileOutputStream` chỉ đóng khi `shared_ptr` bị huỷ. Hiện không nơi nào cần fd đóng ngay (Linux/macOS), nhưng nếu sau này có `stat`/`rename`/so size ngay sau `close()` thì phải biết. Ghi chú một dòng trong code là đủ.

### G4 — (Thấp) Bằng chứng byte-parity của 0030 là thủ công

**[code]** Commit ghi "7/8 collection `.ipc` hash giống hệt, 1 khác chỉ ở `indexed_epoch_ms`, cùng size" — hợp lý, nhưng không có test/recipe khẳng định. Đề xuất: một recipe (index cùng corpus 2 lần, bỏ field thời gian, so hash) hoặc lưu receipt JSON để lần sau tái lập được.

### G5 — (Thông tin) `planning.rs` phụ thuộc ngược vào `pipeline.rs`

**[code]** `planning.rs` dùng `super::pipeline::{IndexingContext, read_source, throw_if_cancelled}` ⇒ phụ thuộc vòng `pipeline ↔ planning`. Split giảm `pipeline.rs` 2.934 → 1.936 dòng (`planning.rs` 221 dòng) nhưng **không** tách coupling. Nếu mục tiêu là seam thật, đưa các item đó xuống module thấp hơn (ví dụ `input`/`source`), còn không thì ghi rõ đây chỉ là split cơ học.

### G6 — (Thông tin) `DiffPlan` mở rộng visibility

**[code]** Các field `DiffPlan` đổi từ private → `pub(super)` (mức tối thiểu để `pipeline.rs` đọc). Không đổi hành vi; `pending_count` giữ nguyên công thức.

### G7 — (Thông tin) `858426f1` tách installer agent

**[code]** 347 dòng xoá khỏi `install.rs`, 378 dòng thêm vào `install/{pi,codex,grok}.rs`; 17 dòng "chỉ-xoá" là match arm cũ (`Agent::Pi => install_pi(...)`) và chữ ký hàm, thay bằng dispatcher; 28 test install pass. Không thấy thay đổi nội dung config/guidance (string) — nếu có, test sẽ bắt.

### G8 — (Thông tin) Chuyển test suite: khám phá test đúng

**[code]** Các file `foo/tests.rs` được khai báo `#[cfg(test)] mod tests;` trong `foo.rs` — Rust 2018 resolve đúng. **[đo]** số `#[test]` không đổi (1200), transport-mcp 60 test pass, install 28 pass.

### G9 — (Thông tin) `build.sh --check` exit 1 là do patch thí nghiệm untracked

**[đo]** Stamp `febd78a7…` = sha256 của `zvec-pin.txt` + **26 patch tracked** + `build.sh` (tôi tính lại khớp chính xác). Khi có thêm 4 patch untracked `0019–0022`, key thành `19234f1b…` ⇒ `--check` fail. Vậy dist `f8e4124c` đúng là build từ series tracked (gồm 0029/0030); lỗi check là hệ quả của glob `native/patches/*.patch`, không phải SDK sai. Vẫn nên nêu rõ trong release note.

### G10 — (Thông tin) Docs/e2e: run21 đã có trên 0029/0030, nhưng header waste audit còn cũ

**[đo]** run21 (`/tmp/zgprof-e2e-run21`) chạy trên đúng dist `f8e4124c` (gate ghi `copy … sha=f8e4124c`, GATE PASS), entities khớp tuyệt đối, RSS 2.240 MiB — nên e2e cho SDK mới **đã có**. Vấn đề chỉ là tài liệu: `native-and-rust-waste-audit-20261213.md` vẫn ghi "SDK 0028 / run19" (stale một build). Cập nhật header + bảng run21 là đủ; `native-write-path-io-audit-20261213.md` đã được cập nhật W1/W3.

### G11 — (Thông tin) `planning.rs` và `commit_sink.rs` không có test trực tiếp

**[đo]** `--list` cho thấy 0 test có tên chứa `planning` hoặc `commit_sink`; hành vi của hai module này chỉ được phủ gián tiếp qua 39 test của `pipeline/tests.rs`. Không sai về chức năng, nhưng khi audit/refactor tiếp nên có ít nhất một test trực tiếp cho `DiffPlan`/`plan_read` và cho drain/flush của commit queue.

### G12 — (Trung bình, lịch sử) Commit `858426f1` không compile test target

**[đo]** `621e1874` sửa một `}` thừa trong `service/tests.rs` do `858426f1` để lại (`-}` không có `+}` tương ứng; `mod e8_device_guard_tests` bị lồng sai, `use super::*` phải thành `use super::super::*`). Xoá một `}` mà không thêm gì ⇒ file tại `858426f1` mất cân bằng ngoặc ⇒ crate **không build được test target** ở commit đó; history không bisect được. Điều này lọt qua vì test chạy bằng binary cũ (commit message tự ghi "masked by stale-binary solo loop"). Trạng thái test của `a1125fdf` chưa được kiểm chứng độc lập (chỉ HEAD `621e1874` là PASS).

Vì 23 commit này **chưa push**, nên gộp fix vào `858426f1` (rebase `--exec 'cargo check --workspace --all-targets'`) trước khi push, thay vì để commit hỏng trong lịch sử. Bài học quy trình: sau mỗi lần tách file, phải rebuild test binary rồi mới chạy filter (đừng tin "solo pass" khi cargo không biên dịch lại).

---

## 3. Kết luận theo commit

| Commit | Loại | Kết luận |
|---|---|---|
| `47674236` 0029/W1 + 0030/W3 | native fix | **Đúng gốc**, tái lập được mức giảm syscall; G1–G4 |
| `a1125fdf` tests + planning split | refactor | Move-equivalent (2.925−/2.934+; 31/36 delta là visibility/import); test count giữ; G5/G6 |
| `858426f1` install modules | refactor | Move + dispatcher; 28 test pass; G7; **G12 — commit này không compile test target** |
| `621e1874` prepare.rs | refactor | Move-equivalent (1.522−/1.546+; 92/111 delta là import/visibility); compile PASS; kèm fix G12 |

---

## 4. Giới hạn

- Chưa chạy full suite (flakes SIGBUS dưới tải — xem F6 audit trước); chỉ chạy các filter liên quan.
- Chưa đo RSS của buffer 1 MiB khi merge nhiều run (e2e run21 có RSS tổng, không tách merge).
- Harness tái lập là 80 file, không phải 300 file như commit; số tuyệt đối không so trực tiếp, chỉ so bậc.

## 5. Việc nên làm

1. Đo RSS merge nhiều run; cân nhắc 256 KiB cho reader (G1).
2. Recipe/receipt parity `.ipc` (G4).
3. Cập nhật docs 0028→0029/0030 + một e2e gate trên `f8e4124c` (G10).
4. Ghi chú ngữ nghĩa `Close` của buffered stream (G3).
5. Trước khi push: gộp fix brace vào `858426f1` để history bisect được (G12).

---

## 6. Trạng thái xử lý (2026-12-13 cuối ngày)

| Mục | Trạng thái |
|---|---|
| G1 buffer reader 1 MiB | **Đã sửa** trong 0031: buffer merge reader 256 KiB. Chưa đo RSS merge nhiều run riêng (run21 RSS tổng 2.240 MiB). |
| G2 nhánh lỗi setvbuf | Đóng — xác nhận không double-close/leak mới (đúng như kết luận gốc); hành vi file run còn lại giữ nguyên như mọi lỗi merge khác. Không cần code change. |
| G3 ngữ nghĩa Close | **Đã sửa** trong 0031: ghi chú ngữ nghĩa buffered-close tại điểm gọi. |
| G4 parity `.ipc` thủ công | **Recipe đã có, kết luận bị phản chứng một phần**: `rust/scripts/check-ipc-parity.py` so từng cặp `.ipc` giữa hai build (identical / epoch-only ≤8-byte spans ≤256 B / FAIL). **[đo]** trên harness 80 file với 0033: build độc lập (kể cả `--embedding-concurrency 1`) cho 4/6 file identical, nhưng `entities/0` lệch thứ tự hàng (57.126 byte khác, cùng size) và `files/0` lệch 657 byte — tức parity byte giữa hai build độc lập **không** đạt được do thứ tự hàng commit không xác định, không phải do writer. Claim parity trong commit 0030 chỉ đúng cho cùng một dữ liệu segment qua writer cũ/mới. Recipe dùng để đo lại khi nghi ngờ đường ghi; không dùng làm gate byte-parity giữa các lần build độc lập. |
| G5 planning↔pipeline coupling | **Đã sửa**: `planning.rs` import trực tiếp từ nguồn — `super::entry::IndexingContext` và `super::pipeline::helpers::{read_source, throw_if_cancelled}` (helpers nâng lên `pub(super) mod`), không còn qua re-export của coordinator `pipeline.rs`. `commit_sink` vẫn import `report_indexing`/payload helpers từ `pipeline` — đó là chiều phụ thuộc của sink vào coordinator, giữ nguyên có chủ đích. |
| G6 DiffPlan visibility | Đóng — thông tin, không cần hành động. |
| G7 tách installer agent | Đóng — thông tin; các đợt tách install tiếp theo (json_server, io_helpers, detect, shaped, server_entry, upgrade) đều giữ nguyên hành vi, test install xanh. |
| G8 khám phá test | Đóng — đúng như kết luận gốc; các đợt tách test sau đó (named `tests.rs`) vẫn giữ nguyên số test khám phá. |
| G9 build.sh --check | **Đóng**: patch thí nghiệm 0019–0022 đã dọn khỏi `native/patches/` (giữ bản tại `~/.cache/zvec-grep/receipts-20261213/native-experimental-0019-0022/` kèm SHA256); `native/build.sh --check` pass trên chuỗi tracked (nay gồm 0032/0033, stamp `25766eed…`). |
| G10 docs/run21 | **Đã sửa**: header waste-audit đã cập nhật lên 0031; run21 ghi nhận ở §1 trên. |
| G11 test trực tiếp planning/commit_sink | **Đã sửa đủ cả hai nửa**: `planning::compute_diff` (trước đó) và thêm 10 test trực tiếp trong `commit_sink::tests` — `bulk_commit_native_row_count` (root/nested/saturate), `pending_commit_row_count`, `pending_commit_payload_bytes`, `CommitMode::of`, `apply_commit_delta` (+saturate), và `commit_incremental_file`/`commit_bulk_files` qua fake `IndexStorage` (success / invalid-argument ghi failure / storage-failure lan truyền / batch rỗng không gọi storage). |
| G12 commit hỏng trong history | **Đã sửa**: fix brace đã gộp vào commit tương ứng bằng rebase (chuỗi 7 commit, cây tip không đổi); các mốc hash trích trong tài liệu này (`858426f1`/`621e1874`) vì thế đã cũ. |
