# Prereg v5 — C# mới, biên thân hàm AST (confirmation cho replay)

Frozen: 2026-11-28, trước khi tạo/nhìn batch v5. Kế thừa PREREG-v2/-v3/-v4.
Phạm vi: **chỉ C#**; không Rust, không schema, không reindex, không engine change.

## Vì sao

Replay chẩn đoán (`REPORT-REPLAY.md`) tái lập gain khi đổi biên candidate sang thân hàm AST
(+12 vs +8, 0 mất trên 7 ca TES-đủ). Bộ chẩn đoán chọn vì đã biết gain, nên cần batch C# mới
freeze trước khi chạy để kiểm lại.

## Batch v5

- 24 ca C#, file **mới** (disjoint với v2.1/v3.1/v4.1/v5, roadmap dev+confirm, v2, v3, v4).
- Câu hỏi operation-style (không token duy nhất, không tên symbol đầy đủ).
- 1 symbol AST/ca, body 120–1024 B, 4 assertion literal duy nhất nằm trong byte-slice body.
- Chọn theo `sha256(path::symbol)`; freeze trước khi chạy; không dùng output TES.

## Arm (không đổi selector)

- **T** = TES (binary `6572433457…`, cùng corpus/index/model cache).
- **W** = selector đóng băng với `unit=window` (đối chứng biên).
- **B** = selector đóng băng với `unit=body` (thân hàm từ extractor hiện có).
- Pool = trace `context_group_items`; ordering `(-term_count, -cue, rank, path, a)`; cap 24;
  shortlist 8; swap cross-window ≤2; caps 64 item / 24 576 B. Gold không vào selector.

## Gate (ký trước)

- `opportunities ≥ 8` (pack B khác T), `gained_cases ≥ 2`, `gained_assertions ≥ 6`,
  **0 assertion mất** so với T, 0 integrity/cap, bytes(B) ≤ bytes(T), tokens(B) ≤ 1.10×T,
  index-absent ≤ 20%.
- PASS → body-boundary đáng theo tiếp (so chi phí reuse vs index-time trước khi mở gì khác).
- FAIL → dừng hướng body-boundary theo cây quyết định của owner; ghi nhận, không tune.

## Ranh giới

Offline; artifact trong `~/.cache/zvec-grep/rag-potion-evidence-proposal-20261128/`;
không commit, không đổi default, abort nếu disk <2 GiB hoặc corpus hash đổi.
