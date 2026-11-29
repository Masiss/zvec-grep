# Prereg shadow — engine default-off `ZVEC_RAG_EVIDENCE_SWAP` (quality only)

Frozen: 2026-11-28, trước khi chạy binary shadow trên batch đã freeze.
Phạm vi: **quality shadow**, chưa phải port; không latency/allocation claim.

## Code

- `rust/crates/zg-engine/src/pipelines/indexed_search/context.rs`:
  `fragment_budget_select` giữ thêm candidate pool **chỉ khi** `ZVEC_RAG_EVIDENCE_SWAP=1`,
  rồi `evidence_swap_select` cho tối đa **2** candidate có query-evidence tốt hơn thay item yếu nhất.
  Caps 64 item / 24 576 B giữ nguyên; flag off = không đổi hành vi (không clone pool).
- Không đổi API, schema, `EvidencePack`, index, model, default.

## Đo (trên batch đã freeze, không tune)

- Batch: v3 (`8ac311c4…`, 32 ca) và v4 (`7e655f3a…`, 24 ca Rust symbol-disjoint).
- Binary shadow: build `-p zg --release` từ worktree `088fa23` + patch.
- Arm T' = binary mới, flag off; V' = binary mới, `ZVEC_RAG_EVIDENCE_SWAP=1`.
- Scorer đóng băng `run_quality.py::score`; cùng env/index/model cache như TES runner.

## Gate (ký trước)

1. **Parity flag-off:** pack T' giống TES đã freeze trên ≥ 95% ca của mỗi batch (so range set).
2. **Không mất:** 0 assertion bị mất ở V' so với T' trên cả hai batch.
3. **Có gain:** V' thêm ≥ 2 ca có assertion mới trên v3 (C#) và ≥ 1 ca trên v4 (Rust).
4. 0 integrity/cap error ở V'; 0 crash/rc≠0.
5. Không tăng delivered bytes trung bình quá T'.

Fail bất kỳ mục nào → shadow chưa đủ; báo cáo, không tune, không port.

## Không làm

Không đo latency/allocation engine (cần prereg riêng + instrument), không commit/merge/push,
không đổi default, không reindex.
