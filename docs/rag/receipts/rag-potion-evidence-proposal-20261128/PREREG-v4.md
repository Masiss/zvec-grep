# Prereg v4 — Rust symbol-disjoint (file đã thấy, symbol chưa)

Frozen: 2026-11-28, trước khi tạo/nhìn batch v4. Kế thừa PREREG-v2/-v3; cùng arm V/VE.

## Vì sao

Rust file-disjoint đã cạn: 41 file chưa dùng nhưng **0 symbol** đủ điều kiện; batch v3 lấy nốt 8
symbol cuối. PREREG-v3 yêu cầu Rust `gained_cases ≥ 1` khi có ≥6 cơ hội, batch v3 cho 0/8 →
Rust NOT STABLE. Batch này kiểm tra lại Rust trên split yếu hơn nhưng hợp lệ.

## Split (khai báo trước, yếu hơn file-disjoint)

- 24 ca Rust, **symbol-disjoint**: file **có thể** đã xuất hiện trong batch cũ, nhưng
  (a) symbol mới chưa từng là gold, (b) range không overlap bất kỳ gold span nào của
  v2.1/v3.1/v4.1/v5/roadmap dev+confirm/v2/v3.
- Body 120–1024 B; 4 assertion literal duy nhất, nằm trong byte-slice body.
- Câu hỏi **operation-style** (không token duy nhất, không tên symbol đầy đủ), giống v3.
- Chọn theo `sha256(path::symbol)` tăng dần; freeze trước khi chạy. Không dùng output TES.

## Arm (không đổi)

T = TES; V = evidence-ordered pool ≤24 + cross-window swap ≤2; VE = V + Potion trong tier (chẩn đoán).

## Gate (ký trước)

- `opportunities ≥ 6` (pack V khác T), gain `≥ 1 ca` với `0 assertion mất` so với T,
  0 integrity/cap, bytes(V) ≤ bytes(T), tokens(V) ≤ 1.10×T, index-absent ≤ 20%.
- PASS → điều kiện Rust của PREREG-v3 được thoả trên split này → đủ điều kiện mở **shadow
  default-off** (claim: C# file-disjoint 2 batch + Rust symbol-disjoint).
- FAIL (0 gain với ≥6 cơ hội, hoặc mất assertion) → Rust vẫn NOT STABLE; shadow chỉ với claim C#,
  hoặc dừng.

## Ranh giới

Offline, không reindex, không engine patch, không commit; artifact trong
`~/.cache/zvec-grep/rag-potion-evidence-proposal-20261128/`; abort nếu disk <2 GiB hoặc corpus hash đổi.
