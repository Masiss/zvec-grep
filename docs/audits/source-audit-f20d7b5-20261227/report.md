# Independent source audit · zvec-grep

Phương pháp: `source-audit` skill v2.1.0.

## Verdict có phạm vi

Audit ghim tại commit `f20d7b5502716e0d659131e400902e2ac20090a7` tìm thấy **2 defect Low** được source xác nhận trong hai boundary edge case: phép nhân recall target từ `ContextOptions.limit` không bị chặn; freshness sidecar làm mất phân biệt giữa mtime `None` và `Some(0)`. Các probe Rust độc lập đã tái hiện chính xác các primitive. Chưa chạy binary/test harness của sản phẩm, nên không gắn nhãn `REPRODUCED` cho end-to-end behavior.

Đây là `map → drill các unit rủi ro cao → synthesize`, không phải Stage 3.1, qualification, performance gate hay tiếp tục campaign. Bản đồ bao phủ CLI, MCP, daemon, engine, storage, retrieval, model/host/native boundaries; phần drill không exhaust mọi branch của toàn source. Không đọc nội dung audit result của reviewer khác.

## Xác minh snapshot và cô lập

- Commit mục tiêu tồn tại trong object database: `f20d7b5502716e0d659131e400902e2ac20090a7`; tree `6d98df0bd98480aaf0ce5fa275553e4c4585a5de`; parent `421f7631935dfa1a12ef236eef0383cc77613eab`.
- Worktree user chỉ định ban đầu ở `76285e16e3610c23537c18d3f48100717c92b1a9`, sạch và ahead 9 commit. Ở lần kiểm tra cuối, HEAD đã là `4738ec77e6123aeda64a309232e6cd5d77f67af8`, status có thay đổi/untracked. Tôi không ghi vào worktree; không mở nội dung các file audit/research đang hiện trong status.
- Worktree `/home/masis/src/zvec-grep` cũng có status thay đổi ở lần kiểm tra cuối; trạng thái ban đầu của worktree này chưa được chụp. Không có thao tác ghi nào của audit nhắm vào hai worktree này.
- Snapshot được tạo bằng `git archive` tại `/tmp/source-audit-zvec-f20d7b5`. Danh sách 9,098 tracked path khớp với extraction sau khi loại ba file do semantic-index tool tạo trong `/tmp/.../.zvec-grep`.
- Probe/report nằm tại `/tmp/source-audit-zvec-f20d7b5-report`; không ghi source hoặc tài liệu vào repository.
- zvec semantic-index setup tự khởi chạy cho snapshot tạm rồi thất bại `ZG.ENGINE.STORAGE_FAILURE` ở native WAL append, trước khi trả kết quả search. Không retry và không dùng nội dung project-knowledge nào làm bằng chứng. Tool báo đang xử lý `docs/rag/pipeline/diagrams/rag-pipeline-and-stage-loss-20261130.browser-check.json`; tôi không mở nội dung file đó.
- Build hook review cho thấy Cargo mặc định có thể lấy native zvec và ONNX Runtime. Không tải mạng hoặc build native. `/tmp` còn 1.6 GiB tại lần kiểm tra trước khi cân nhắc build.

## Bản đồ execution thực tế

```text
CLI `zg` → plan/normalize → direct context hoặc daemon command
MCP request → schema + normalization + consent/cancellation → engine hoặc daemon provider
Rust embedder → public `ZvecGrep`

resident daemon → HTTP/MCP/protocol → workspace runtime/job scheduler/watcher
mọi indexed call → `zg-engine` workspace/config/auth → lock/read session/writer lease
→ FTS/vector recall → entity merge → RRF/rule ranking → limit/context selection
→ typed ContextResult → CLI/MCP formatting/status

index mutation → scan/diff → extraction/outline → optional embedding
→ bounded commit sink → native index/storage → flush/close
→ rebuild staging/publication OR incremental in-place manifest update
→ recovery / reader visibility / later convergent refresh
```

Owners được xác nhận trong source và canonical architecture: engine giữ semantics/config/auth/index/retrieval; CLI/MCP/protocol/daemon là adapters và job lifecycle; native zvec, host filesystem và model runtime là các boundary riêng. Direct lexical search dùng pipeline riêng, không cần index hoặc model.

## Findings

### F01 · Limit overflow

Chi tiết, vị trí, probe và đường anh em ở [F01](findings/F01-limit-overflow.md). Input CLI/API cỡ `3689348814741910324` panic debug; overflow-checks-off cho recall target `50`. Severity thấp vì điều kiện đòi limit cực lớn.

### F02 · Mtime option collision

Chi tiết, vị trí, probe và đường anh em ở [F02](findings/F02-mtime-presence-collision.md). Sidecar digest gộp `None` với `Some(0)` và dùng lossy display cho path; full snapshot comparison giữ hai identity đó riêng. Severity thấp vì precondition hẹp nhưng path có thể bypass refresh.

## Giả thuyết và counterexample

| ID | Câu hỏi | Kết quả hiện tại |
|---|---|---|
| H01 | Mutation fail có thể để native/index/manifest lệch rồi bị trả như success hoặc retry bỏ qua? | Chưa có counterexample tĩnh. Source chỉ publish manifest sau storage close; incremental có thể partial nhưng trả lỗi và next refresh có đường hội tụ. Không fault-injection nên chưa bác bỏ toàn bộ. |
| H02 | Active writer borrow có làm `Off`, `Background`, `Wait` dùng semantics ngầm khác nhau? | Blanket hypothesis bị bác bỏ trong engine scope: source và test source phân biệt rõ `Off/Background` borrow incremental writer, `Wait` không borrow; staged rebuild chỉ cho đọc generation đã publish. Chưa chạy các test đó và chưa chứng minh parity toàn transport. |
| H03 | Recall/filter/fusion/limit áp sai thứ tự hoặc mất evidence? | Chưa tìm thấy counterexample trong đường đã trace: filters dựng/pushdown trước recall; route evidence được hợp nhất; ranking chọn sau hydrate rank metadata. Chưa có differential probe trên corpus; giữ mở. |
| H04 | Workspace/config/auth/runtime identity có thể lệch giữa caller và consumer? | Các điểm đã đọc canonicalize root, validate manifest/source root, authorize destination theo root/model/endpoint và đưa credential fingerprint/endpoint/cache/device vào runtime key. Chưa có counterexample source-level trong lát cắt này; chưa thử end-to-end. |
| H05 | Watcher revision, queued/running job, cancellation và completion có thể làm freshness báo sai hoặc mất follow-up? | Source có revision watermark, proof cho job và giữ change revision mới hơn proof khi complete; không thấy counterexample trong lát cắt. Chưa chạy state-sequence tests nên giữ mở. |
| H06 | Same-size/same-mtime content edit có bị bỏ qua? | Hành vi được test source ghi rõ là fast skip theo snapshot contract; không gọi là defect trong audit này. Nếu product muốn byte-level freshness thì đây là lựa chọn contract cần đổi, không phải một regression mới. |

## Architecture synthesis

The cross-unit state table is in [synthesis.md](synthesis.md). It records owner, ordering, failure/retry semantics and probe status for the workspace/request compositions selected for this audit.


Hai finding có chung dạng boundary loss nhưng khác owner. F01 để public cardinality đi thẳng vào phép toán tuning mà không có validation/overflow-safe arithmetic; remediation nên nằm ở typed engine boundary hoặc hàm target có saturation và depth cap, không chỉ ở CLI parser. F02 nén `Option<u64>` thành một scalar không injective trong derived freshness state; remediation nên giữ presence bit trong canonical encoding và đối chiếu test với full snapshot oracle.

Mutation/recovery, writer/read admission và daemon job lifecycle có nhiều machinery nhưng source slices đã kiểm tra có ordering và ownership guard tương ứng. Chưa có bằng chứng để đề xuất rewrite hoặc thay đổi publication contract. Các lựa chọn thiết kế như metadata-based freshness cho same-size/same-mtime edits đang được test source cố ý giữ; muốn byte freshness phải cân nhắc cost và thay contract riêng.

## Test và probe evidence

- Không chạy `cargo test`, full suite, benchmark hoặc native qualification.
- Probe F01 chạy Rust std-only trong debug và overflow-checks-off configurations; output được ghi trong finding.
- Probe F02 chạy Rust std-only để xác nhận `None`/`Some(0)` canonicalize giống nhau.
- Đã đọc source của `concurrent_queries.rs`, `noop_fast_path.rs`, indexing/recovery tests và daemon freshness/job scheduler tests để hiểu intended oracle; đây không phải kết quả chạy.
- Không gọi historical benchmark/test logs là kết quả mới.

## Coverage và giới hạn

- **Đọc contract/architecture:** snapshot `AGENTS.md`, `crates/AGENTS.md`, `ARCHITECTURE.md`, cross-subsystem contracts, retrieval-context-rag và indexing-storage specs; xem authority map và README sections liên quan.
- **Drill source:** engine public API; workspace discovery/manifest/locks/read-session/writer; index service, staged build/recovery and incremental publication; scan/diff and commit-sink failure path; freshness sidecar; indexed query routes/recall/fusion/rank-load/filter; context result selection; CLI direct/server dispatch and refresh mapping; MCP input/normalization/handler; daemon search/freshness/job cancellation paths; selected host scanner, model authorization/runtime-key and build hooks.
- **Chưa drill hết:** every extraction frontend/language branch, all model/artifact providers, native C++ behavior and FFI failure boundaries, full protocol compatibility/error mapping, all daemon queue transitions, installer/package scripts, OS-specific behavior, storage crash points and full cross-subsystem pair matrix.
- **Chưa verify runtime:** full Cargo build/test bị giới hạn bởi native zvec và ORT artifacts cần xác minh; cached artifacts tìm thấy không được chọn làm bằng chứng vì không xác lập được provenance/build identity phù hợp với snapshot mà không đọc thêm historical campaign material. Không dùng network.
- **Index tool:** zvec index setup thất bại trước search; điều hướng source tiếp tục bằng exact `rg`/line reads. Không index/rebuild project worktree.
- **Historical context:** đọc `native/README.md` tối thiểu để kiểm tra hướng dẫn build; file có một đoạn trạng thái qualification cũ. Đoạn đó không được dùng trong finding hoặc verdict. Không mở audit result của reviewer khác.

## Handoff

- Report: `/tmp/source-audit-zvec-f20d7b5-report/report.md`
- Map: [`map.md`](map.md)
- Cross-unit state synthesis: [`synthesis.md`](synthesis.md)
- Ledger: [`ledger.md`](ledger.md)
- Findings: [`F01`](findings/F01-limit-overflow.md), [`F02`](findings/F02-mtime-presence-collision.md)
- Probe instructions/raw primitive outputs: [`probes/README.md`](probes/README.md)

Snapshot audit vẫn là tree của commit đã ghim. Trạng thái worktree cuối khác baseline ban đầu; các thay đổi đó được giữ nguyên và không được quy cho audit này. Kết quả là audit độc lập có phạm vi rõ, không phải kết luận toàn hệ thống đã an toàn hay đã qualification.
