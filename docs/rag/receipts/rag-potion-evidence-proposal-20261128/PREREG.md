# Prereg — Potion đề xuất đoạn dẫn chứng ngắn (body-only pilot, offline)

Frozen at: 2026-11-28T11:0x+07:00 (before any S/E measurement)
Plan: `rust/docs/rag-potion-evidence-proposal-plan-20261128.md`
Status: pilot offline, không engine patch, không reindex, không đổi default, không commit.

## Base và provenance

- Base commit: `088fa233737447502c50ed72fe2f90cfffbc30a1`
- Worktree: `/home/masis/src/zvec-grep-rust-rag-potion-20261128`
- Branch: `work/rag-potion-evidence-proposal-20261128` (tạo hôm nay từ base trên, do owner cho phép thêm worktree)
- Không dùng worktree `zvec-grep-rust-rag-20261126` (branch khác đang điều tra bottleneck).
- Dữ liệu dùng lại từ roadmap agent (đã freeze trước khi tôi nhận việc):
  - dev batch `~/.cache/zvec-grep/rag-roadmap-20261128/benchmark-dev.json`
    SHA `901e3efecb205059f61859db662b4e2bdacf58dd581fc2318f9d3a4c61555549`
  - confirmation batch `.../benchmark-confirmation.json`
    SHA `572e4f8abb61bcbf636d17ec161832049686b1fcde50d3a7226c10e1ee21b9cc`
  - TES traces/packs: `.../run-dev/<case>/TES.{json,trace.jsonl}`, `.../run-confirm/<case>/...`
  - TES binary `6572433457…` (bundle-tes-clean), không rebuild.
- Corpus (cố định bởi benchmark): rust `~/.cache/zvec-grep/h3r10-index-fix-20261127/corpus-v2`,
  csharp `~/.cache/zvec-grep/rag-phase5-heldout-eval-20261127/work/csharp-corpus`.
  Đã kiểm 24/24 `source_sha256` của rust confirmation khớp corpus.
- Model: `local/potion-code-16m-v2`, revision `e9d2a44ca6a05ac6685f3b23709ea57eb7352d5b`,
  Model2Vec static token table `[63457, 256]` F16, `dimension=256`, `max_input_tokens=1024`,
  `query_prefix=None`, `document_prefix=None`, cosine, `normalize=true`.
- Scorer: `~/.cache/zvec-grep/h3r10-index-fix-20261127/run_quality.py::score` (dùng nguyên hàm,
  không sửa), tokenizer `csharp-sql-benchmark-v2/bin/{count_tokens_full,tokenizer.json}`.
- Roadmap artifact KHÔNG dùng làm S: `ARM-RULES.md` B/C/D abstain 96/96 (`EXECUTION-REPORT.md`),
  nên không phải đối chứng cấu trúc "chạy được" theo plan §2. Benchmark + trace của roadmap vẫn hợp lệ.

## Disclosure

Trước khi freeze này, tôi đã đọc gold spans/assertions của 3 ca confirmation (QR02/QR03/QR05) và
coverage A của cả 48 ca rust (để chẩn đoán vì sao rust confirm chỉ 1/24 sufficient). Không tham số
selector nào dưới đây được suy ra từ gold: toàn bộ stopword/cue/term-split tái dùng nguyên
`ARM-RULES.md` (roadmap), phần còn lại là quy tắc cấu trúc thuần.

## Câu hỏi

Với cùng pool và cùng đoạn nguồn có biên cấu trúc, Potion chọn trong shortlist cấu trúc có tạo thêm
câu trả lời đúng có dẫn chứng so với chỉ cấu trúc, và đủ nhẹ không?

## Arm (frozen)

**T = TES** — pack `TES.json` đã lưu, không I/O thêm.

**S = structure-only (body-AST)**

1. Pool eligible (không dùng gold):
   - windows = mọi `context_group_items` trong `TES.trace.jsonl` ∪ items của T.
   - body = range của node AST: Rust `function_item`; C# `method_declaration`,
     `constructor_declaration`, `local_function_statement`.
   - điều kiện: tồn tại window sao cho `window.a <= body.a` và `body.b <= window.b`;
     `120 <= body.b-body.a <= 1024` byte; không trùng range với item T.
   - dedupe `(path,a,b)`; sắp theo `(window.rank asc, path asc, a asc)`; giữ **≤24**.
2. Ưu tiên cấu trúc (không suy luận "nhu cầu" bằng gold):
   - `qterms`: token chữ/số của câu hỏi, lowercase, len≥3, bỏ `STOP∪GENERIC` của ARM-RULES,
     thêm split snake_case/camelCase.
   - `term_count` = số qterm phân biệt xuất hiện trong body text.
   - `cue` = body khớp CUE regex của ARM-RULES.
   - `tier = (term_count, cue)`; `key = (term_count desc, cue desc, window.rank asc, path asc, a asc)`.
   - shortlist = top **8** theo `key`.
3. Swap (tối đa **2**, chỉ "siết" trong pool):
   - chỉ thêm body nằm **trong** range của một item T; nếu không có item chứa → bỏ qua.
   - item bị bỏ = item T chứa body, chọn theo `(term_count asc, bytes desc, path asc, a asc)`;
     bắt buộc `body_bytes < dropped_bytes`.
   - pack cuối: `T − drops + adds`, giữ caps 64 item / 24 576 B delivered union.
     Vượt cap hoặc vi phạm ingest → abstain (pack = T) và ghi lý do.
   - Không có body eligible → S = T, ghi `NO_OPPORTUNITY`.

**E = structure + Potion proposals** — cùng pool, cùng `tier`, cùng swap policy, cùng caps.
Chỉ khác: **trong cùng tier**, thứ tự dùng cosine(query, body) desc thay cho
`(window.rank, path, a)`; |Δcos| < 1e-9 → rơi về khoá cấu trúc. Cosine không tham gia chọn/bỏ,
không đổi composition của tier.

Vector: mean-pool bảng token tĩnh rồi L2-normalize, cho cả query và body (cùng một đường vì
`query_prefix`/`document_prefix` = None). Đây là **offline-only**; muốn claim "reuse" phải có fixture
parity với vector do query route của engine tạo — ngoài scope pilot này.

## Đo và cơ hội marginal

- Mỗi ca: `marginal_opportunity` = shortlist có ≥1 body eligible nằm trong item T với bytes nhỏ hơn,
  và sau ≤2 swap pack khác T.
- `E surface` = sau khi chọn body đầu theo `key`, có ≥2 shortlist body **cùng tier** với nó
  (cosine mới có thể đổi thứ tự).
- Score bằng scorer đóng băng; đồng thời kiểm thủ công: sha/bounds/content/caps (scorer đã làm),
  và mọi assertion chỉ tính khi nằm trong union pack.
- Báo: per case `hits/assertions`, `precision`, `delivered bytes`, `items`, integrity, và
  `added/dropped` ranges.

## Gate (ký trước, chạy trên confirmation)

- `OPPORTUNITY`: ≥10 ca marginal trên confirmation; nếu <10 → `INCONCLUSIVE`.
- `E > S`: E thêm ≥3 ca có assertion đúng mới so với S, có gain ở **cả** Rust và C#;
  không mất assertion nào so với S **và** so với T; zero integrity/cap error;
  tokens(E) ≤ 1.10 × tokens(S); delivered bytes(E) ≤ delivered bytes(S).
- Đủ cơ hội nhưng không thêm câu đúng hoặc regress → `NO-GO`. Không tune sau khi xem confirmation.
- Dev batch: smoke/regression (không dùng để chốt gate, không tune tham số).

## Ranh giới

Artifact root: `~/.cache/zvec-grep/rag-potion-evidence-proposal-20261128/`.
Không engine patch, không index write/rebuild, không persist metadata, không đổi FTS/vector,
không commit/merge/push/deploy. Abort nếu disk <2 GiB hoặc corpus/benchmark đổi hash.
Model/cache chỉ dùng bản đã có; 1 worker; không gọi model server.
