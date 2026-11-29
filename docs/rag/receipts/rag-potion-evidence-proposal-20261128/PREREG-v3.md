# Prereg v3 — Kiểm chứng độ ổn định với câu hỏi operation-style (không token duy nhất)

Frozen: 2026-11-28, **trước** khi tạo/nhìn batch v3. Kế thừa `PREREG-v2.md`; cùng arm V/VE, cùng
gate chính. Đây là batch độc lập thứ hai (stability check).

## Vì sao có batch này

4 ca gain của v2 (VR12, VR22, VC04, VC10) đều thuộc style `file+rare-token`, trong đó token hiếm
được chọn **từ chính body đích** và chỉ xuất hiện một lần trong file. Như vậy thứ tự pool theo
`term_count` gần như chắc chắn chọn đúng body — kết quả có thể là tautology của thiết kế câu hỏi,
không phải lợi ích tổng quát. Batch v3 kiểm tra điều đó.

## Batch v3 (freeze trước khi chạy)

- Câu hỏi **operation-style**, không chứa token duy nhất của body, không chứa tên symbol đầy đủ:
  `In {stem}, how does the {op} operation handle its inputs and produce its result?`
  với `op` lấy từ tên symbol (split snake/camel, bỏ stopword).
- File/symbol **mới**, disjoint với v2.1, v3.1, v4.1, v5, roadmap dev+confirm, **và v2** (batch trước).
- Body range **120–1024 B** (nới so với v2 200–900 vì corpus Rust gần cạn), mỗi ca 4 assertion
  literal duy nhất, vẫn yêu cầu assertion nằm trong byte-slice body.
- Số ca theo khả dụng thực tế: Rust lấy **tối đa 8** (toàn bộ symbol còn lại), C# lấy **24**.
  Tổng dự kiến 32 ca. Nếu Rust < 4 ca, ghi rõ Rust **INCONCLUSIVE**.
- Không dùng output TES để chọn ca; hash batch + câu hỏi ghi trong `FREEZE-v3.json`.

## Arm (không đổi)

**T** = TES baseline. **V** = pool evidence-ordered ≤24 + swap cross-window ≤2 (đúng PREREG-v2).
**VE** = V + Potion cosine trong cùng tier (chẩn đoán, không dùng để mở đường Potion).

## Gate chính (giống v2, áp cho v3)

`opportunities ≥ 8` (32 ca), gain ≥ 3 ca tổng + gain ở cả hai ngôn ngữ, 0 assertion mất so với T,
0 integrity/cap, bytes(V) ≤ bytes(T), tokens(V) ≤ 1.10×T, index-absent ≤ 20%.

## Tiêu chí "ổn định" (ký trước, dùng để quyết định có đi shadow)

- **STABLE** khi: C# đạt `gained_cases ≥ 2` và `gained_assertions ≥ 6`, 0 assertion mất, 0 integrity,
  bytes/tokens ≤ T, và `opportunities ≥ 8`.
- Rust: nếu `≥ 6` ca có cơ hội thì cần `gained_cases ≥ 1`; nếu ít hơn thì ghi **INCONCLUSIVE (Rust)**
  và không dùng để kết luận.
- Nếu C# không đạt ngưỡng trên → **NOT STABLE**; dừng trước shadow, báo cáo lại.

## Ranh giới

Như v2: offline, artifact trong `~/.cache/zvec-grep/rag-potion-evidence-proposal-20261128/`,
không engine patch/reindex/commit, không đổi default, abort nếu disk <2 GiB hoặc corpus hash đổi.
