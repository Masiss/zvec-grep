# Phase 7 inventory — zg-engine statics, test hooks, env modes (2026-12-13)

> **Trạng thái (2026-12-13 cuối ngày):** phần triển khai Phase 7 đã land — tiêm test hooks vào engine, xoá các statics/test-lock thừa và các seam `for_test` theo đúng inventory này; các target còn giữ nguyên có lý do được ghi trong thân tài liệu. Xem mục closure trong `refactor-audit-plan-20261209.md` §9.

Baseline: `d282ceb4` (wave-1 refactor lanes). Produced by the Phase 7 CLI-slice
audit; the two implementable CLI items were already landed (`ServerShape`
descriptor table in `zg-cli/src/install.rs` from `25fa8762`; `zg/src/exec/`
split from `622bf2b5`), so this inventory is the remaining Phase 7 engine work:
replace test-only statics/hooks with injected values, then delete the seams.

Line numbers are at the baseline above and will drift; re-grep by name.

No `static mut`, `LazyLock`, or `lazy_static` anywhere in `zg-engine/src`.

**Test-only statics (all `#[cfg(test)]`) — removal sketch: replace with injected `StoreHooks`/`MaintenancePolicy` value on the store struct:**
- `storage/store/mod.rs:16` `STATE_LOCK_WAIT_TELEMETRY` (thread_local) → hooks struct field
- `storage/store/mod.rs:21` `DIRTY_OPTIMIZE_TEST_HOOK` (thread_local) → injected optimize hook callback
- `storage/store/mod.rs:24` `DIRTY_OPTIMIZE_TEST_ACTIVE` → hook-owned cell returned to test
- `storage/store/mod.rs:27/30/33` `FINALIZE_TEST_PAUSE_AFTER_SNAPSHOT` / `_SNAPSHOT_REACHED` / `_SNAPSHOT_RELEASE` → injected finalize gate (channel/barrier) instead of 3 atomics
- `storage/store/mod.rs:1828` `SEGMENT_CAP_TEST_OVERRIDE` → `MaintenanceConfig.segment_max_docs` constructor arg (already persisted via `ZG_SEGMENT_MAX_DOCS`)
- `storage/store/mod.rs:1845/1849` `MAINTENANCE_LEASE_TEST_FORCE` / `_TEST_BUSY` → inject lease mode into `MaintenanceLease::try_acquire(mode)`
- `storage/fragments/mod.rs:18` `OPTIMIZE_TEST_HOOK` (thread_local) → same injected hook as store
- `storage/fragments/mod.rs:22` `OPTIMIZE_TEST_ACTIVE` → hook-owned cell

**`*_for_test` / test-hook fns (all `#[cfg(test)]`) — sketch: delete once hooks injected; test-only accessors on `Storage` (`opened_collections/wrote_anything/scalar_handles`) become returns from a test-only snapshot struct:**
- `store/mod.rs:39` `set_dirty_optimize_test_hook`, `:44` `dirty_optimize_active_for_test`, `:49` `set_dirty_optimize_test_failure`, `:59` `pause_finalize_after_snapshot_for_test`, `:67` `finalize_snapshot_reached_for_test`, `:72` `release_finalize_snapshot_for_test`, `:77` `record_state_lock_wait_for_test`, `:89` `take_state_lock_wait_for_test`, `:512` `opened_collections_for_test`, `:518` `wrote_anything_for_test`, `:524` `take_state_lock_wait_telemetry_for_test`, `:531` `scalar_handles_for_test`, `:1832` `set_segment_cap_for_test`, `:1853` `set_maintenance_lease_test_force`, `:1858` `set_maintenance_lease_test_busy`
- `fragments/mod.rs:25` `set_optimize_test_hook`
- Production-side hook consumption: `store/mod.rs:1425`, `fragments/mod.rs:647`, `:1713/:1734` (segment-cap override), `:1863-1885` (lease test branches)

**Test locks (test modules only) — sketch: keep until injected hooks make parallel-safe; then delete:**
- `storage/store/tests.rs:66` `M3_TEST_LOCK`, `storage/read_session/tests.rs:31` `WAL_RECOVERY_TEST_LOCK`

**Env-var modes:**
- `store/mod.rs:1868` `ZVEC_GREP_MAINTENANCE_LEASE` (`on`/`off` + test bypass at 1863-1885) → policy field, env read once at composition root
- `domain/workspace.rs:52` `ZG_SEGMENT_MAX_DOCS` (production creation-time override) → keep as documented creation input, or move read to composition root

**Production statics (not test seams; sketch: fold into owning runtime struct where a single owner exists, otherwise keep with justification):**
- `storage/zvec.rs:17` `INITIALIZED`, `models/backends/transformers/native_runtime.rs:13` `RUNTIME` + `:14` `ENVIRONMENT` — native one-time init; keep or move into a `NativeRuntime` struct owned by `Engine`
- `models/backends/llama_cpp/model.rs:47` `LLAMA_BACKEND`, `:52` `LLAMA_BACKEND_ACCESS` (Mutex) — backend singleton; move into backend struct
- `models/runtime/compute.rs:25` fn-local `SHARED` OnceLock — move to runtime manager field
- `pipelines/indexing/resource_profile.rs:19/20/21` `PROFILE_FILE`/`PROFILE_START`/`OPERATION_SEQUENCE`; `profiling.rs:200` `NEXT_OPERATION_ID` — profiler struct fields injected into pipeline
- `storage/read_session.rs:23` `CACHES`, `storage/store/mod.rs:130` `STORES`, `:1841` `MAINTENANCE_PROCESS_LEASE` — registries; inject registry handle into `Storage`/`Engine` construction
- `extraction/code.rs:25-30` `PARSER_POOL` thread_local — legitimate per-thread pool; keep

## Notes

- The install-descriptor verdict uses the strict reading of "identical"
  (whole-agent pattern including extras and preflight ordering). Under a
  core-op-only reading, Cursor+Qwen+Qoder-IDE would justify a narrow table;
  that is an owner decision, not yet taken.
- Phase 7's raw-mode TUI move (`cli/render/interactive.rs`) was outside the
  CLI-slice scope and remains open.

## Production statics — decisions (2026-12-13)

Reviewed one by one against current code; none is folded, each stays for the
stated reason (folding would move the global, not remove it, while churning
construction signatures across daemon/cli/tests):

- `storage/zvec.rs` `INITIALIZED` — native library one-time init is
  process-global by API design; there is exactly one native runtime per
  process. Keep.
- `models/backends/transformers/native_runtime.rs` `RUNTIME`/`ENVIRONMENT` —
  ONNX Runtime's `Environment` is a process singleton in the upstream API;
  a second create is neither allowed nor meaningful. Keep.
- `models/backends/llama_cpp/model.rs` `LLAMA_BACKEND`/`LLAMA_BACKEND_ACCESS` —
  llama.cpp backend init is process-global in the C library; multiple engine
  instances must share the one initialized backend. Keep.
- `models/runtime/compute.rs` `SHARED` — the process-wide compute thread pool
  is intentionally shared across backends/runs (sized to cores, not to
  requests). Keep.
- `pipelines/indexing/resource_profile.rs` profiler statics + `profiling.rs`
  `NEXT_OPERATION_ID` — opt-in diagnostic sink (env-gated JSONL). Threading a
  profiler object through every snapshot/checkpoint call site (pipeline,
  commit sink, service) is wide churn for a diagnostics-only feature with no
  correctness or isolation requirement today. Keep; revisit only if a second
  concurrent profiler consumer appears.
- `storage/read_session.rs` `CACHES`, `storage/store/mod.rs` `STORES` —
  in-process registries (weak cache registry / open-store dedup by path)
  shared across engine handles in long-lived hosts (daemon). Injecting a
  registry handle through Engine/Storage construction is a wide signature
  change whose only gain is test isolation that current tests do not need
  (registries are keyed by path and hold only `Weak` refs). Keep.
- `storage/store/mod.rs` `MAINTENANCE_PROCESS_LEASE` — the guard token for
  the machine-wide maintenance file lease; process-global by definition.
  Keep.
- `extraction/code.rs` `PARSER_POOL` thread_local — legitimate per-thread
  parser cache. Keep (already justified).
