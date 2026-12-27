# F01 · `--limit` quá lớn làm overflow target recall · Low · SOURCE-CONFIRMED · DEFECT

## Contract và preconditions

`ContextOptions.limit` là `Option<usize>` công khai. CLI chỉ kiểm tra số nguyên dương, không đặt trần. Khi workspace có file có thể tìm và request chạy indexed FTS/vector search, limit được nhân với hệ số recall. Input hợp lệ phải bị từ chối bằng lỗi typed hoặc được xử lý an toàn; không được panic hay làm giảm recall im lặng.

## Vị trí

- `crates/zg-engine/src/pipelines/indexed_search/pipeline/recall.rs:71-82`
- `crates/zg-engine/src/pipelines/indexed_search/pipeline/recall.rs:108-116`
- `crates/zg-engine/src/pipelines/indexed_search/pipeline.rs:182-227`
- `crates/zg-engine/src/api/context/options.rs:63-70`
- `crates/zg-cli/src/args/query.rs:52-53`
- `crates/zg-cli/src/values.rs:3-9`

## Cơ chế

`collect_adaptive_recall` tính `(limit * 5).max(50)` trước vòng lặp có giới hạn độ sâu. Không có phép nhân checked và cũng không validate limit ở engine boundary. Với limit đủ lớn nhưng vẫn parse được, build debug panic khi nhân. Khi tắt overflow checks, input gần `ceil(2^64/5)` làm tích wrap thành `4`, nên target bị hạ xuống `50`. Khi đã gom 50 entity duy nhất, vòng lặp có thể dừng ở độ sâu ban đầu 200 dù limit yêu cầu lớn hơn và depth cap còn cho phép recall sâu hơn.

MCP `SearchInput` có schema riêng giới hạn limit trong `1..=50`, nên input này không đi qua schema MCP. CLI và caller trực tiếp của engine chưa có cùng giới hạn.

## Probe

Source: [`limit_overflow.rs`](../probes/limit_overflow.rs). Probe độc lập chứa đúng biểu thức ở source và dùng `3689348814741910324` (`ceil(2^64/5)` trên host 64-bit này).

```text
rustc --edition=2024 --crate-name limit_overflow probes/limit_overflow.rs -o probes/limit_overflow_debug
probes/limit_overflow_debug 3689348814741910324
rustc --edition=2024 -C overflow-checks=off --crate-name limit_overflow probes/limit_overflow.rs -o probes/limit_overflow_release
probes/limit_overflow_release 3689348814741910324
```

Quan sát thực tế:

- Probe debug thoát mã 101 với `attempt to multiply with overflow` tại phép nhân.
- Tắt overflow checks: `limit=3689348814741910324 target=50`.

Oracle: không panic và không wrap target xuống. Probe xác nhận primitive, chưa chạy `ZvecGrep::context` end-to-end vì snapshot không có native/ORT artifact đã xác minh và build hooks mặc định có thể tải chúng.

## Tác động và nguyên nhân gốc

Một request CLI/API hợp lệ có thể làm tiến trình debug crash; ở release, recall có thể dừng sớm. Phạm vi hẹp là limit cực lớn trên indexed retrieval. Nguyên nhân gốc là nhân input công khai với hệ số tuning bằng unchecked arithmetic trước khi áp giới hạn.

Có thể validate một trần ở engine boundary hoặc tính target bằng checked/saturating arithmetic rồi cap theo recall depth được hỗ trợ. Một quy tắc chung cũng tránh CLI/API và MCP nhận miền giá trị khác nhau.

## Quét đường anh em

| Đường | Trạng thái | Bằng chứng |
|---|---|---|
| CLI indexed query (`--limit`) | BỊ ẢNH HƯỞNG | Parser chỉ đòi số dương; đi vào `SearchPlan.limit`. |
| Public `ZvecGrep::context` | BỊ ẢNH HƯỞNG | `ContextOptions.limit` không được engine validate. |
| MCP `search` | KHÔNG BỊ ẢNH HƯỞNG VỚI INPUT NÀY | JSON schema khai báo `1..=50`. |
| Direct `--rg` | KHÔNG ÁP DỤNG | Dùng lexical pipeline độc lập, không gọi adaptive indexed recall. |
