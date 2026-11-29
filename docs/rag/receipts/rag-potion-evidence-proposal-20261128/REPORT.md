# Báo cáo — Potion đề xuất đoạn dẫn chứng ngắn (body-only pilot, offline)

Ngày: 2026-11-28. Trạng thái: **NO-GO** cho arm E trên thiết kế đã freeze; Rust của batch
confirmation **INCONCLUSIVE** vì batch không có recall (không phải kết quả của E).
Không engine patch, không reindex, không commit/merge/push/deploy.

## 0. Thiết lập

- Base `088fa23` (ignore-policy fix), worktree mới theo yêu cầu owner:
  `/home/masis/src/zvec-grep-rust-rag-potion-20261128`, branch
  `work/rag-potion-evidence-proposal-20261128` (tạo từ base, chưa commit gì).
- Dữ liệu: batch dev + confirmation của roadmap (đã freeze trước khi tôi nhận việc), SHA
  `901e3efe…` / `572e4f8a…`; TES packs/traces có sẵn; TES binary `6572433457…`; corpus nguyên vẹn.
- Model: `local/potion-code-16m-v2` rev `e9d2a44c…`, bảng token tĩnh `[63457, 256]`, offline
  mean-pool + L2; đây là **offline-only**, không phải vector do query route của engine tạo.
- Scoring: `run_quality.py::score` đóng băng (sha/bounds/content/caps/assertion coverage).
- Prereg + hash: `PREREG.md` `acf2ef02…`; script `pilot_s.py` `c895edc6…`, `pilot_e.py` `f5341ead…`.
- Roadmap arm C **không dùng được** làm đối chứng: B/C/D abstain 96/96 (`EXECUTION-REPORT.md`).
  Vì vậy S được định nghĩa lại theo plan §2 (body-AST, ngoài index) và freeze trước khi đo.

## 1. Kết quả frozen (T = TES, S = body-AST, E = S + Potion trong cùng tier)

| Batch | Split | T hits | S hits | E hits | S lost vs T | E lost vs T | E gained vs S |
|---|---|---:|---:|---:|---:|---:|---:|
| dev | Rust | 76/96 | 76 | 76 | 0 | 0 | 0 |
| dev | C# | 76/96 | 76 | 72 | 0 | 4 | 0 |
| confirm | Rust | 5/96 | 5 | 5 | 0 | 0 | 0 |
| confirm | C# | 63/96 | 59 | 59 | 4 | 4 | 0 |

Byte/token (tổng theo split, pack delivered):

| Batch/split | bytes T→S→E | tokens T→S→E |
|---|---|---|
| dev Rust | 589 171 → 569 650 → 563 941 | 198 340 → 192 701 → 190 884 |
| dev C# | 588 690 → 574 659 → 573 715 | 157 839 → 154 689 → 154 511 |
| confirm Rust | 587 050 → 572 642 → 573 282 | 188 948 → 184 555 → 184 747 |
| confirm C# | 586 432 → 565 525 → 565 346 | 154 182 → 149 652 → 149 650 |

Integrity/cap errors: 0 ở mọi arm, mọi ca. Pack change: S 30/48 (dev 16R+14C; confirm 10R+19C),
E đổi lựa chọn đầu so với S ở 18/48 ca confirm nhưng không đổi kết quả assertion.

**Gate (đã ký trước):** cần ≥3 ca có assertion đúng mới so với S, gain ở cả Rust và C#, không
mất assertion so với S **và** T. Kết quả: gain = 0; confirm C# mất 4 assertion so với T (QC13,
cả S và E). → **NO-GO**, không tune.

## 2. Vì sao E không thể thắng trong thiết kế đã freeze

1. **Trần lợi ích bằng 0 của swap kiểu "siết trong window".** Body hợp lệ nằm trong window bị bỏ,
   nên mọi assertion trong body đã được window cũ phủ. Tightening chỉ có thể giữ hoặc mất
   coverage, không thể thêm. Vì vậy "gain ≥3" là bất khả thi theo cấu trúc, không phải do Potion.
2. **Biến thể cross-window (exploratory, dev-only)** — thay window A yếu bằng body từ window
   ngoài pack — vẫn **0 gain** (76→76 cả hai split), dù bytes giảm thêm (~1,6 KB Rust, ~3,9 KB C#)
   và precision tăng. Tức nguồn lợi không nằm ở việc hoán đổi window.
3. **Bề mặt cơ hội thật của đơn vị "body(symbol)" rất hẹp.** Trên confirmation, oracle cứu được
   16 ca và **toàn bộ 16 đoạn cứu nằm trong trace window** (không phải lỗi recall). Nhưng chỉ
   **2/16** đoạn cứu trùng khít một body symbol; 14/16 là span dưới mức symbol (vài dòng, nhánh
   `else`, cặp guard–action). Với 2 ca còn lại, structural key đã xếp body đó **hạng 1**, cosine
   xếp hạng 1–2 → **Potion không thêm thông tin** so với cấu trúc.
4. **S tự gây hại ở QC13**: bỏ window `OrganizationResourcePlanController.cs[323,2049)` để lấy body
   làm mất 4/4 assertion (window chứa dòng đúng ngoài body). E đổi body nhưng vẫn mất 4 so với T.

## 3. Giới hạn batch (phải ghi, không được quy cho E)

- Rust confirmation: TES chỉ **1/24 ca đủ**, 5/96 hits; 23 ca có gold 0% coverage dù file có trong
  corpus và 24/24 `source_sha256` khớp. Đây là lỗi recall/khả năng truy xuất của batch, không phải
  kết quả của S/E. Mọi tuyên bố "Rust không cải thiện" từ batch này là **INCONCLUSIVE**.
- C# confirmation: 15/24 đủ, 63/96 hits → đây là nửa batch duy nhất đủ sức đánh giá, và E không gain.

## 4. Khác biệt so với plan/roadmap (minh bạch)

- Plan yêu cầu "đối chứng cấu trúc chạy được"; roadmap C abstain 96/96 nên tôi dựng S body-AST
  theo plan §2 ("pilot body-only ngoài index"), dùng tree-sitter Rust/C# (crate đã cache, build
  offline 10 s), chỉ đọc source trong union trace window, không ghi index.
- Prereg được viết **sau** khi tôi đã đọc gold của 3 ca confirmation để chẩn đoán batch (QR02/QR03/QR05)
  và coverage A của 48 ca Rust. Không tham số nào lấy từ gold: stopword/cue/term-split tái dùng
  `ARM-RULES.md`, phần còn lại là quy tắc cấu trúc thuần. Đã ghi disclosure trong `PREREG.md`.
- Cross-window là chẩn đoán **sau** khi thấy kết quả frozen, **chỉ chạy dev**, không dùng để chốt
  gate, không tính là arm.

## 5. Tài nguyên

- Artifact root `~/.cache/zvec-grep/rag-potion-evidence-proposal-20261128/` — 106 MB (target build
  96 MB, bodies cache ~1 MB).
- Trước: disk avail 14 GB (98%), RAM avail ~4–5 GB, load 2,2. Sau: disk 14 GB, RAM avail 6 GB,
  load 3,5. Không abort. Thời gian harness: S 3,6 s dev / 3,8 s confirm; E 2,8 s / 3,8 s (96 ca,
  1 worker, model offline trong RAM). Không chạy latency engine (quality gate fail trước).

## 6. Verdict và bước tiếp theo được phép

- **Potion-segment path hiện tại: NO-GO.** Không có bằng chứng Potion thêm giá trị khi đơn vị là
  body symbol; trần lợi ích của swap trong window bằng 0; phần lớn cơ hội thật nằm ở span dưới symbol.
- Nếu owner muốn đi tiếp, cần **prereg mới + batch confirmation mới** (batch hiện đã dùng và nửa
  Rust không dùng được), với đơn vị chọn là span dòng / `guarded_action` thay vì body symbol, và
  swap phải cho phép lấy đoạn từ window ngoài pack. Không tái dùng confirmation để tuyên bố pass.
- Sửa batch Rust confirmation (recall 5/96) là việc riêng, trước mọi claim về Rust.
- Không thay đổi engine/index/model/default; worktree mới giữ nguyên tại `088fa23`, chưa commit.

## 7. Artifact

`PREREG.md`, `pilot_s.py`, `pilot_e.py`, `pilot_cross.py`, `compare.py`, `s-{dev,confirm}.json`,
`e-{dev,confirm}.json`, `packs-{s,e}-{dev,confirm}.json`, `compare-{dev,confirm}.json`,
`exploratory-cross-{S,E}-dev.json`, `bodies-{rust,csharp}.json`, `filelist-*.txt`,
`logs/host-{before,after}.txt`, `work/body-extractor/`, `work/target/`.

## 8. ERRATA + phát hiện exploratory (2026-11-28, sau khi báo cáo lần đầu)

**Sửa mục 2.3:** kết luận "chỉ 2/16 đoạn cứu trùng body symbol" là **sai** — nó chỉ kiểm tra
exact-match trong phạm vi pool 24 đoạn. Phân loại lại trên toàn bộ body của file:

- **14/16** đoạn cứu nằm **trong** một body symbol; 2/16 (QC02, QC14, C#) là span cắt qua
  symbol/comment.
- **16/16** đoạn cứu nằm trong trace window **không có trong pack A** (out-of-pack), và
  **16/16** body đúng có kích thước ≤1024 B (trừ 2 ca span).
- **13/16** nằm trong window có **rank > 24** → bị loại chỉ vì pool cap "≤24 đoạn" xếp theo
  window rank. Đây là nút thắt thật, không phải đơn vị body và không phải Potion.

**Exploratory trên dev (không dùng để chốt gate):** đổi pool sang **evidence-ordered**
(`term_count desc, cue desc, window.rank`) + swap cross-window (bỏ 1 item A yếu, thêm body từ
window ngoài pack, ≤2 swap):

| dev | T | rank-pool + cross-swap | evidence-pool + cross-swap |
|---|---:|---:|---:|
| Rust hits | 76 | 76 | **80 (+4, DR13, 0 lost)** |
| C# hits | 76 | 76 | 76 (0 lost) |
| Precision | — | ↑ nhẹ | ↑ nhẹ, bytes < T |
| Potion (E) | — | = S | = S (không thêm gì) |

DR13 trước đó có 0/4 assertion và pack A sát cap (24 545 B); oracle greedy không tính khả năng
*bỏ* item nên bỏ sót ca này → oracle upper bound là cận dưới thực tế.

**Hệ quả:** hướng rẻ và có upside là sửa thứ tự/cap pool + swap cross-window; Potion không đóng
góp. Cần batch confirmation **mới** (batch cũ đã dùng; nửa Rust của nó recall 5/96) trước khi
tuyên bố bất cứ điều gì.
