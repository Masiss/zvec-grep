# F02 · Freshness digest làm mất identity của mtime option và non-UTF-8 path · Low · SOURCE-CONFIRMED · DEFECT

## Contract và preconditions

Freshness probe phải bảo toàn identity của tuple `(path, size, modified time)` mà status scan so sánh. Host scanner biểu diễn modification time bằng `Option<u64>` và `PathBuf` giữ raw path identity. Với cùng path và size, `None` và `Some(0)` khác nhau; hai Unix path `src/\xff.rs` và UTF-8 `src/�.rs` cũng khác nhau dù `.display()` in cùng replacement character.

Có hai precondition hẹp: (a) mtime `None` chuyển sang đúng epoch zero hoặc ngược lại; (b) một tên non-UTF-8 được thay bằng tên UTF-8 replacement-character có cùng source size/mtime. Cả hai biểu diễn được bởi host/path types hiện tại.

## Vị trí

- `crates/zg-host-native/src/scanner/roots.rs:550-557` (scanner có thể trả `None`)
- `crates/zg-engine/src/pipelines/indexing/freshness_probe.rs:98-115` (lossy path + mtime encoding)
- `crates/zg-engine/src/pipelines/indexing/clean_scan/tree.rs:89-104` (đối chứng: trên Unix, clean-scan seal lấy raw path bytes)
- `crates/zg-engine/src/pipelines/indexing/freshness_probe.rs:193-200`
- `crates/zg-engine/src/pipelines/indexing/scan.rs:163-174`
- `crates/zg-engine/src/pipelines/indexing/planning.rs:99-107` (full plan matches records by raw relative path)
- `crates/zg-engine/src/pipelines/indexed_search/pipeline/tests.rs:1421-1458` (non-UTF-8 `SourcePath` is a supported test case)
- `crates/zg-engine/src/pipelines/indexing/service/operations.rs:50-58`
- `crates/zg-engine/src/pipelines/indexing/freshness_probe.rs:248-255` (comment và assertion của test hiện tại mâu thuẫn)

## Cơ chế

Sidecar digest ghi `file.relative_path.display().to_string()` và `file.modified_epoch_ms.unwrap_or_default().to_string()`. Path formatting làm mất raw bytes không phải UTF-8; mtime encoding làm mất presence bit. Do đó hai cặp state ở trên tạo cùng canonical bytes. `probe` chỉ so digest và trả `Unchanged`; `workspace_needs_refresh` lập tức trả `false`. Snapshot comparator đầy đủ giữ `PathBuf` identity, đồng thời bắt buộc stored mtime tồn tại rồi so sánh hai option.

## Probe

Sources: [`mtime_digest.rs`](../probes/mtime_digest.rs) and [`path_digest.rs`](../probes/path_digest.rs).

```text
rustc --edition=2024 --crate-name mtime_digest probes/mtime_digest.rs -o probes/mtime_digest
probes/mtime_digest
rustc --edition=2024 --crate-name path_digest probes/path_digest.rs -o probes/path_digest
probes/path_digest
```

Output thực tế:

```text
None="0" Some(0)="0" equal=true
```

Path probe output:

```text
display_left="src/�.rs"
display_right="src/�.rs"
canonical_equal=true
```

Oracle: khác path bytes hoặc khác `Option` state phải tạo khác digest. Hai probe xác nhận chính xác phép canonicalization trong `digest_of_slice`; source trace xác nhận digest bằng nhau đi tới early return unchanged. Chưa chạy filesystem transition end-to-end.

## Tác động và nguyên nhân gốc

`refresh wait` có thể bỏ qua status scan khi một file được thay bằng file có raw path khác nhưng cùng lossy display, size và mtime. Khi đó index giữ identity/path cũ và không thêm identity/path mới dù full status scan thấy một delete và một add. Timestamp `None`/`Some(0)` là collision độc lập trong cùng canonical encoder. Nguyên nhân gốc là digest không dùng encoding injective cho path và option-valued mtime.

Dùng encoding injective: raw path bytes (với length prefix) trên Unix và presence tag cho mtime option. Sửa test liền kề để khẳng định `None` khác `Some(0)`, thêm case hai raw paths có cùng lossy display, và vẫn kiểm tra digest ổn định cho input giống nhau.

## Quét đường anh em

| Đường | Trạng thái | Bằng chứng |
|---|---|---|
| Freshness sidecar fast path | BỊ ẢNH HƯỞNG | Digest collision trả `ProbeResult::Unchanged`. |
| Full status fallback | PHÂN BIỆT ĐƯỢC | `snapshot_matches` yêu cầu `Some` và so sánh option. |
| File có mtime dương và path UTF-8 thông thường | KHÔNG BỊ ẢNH HƯỞNG BỞI COLLISION NÀY | Không đi qua hai va chạm đã xác nhận. |
| Sidecar thiếu/hỏng/unavailable | KHÔNG BỊ ẢNH HƯỞNG BỞI COLLISION NÀY | Probe fallback sang status scan. |
