# Prereg v2 — Evidence-ordered pool + cross-window swap (batch mới)

Frozen: 2026-11-28, **trước** khi tạo và nhìn batch v2 (`benchmark-v2.json`).
Kế thừa: `PREREG.md` (v1), `REPORT.md` §8 (errata + exploratory trên batch đã thấy).

## Câu hỏi

Trên cùng corpus/index và cùng pool trace, nếu **xếp pool theo bằng chứng query** (thay vì rank
window) và cho phép **hoán đổi cross-window** (bỏ một item A yếu, thêm body symbol từ window
ngoài pack), pack có thêm câu trả lời đúng có dẫn chứng so với TES không, mà không mất gì?

## Arm (frozen, offline, không engine patch)

**T** = TES baseline (binary `6572433457…`, corpus/index v3.1, cùng env như roadmap runner).

**V (structure-only, primary)**

1. Pool: body symbol (Rust `function_item`; C# `method_declaration`/`constructor_declaration`/
   `local_function_statement`) nằm trong **bất kỳ** trace window, `120 ≤ bytes ≤ 1024`,
   không trùng range với item T; dedupe `(path,a,b)`; sắp `(-term_count, -cue, window.rank, path, a)`;
   giữ **≤24**.
2. Shortlist: top **8** theo cùng khoá.
3. Swap: tối đa **2**; mỗi lần thêm body từ shortlist, **bỏ** item T có `(term_count asc, bytes desc,
   path asc, a asc)` **không chứa** body đó; giữ caps 64 item / 24 576 B; vi phạm → bỏ swap đó.
4. Không có swap hợp lệ → pack = T (`NO_OPPORTUNITY`).

**VE (diagnostic)** = V, nhưng trong **cùng tier** `(term_count, cue)` thứ tự dùng cosine Potion
desc thay cho `(window.rank, path, a)`; cosine không tham gia chọn/bỏ. Vector offline mean-pool
(L2), cùng model `local/potion-code-16m-v2` rev `e9d2a44c…`. Chỉ để kiểm Potion có thêm gì không;
**không** dùng để mở đường Potion nếu V pass mà VE không hơn.

## Batch v2 (freeze trước khi chạy)

- 48 ca: 24 Rust + 24 C#, mỗi ca 1 symbol AST, body 200–900 B, 4 assertion literal duy nhất.
- File disjoint với v2.1, v3.1, v4.1, v5, roadmap dev + confirmation.
- Hai style xen kẽ theo thứ tự `sha256(path::symbol)`: `symbol+file` (TES dễ) và
  `file+rare-token` (kỳ vọng tạo cơ hội).
- Không dùng output TES để chọn ca. Hash batch + danh sách câu ghi trong `FREEZE-v2.json`.

## Đo

- Scorer đóng băng `run_quality.py::score`; tokens bằng `count_tokens_full` (tokenizer của
  benchmark C#), bytes = delivered union.
- Phân loại mỗi assertion thiếu: `index-absent` / `not-recalled` / `out-of-pack` / `pack-only`
  (dựa trên trace + gold; chỉ chẩn đoán).
- `opportunity` = ca có pack V khác T (thay đổi cấu trúc), tính trước khi join gold.

## Gate (ký trước)

PASS khi **tất cả**:

1. `opportunities ≥ 10` trên 48 ca (nếu < 10 → `INCONCLUSIVE`);
2. V thêm ≥ **3 ca** có assertion đúng mới so với T, và có gain ở **cả Rust và C#**;
3. **0** assertion bị mất so với T trên toàn batch;
4. 0 integrity/cap error; delivered bytes(V) ≤ bytes(T) tổng; tokens(V) ≤ 1.10 × tokens(T);
5. Batch hợp lệ: số ca `index-absent` ≤ 20% (nếu > 20% → `INVALID BATCH` / `INCONCLUSIVE`).

Kết quả: PASS → `GO TO SHADOW` (structure-only, đóng đường Potion nếu VE không hơn V).
FAIL vì (2)/(3) → `NO-GO`, không tune. Không đổi pool/priority/swap sau khi thấy kết quả.

## Ranh giới

Artifact root `~/.cache/zvec-grep/rag-potion-evidence-proposal-20261128/`. Không commit, không
reindex, không đổi default/model, không deploy. Abort nếu disk <2 GiB hoặc corpus hash đổi.
