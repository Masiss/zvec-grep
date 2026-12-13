//! Lifecycle and observability receipts emitted by resident runtimes.

use std::path::Path;

use zg_engine::api::context::ContextOptions;

pub(super) fn lifecycle_profiler() -> Option<zg_engine::profiling::Profiler> {
    zg_engine::profiling::Profiler::from_env("daemon_lifecycle", serde_json::json!({}))
}

pub(super) fn record_lifecycle_receipt(stage: &'static str) {
    // A stage marker, not a span: there is no duration to measure inside this
    // helper, and a span dropped here would report ~0 as if it were a
    // measurement. Counters carry the event honestly.
    if let Some(profiler) = lifecycle_profiler() {
        profiler.counter(stage, 1);
    }
}

pub(super) fn record_observability(event: &str, fields: serde_json::Value) {
    if zg_observability::enabled() {
        zg_observability::emit("runtime", event, fields);
    }
}

pub(super) fn record_watcher_batch(root: &Path, changes: usize, job_id: uuid::Uuid, rescan: bool) {
    record_lifecycle_receipt("watcher.batch");
    record_observability(
        "runtime.watcher_batch",
        serde_json::json!({
            "root_id": zg_observability::source_identity(root),
            "changes": changes,
            "rescan": rescan,
            "job_id": job_id.to_string(),
        }),
    );
}

pub(super) fn record_refresh_admission(request: &ContextOptions, waited_ms: u128, outcome: &str) {
    record_observability(
        "runtime.refresh_admission",
        serde_json::json!({
            "root_id": request.root.as_deref().map(zg_observability::source_identity),
            "refresh": request.refresh,
            "auto_update": request.auto_update,
            "waited_ms": waited_ms,
            "outcome": outcome,
        }),
    );
}
