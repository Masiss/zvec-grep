# Audit loạt commit local chưa push — 2026-12-13

**Phạm vi:** 20 commit `origin/main..HEAD` (`8f9bc4e1` → `04479f98`), gồm đợt refactor Phase 3–8, native 0028, docs. **Mốc chụp:** 2026-12-13 ~13:20; hai commit `47674236` (native 0029/W1, 0030/W3) và `a1125fdf` (Tier-3 splits) landed **sau** mốc này và không nằm trong audit — xem §6.
**Trạng thái:** audit code + kiểm chứng cục bộ lúc viết; trạng thái xử lý từng mục F1–F9 cập nhật cuối ngày 2026-12-13 ở §7 bên dưới. Các commit audit này vẫn chưa push tại thời điểm cập nhật đó.
**Mục đích:** tìm vấn đề còn tồn tại trước khi push/release.

Nhãn: **[đo]** = đã chạy lệnh; **[code]** = đọc diff/source; **[suy luận]** = suy ra từ code, chưa có test.

---

## 1. Đã kiểm chứng gì

| Việc | Kết quả **[đo]** |
|---|---|
| `cargo check --workspace --all-targets` (target dùng chung) | **PASS**, 33,4 s |
| `cargo test -p zg-engine --lib clean_scan -- --test-threads=1` | 10 passed |
| `cargo test -p zg-engine --lib freshness -- --test-threads=1` | 16 passed |
| `cargo test -p zg-engine --lib drains -- --test-threads=1` | 4 passed (drain/fail-fast) |
| `cargo test -p zg-engine --lib failure -- --test-threads=1` | **SIGBUS** ở `graph_tests::sqlite_insert_failure_preserves_entities_and_retries_after_reopen` (xem F6) |
| Test trên chạy **solo** | PASS, 1,07 s |
| `native/verify.sh dist/native/linux-x86_64` | `SDK symbols OK` |
| Số liệu run19 trong docs (pass 470,1 s; optimize 6,9 s; sampler peak 2.193 MiB) | khớp artifact `/tmp/zgprof-e2e-run19` |

Chưa chạy: daemon/CLI/MCP suites, e2e mới, test suite native của zvec, stress/soak.

---

## 2. Phát hiện

### F1 — (Trung bình) Ràng buộc SDK runtime không có guard, cho `zvec_collection_upsert_owned`

**[code]** `rust/crates/zvec-rust/src/collection.rs`: symbol được khai báo `extern "C"` cục bộ và gọi trực tiếp trong `Collection::upsert_owned`. Không có `dlsym`, không kiểm tra version (`zvec_get_version_*` chỉ tồn tại như API, không ai so sánh).

Hệ quả: chạy binary mới với dist SDK **< 0028** (ví dụ backup 0027 `2b2816c8`) → `undefined symbol: zvec_collection_upsert_owned` ngay lần upsert đầu của fresh build (hoặc lúc load nếu `-z now`). `native/verify.sh` chỉ kiểm symbol của **SDK đang build**, không kiểm cặp binary↔SDK lúc chạy.

Đề xuất: kiểm tra symbol/version một lần khi mở store, lỗi nêu rõ "cần SDK ≥ 0028"; hoặc `dlsym` + fallback path `upsert` (borrowed) cho SDK cũ. Ghi yêu cầu SDK vào ghi chú release.

### F2 — (Trung bình) `upsert_owned` bỏ qua cờ `owned` và không đòi lại quyền sở hữu khi lỗi

**[code]** `rust/crates/zvec-rust/src/doc.rs:30-45`: `Doc::from_raw` (unsafe, **không** kiểm null) và `from_borrowed` (`owned: false`, `pub(crate)`) cùng tạo `Doc`. `upsert_owned` `mem::forget` **mọi** doc rồi mới gọi FFI:

- Nếu một `Doc` borrowed lọt vào `upsert_owned`, native `convert_zvec_docs_owned` move rồi `delete` vỏ heap → chủ sở hữu thật drop lần nữa ⇒ **double free**.
- Nếu FFI trả `InvalidArgument` (nhánh "null entry, ownership stays with caller" trong `c_api.cc`), Rust đã `forget` cả batch ⇒ **leak toàn bộ Doc của batch** (không chỉ doc null).

Comment trong code thừa nhận nhánh này "none reachable", nhưng `from_raw`/`from_borrowed` công khai trong crate nên nó phụ thuộc quy ước, không phải bất biến kiểu.

Đề xuất: `debug_assert!(doc.owned)` + trả lỗi rõ ràng ở release; khi FFI lỗi, dựng lại `Vec<Doc>` từ `ptrs` (vẫn hợp lệ trên nhánh chưa tiêu thụ) và drop, hoặc tách hàm `upsert_owned` chỉ nhận kiểu `OwnedDoc` không thể tạo từ borrowed.

### F3 — (Trung bình) Hành vi native mới của 0028 không có test mới

**[code]** Patch `0028` không sửa file test native nào; diff Rust trong `fa83fb3c` chỉ *cập nhật* test sang API owned (2–10 dòng/file), không thêm test cho:

- preflight `multi_get` lỗi → fallback `has()` từng key;
- duplicate pk trong cùng batch (đường fallback + last-wins);
- `fetch` gom nhóm theo segment với pk missing/tombstone/pending;
- FTS mid-term flush (`batch_bytes > kBulkBatchBytes`), term bị cụt, và merge chạy lại sau lỗi.

Đường happy path có test cũ (store fetch, bulk ingest) chạy qua, nhưng các nhánh trên chỉ có run19 e2e làm bằng chứng.

**Đề xuất cụ thể (test plan).**

| # | Test | Tầng / file | Kích hoạt | Assert | Effort |
|---|---|---|---|---|---|
| T1 | Duplicate pk trong **một** batch | Rust — `storage/store/tables_tests.rs` | 2 `Doc` cùng pk (A rồi B) trong 1 `write_docs` (chunk 1024 ⇒ cùng batch native) | `fetch` trả **đúng 1** entity nội dung **B**; count = 1; FTS/vector của B đúng; search term của A không trả doc đó | ~30 dòng |
| T1b | Pk đã tồn tại + 1 bản nữa trong batch | Rust — cùng file | Ghi A ở pass 1, pass 2 ghi lại A + B cùng batch | cả hai đi `handle_upsert` (không `upsert_prechecked` bản thứ hai) ⇒ không sinh doc-id thứ hai cho cùng pk | ~15 dòng |
| T2 | Preflight happy path ở quy mô chunk | Rust — cùng file | fresh build 2.048 doc (2 chunk) vào collection trống | count tuyệt đối, fetch đủ theo pk, không row mồ côi; kết quả **bằng** đường ghi từng batch nhỏ | ~40 dòng |
| T3 | `multi_get` lỗi → fallback | C++ — tách hàm thuần `compute_prechecked(pks, found_ids, batch_unique) -> vector<bool>` | unit test bảng quyết định (miss, miss+hit, trùng batch, `found_ids` rỗng = lỗi) | lỗi ⇒ **toàn 0** (mọi doc đi `handle_upsert`); các case còn lại đúng bảng | ~40 dòng + refactor nhỏ |
| T3b | (tuỳ chọn) fault injection end-to-end | C++ — `tests/db/collection_test.cc` + `#ifdef ZVEC_TEST_HOOKS` | ép `multi_get` fail | write vẫn thành công, kết quả giống đường thường | ~30 dòng |
| T4 | Fetch matrix | Rust — `storage/store/tables_tests.rs` | `ZG_SEGMENT_MAX_DOCS=2` (`domain/workspace.rs:52`) ⇒ ≥2 segment; ghi A,B,C (seg 1), D (seg 2), xoá B; fetch `[A, A, missing, B, C, D]` | map trả đúng `{A, C, D}`; trùng A gộp 1; missing/tombstone **không** thành entry null; D từ segment 2; không lỗi | ~60–80 dòng |
| T4b | Pending overlay | Rust — cùng file | fetch ngay sau khi ghi, trước khi segment publish | doc pending vẫn thấy được | ~20 dòng |
| T5a | FTS mid-term flush | C++ — `tests/db/fts_bulk_test.cc` (mới) | knob `bulk_batch_bytes_` (mặc định `kBulkBatchBytes` 16 MiB, `fts_column_indexer.h:278`) đặt 4 KiB; corpus 1 term nhiều doc/position | toàn bộ postings đúng (search trả đủ doc), stat `total_docs` đúng, sealed marker có, reopen đọc được | ~80 dòng + knob |
| T5b | Term cụt + merge lại | C++ — `tests/db/fts_bulk_test.cc` + `tests/db/crash_recovery/` | inject flush fail giữa term (`fts_column_indexer.cc:1230`) | `bulk_finish` lỗi, **không** sealed marker, reopen từ chối segment (hành vi cũ), merge lại cho kết quả **bằng** control index build sạch | ~70 dòng |
| T5c | Encoder round-trip (rẻ, không cần knob) | C++ unit | term nhiều position | packed bytes round-trip + byte-equivalent với `encode` | ~30 dòng |

**Điều kiện đóng F3:** với từng test phải làm **mutation check** — revert đúng hunk tương ứng (preflight `collection.cc:2098-2117` / fetch grouping `:2679-2702` / mid-term flush `fts_column_indexer.cc:1230`) rồi chứng minh test **fail**, sau đó restore. Test pass trên cả code cũ và mới không tính là đã phủ.

**Phạm vi thi hành:** test native **không** chạy trong `native/build.sh` và không nằm trong CI hiện tại của repo này ⇒ muốn đóng F3 phải nêu rõ recipe/CI chạy gtest của zvec, nếu không test sẽ chết.

**Thứ tự:** T1 → T4 → T2 → T5a/T5b → T3. Trong đó T1 và T5b là hai test bảo vệ đúng lớp lỗi nguy hiểm nhất (sinh doc-id trùng / segment hỏng sau merge lỗi).

### F4 — (Thấp) Preflight cấp phát 2 bản pk mỗi batch

**[code]** `collection.cc` (`write_impl`): mỗi lần gọi tạo `std::vector<std::string> pks` (copy từng pk) + `std::unordered_set<std::string> seen_in_batch` (copy lần nữa). Với 1.024 row × ~2.080 commit ⇒ ~2,1 M cấp phát nhỏ mỗi pass. Đi ngược mục tiêu N2 (bỏ copy) một phần.

Đề xuất: `std::string_view` + hash set theo view (dữ liệu pk sống trong `docs` suốt lời gọi), hoặc buffer thread-local dùng lại.

### F5 — (Thấp) `CleanScanEligibility.reason` không có người dùng

**[code]** `clean_scan.rs`: reason được tính cho từng điều kiện nhưng không nơi nào đọc (grep không thấy consumer trong `pipelines/indexing`). Quyết định `eligible` thì đúng và thứ tự giữ nguyên (test `eligibility_table_over_index_options` pass).

Đề xuất: log/telemetry lý do (hữu ích khi vận hành thấy "clean scan không chạy"), hoặc bỏ enum để tránh bit-rot.

### F6 — (Thấp, độ ổn định test) SIGBUS khi chạy suite serial dưới tải

**[đo]** Filter `failure` (chạy serial trong 1 process) chết SIGBUS ở `storage::store::graph_tests::sqlite_insert_failure_preserves_entities_and_retries_after_reopen`; chạy solo PASS 1,07 s. Commit `fa83fb3c` đã ghi nhận "serial suites SIGBUS-flake under load", nhưng chưa có nguyên nhân.

Rủi ro: mọi tuyên bố "all tests pass" hiện phụ thuộc tải máy; nếu SIGBUS đến từ `mmap` trên file bị truncate/rotate (native hoặc SQLite) thì đây là lỗi thật, không chỉ test.

Đề xuất: bắt backtrace/core cho đúng test này; xác định mapping/file; nếu là mmap-vs-truncate thì sửa, nếu là hạ tầng test thì ghi rõ điều kiện chạy.

### F7 — (Thông tin) Các refactor lớn: kiểm tra tương đương

- **CommitSink extraction** (`2d13d2f2`): so khớp dòng cho thấy gần như move thuần — 627 dòng xoá khỏi `pipeline.rs`, 613 dòng thêm vào `commit_sink.rs`, 57 dòng "chỉ-xoá" là import/kiểu đã chuyển sang module khác, 40 dòng "chỉ-thêm" là header/import mới. Test drain/fail-fast (4) pass.
- **Candidate-loop fold** (`5ecf43c4`): đọc diff, `continue` của nhánh không-embedding được thay bằng `Ok(false)` để bỏ `drain_one_if_full`, đúng hành vi cũ; thứ tự flush/drain/cancel ở `finish_pass` giữ nguyên.
- **`IndexStorage` narrowing** (`1b40ecfd`): `include_unfinished` chỉ tác động `ChangeScope::Paths` nên `unfinished_paths = []` cho `Full` là no-op như cũ; sort cho `Scoped` được giữ; `commit_one` lấy outcome đầu tiên — khớp "một outcome/file".
- **Hooks injection** (`d1a3fa99`): `FinalizeGate::pause_after_snapshot` chỉ chặn khi được `arm()` (chỉ `#[cfg(test)]`); `OptimizeHook::default()` là `new(0,false)` ⇒ no-op ở production; `StateLockWaitTelemetry::record` luôn chạy (không mất số).
- **Freshness/clean-scan** (`f16f21f8`): thứ tự điều kiện giữ nguyên, `TreeDigest` chỉ đổi kiểu; 10+16 test pass.

### F8 — (Thông tin, có từ trước) `ZVEC_GREP_MAINTENANCE_LEASE=off` vẫn bypass lease ở production

**[code]** `StoreHooks::production()` đọc env và map `off → Bypass` kể cả ngoài `cfg(test)`. Tiền lệ này **không đổi** bởi loạt commit này (commit nói "exact old precedence"), nhưng là footgun vận hành: hai process có thể chạy maintenance đồng thời trên cùng index. Nên ghi vào tài liệu vận hành hoặc chỉ cho phép `off` khi `cfg(test)`.

### F9 — (Thông tin) Tính tái lập stamp khi có patch thí nghiệm chưa track

**[đo]** Working tree còn `native/patches/0019-0022` untracked; `native/build.sh --check` so với tập patch *tracked* nên stamp local sẽ lệch. CI clean checkout mới là nguồn chuẩn. Đây là tình trạng đã biết, không phải lỗi của loạt commit.

---

## 3. Bảng kết luận theo commit

| Commit | Loại | Kết luận |
|---|---|---|
| `fa83fb3c` native 0028 | feature | F1, F2, F3, F4 |
| `1b40ecfd` storage narrowing | refactor | Không thấy lỗi; xem F7 |
| `d1a3fa99` hooks injection | refactor | Không thấy lỗi; F8 (tiền lệ) |
| `5ecf43c4` fold candidate loop | refactor | Tương đương (đọc diff) |
| `c27fc1ab` copy eliminations | refactor | `StoredEntity.file` → `Arc<FileRecord>`; thứ tự id truyền vào fetch đổi (không có hợp đồng) — chấp nhận |
| `119335bc` store-mode | refactor | Cơ học, compile OK; chưa chạy test riêng |
| `f16f21f8` freshness/clean-scan | refactor | Quyết định giữ nguyên; test pass; F5 |
| `ba798a7c` transition table | refactor | Diff lớn nhưng chủ yếu bảng+test; **chưa chạy** suite daemon |
| `2d13d2f2` CommitSink | refactor | Move gần thuần; drain tests pass |
| `8f9bc4e1` embedding_control | refactor | Compile OK; không chạy test riêng |
| 4 commit docs + `16f99309` | docs | Số liệu run19 khớp artifact; không rủi ro code |

---

## 4. Thứ tự đề xuất trước khi push

1. **F2** (double-free/leak) và **F1** (guard SDK) — sửa nhỏ, đóng rủi ro an toàn/vận hành.
2. **F3** — thêm test cho preflight/fetch/FTS; đây là điều kiện để tin 0028 ngoài một run19.
3. **F6** — triage SIGBUS: nếu là mmap-vs-truncate thì là lỗi thật.
4. **F4/F5/F8** — dọn dẹp nhỏ, có thể gộp cùng PR.

## 5. Giới hạn của audit này

- Không chạy daemon/CLI/MCP suite, không chạy e2e mới, không chạy native test của zvec.
- F3/F4 dựa trên đọc code + run19, chưa có phép đo riêng cho preflight/fetch.
- F6 mới tái hiện 1 lần dưới load 12,9; chưa lấy được backtrace.

---

## 6. Commit landed sau mốc

`47674236` (0029/W1, 0030/W3), `a1125fdf`, `858426f1`, `621e1874` được audit riêng, đầy đủ hơn:
**`rust/docs/post-snapshot-audit-20261213.md`** (G1–G10). Không lặp lại nội dung ở đây.

---

## 7. Trạng thái xử lý (2026-12-13 cuối ngày)

| Mục | Trạng thái |
|---|---|
| F1 guard symbol `upsert_owned` | **Đã sửa**: resolve lazy qua `dlsym` (Unix) với lỗi `NotSupported` rõ ràng trên SDK cũ thay vì abort lúc load. |
| F2 validate quyền sở hữu Doc | **Đã sửa**: validate non-null + owning Doc trước FFI (native huỷ Doc sau khi convert; đường null-entry của native không tiêu thụ nhưng Rust đã `forget` replicas sẽ leak cả batch nếu không chặn trước). |
| F3 test đường native 0028 | **Đã sửa phần lớn**: thêm test trực tiếp qua `zvec-rust` (đường native thật, không qua Store layer vốn đã chặn duplicate trước): `test_upsert_owned_duplicate_pk_same_batch_last_wins` (duplicate pk cùng batch qua `upsert_owned`, last-wins), `test_fetch_pending_missing_and_tombstone` (fetch từ writing segment chưa flush, pk missing bị bỏ qua, tombstone vắng mặt kể cả sau flush). Cả hai PASS trên SDK 0033. **Review phần còn sót (2026-12-13 tối)**: thiết kế sản phẩm của cả ba nhánh đều đúng khi đọc code — (1) fallback `multi_get`→`has()` giữ alignment `doc_ids`/`pks` và tolerance missing=nullptr; (2) mid-term flush ghi positions sớm là idempotent khi re-drive, postings ghi đúng một lần ở cuối term, lỗi flush/term-truncated làm `bulk_finish` fail → seal fail lan lên và segment thiếu sealed-marker bị từ chối mở (marker gate), không bao giờ tin index dở; (3) flush ở biên term là batch write thường, đã chạy ở quy mô harness từ trước. Điều kiện mutation ở §2 cần hiệu chỉnh cho nhánh (2): revert hunk mid-term flush chỉ đổi bound bộ nhớ 16 MiB chứ không đổi kết quả, nên mọi test dựa trên kết quả đều pass trên bản revert — mutation đúng là drop-batch tại chỗ flush giữa term. Đã chạy mutation đó (build riêng vào thư mục dist tạm, chạy trực tiếp test binary với `LD_LIBRARY_PATH` trỏ bản mutate; `cargo test` tự chèn dist thật vào library path nên không dùng cho mutation được): test FAIL (commonterm 1482/8000), bản đúng PASS (term/unique/phrase đủ số, kể cả sau reopen). Test: `tables_tests::f3_bulk_fts_midterm_flush_preserves_common_term_postings` (ignored kiểu controlled probe như `probe_bulk_writer_batch_sizes`, chạy ~5 s; 8.000 fragments × term lặp 2.500 lần ⇒ batch merge vượt 16 MiB ngay giữa term). **Giới hạn đã chấp nhận**: nhánh fallback `has()` khi `multi_get` lỗi và nhánh term-truncated do lỗi ghi RocksDB không ép được từ Rust một cách an toàn (cần FaultInjectionTestFS của native gtest — không build ở đây; xoá file dưới DB đang mở là UB) ⇒ hai nhánh này đóng bằng inspection, ghi rõ chưa có test fault-injection. |
| F4 preflight copy pk | **Đã sửa** trong 0031: `multi_get` nhận `string_view`, `seen_in_batch` dùng set `string_view` (C++17 nên điểm tra `pending_` vẫn dựng string tạm — đã ghi chú trong code). |
| F5 reason không có người dùng | **Đã sửa**: lý do clean-scan không đủ điều kiện giờ được log tại điểm quyết định. |
| F6 SIGBUS dưới tải | **Đã phân loại từ coredump có sẵn — lỗi hạ tầng test, không phải product code**: các core ngày 2026-12-13 (vd PID 4144570 lúc 13:55, command `... service --test-threads=1`; PID 3296361 lúc 12:26, filter `failure`) đều là SIGBUS/BUS_ADRERR với **si_addr == rip nằm trong text segment của bản copy `libzvec_c_api.so` trong cargo target dir** (`rust-target-recovered-20261105/debug/libzvec_c_api.so`, fault offset 0x192ed0 / 0xf9c23e), tức file đang mapped bị truncate/ghi đè trong lúc process chạy — cơ chế: một cargo invocation khác trên cùng `CARGO_TARGET_DIR` (chia sẻ giữa các session, lúc đó chạy song song) chép lại `.so` vào target dir giữa lúc suite serial của session này đang chạy. Lỗi mmap dữ liệu index sẽ có si_addr trong mapping của file index, không phải trong text của `.so`. Bằng chứng lưu tại `~/.cache/zvec-grep/fix-20261213/f6-evidence.txt`. Giảm thiểu: `native/build.sh` nay cài thư viện bằng temp+rename nguyên tử (process đang chạy giữ inode cũ); kỷ luật vận hành: không chạy hai cargo invocation trên cùng một target dir, không rebuild SDK/bản copy trong target dir khi suite đang chạy, xoá bản copy `.so` cũ trong target trước các lần chạy dài. Sau phân loại này, session fix chạy thêm 8× filter `failure` + full serial suite (875 passed) đều PASS. |
| F7 refactor lớn tương đương | Đóng — các đợt refactor sau đó đều kiểm chứng bằng normalized-diff (chỉ import/visibility) + compile + test theo vùng; không phát hiện lệch hành vi. |
| F8 lease=off ở production | **Đã sửa**: `ZVEC_GREP_MAINTENANCE_LEASE=off` chỉ còn hiệu lực trong test build (`cfg(test)`); production bỏ qua. |
| F9 stamp với patch untracked | **Đóng**: patch thí nghiệm 0019–0022 đã dọn khỏi `native/patches/` vào `~/.cache/zvec-grep/receipts-20261213/native-experimental-0019-0022/` (kèm SHA256SUMS); `native/build.sh --check` pass (stamp `25766eed…` trên chuỗi tracked gồm 0032/0033, `verify.sh` OK, GLIBC max 2.30, OpenSSL tĩnh). |
