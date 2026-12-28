use std::time::Duration;
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
};

use async_trait::async_trait;
use sha2::{Digest, Sha256};
use tempfile::tempdir;
use tokio::sync::mpsc;
use zg_engine::{
    EngineError,
    api::index::{
        IndexOptions, IndexResult,
        options::{Device, EmbeddingModelSpec, ScanRulesUpdate, WorkspaceChange as IndexChange},
    },
    api::info::InfoOptions,
    api::retrieval::{
        RetrievalAction, RetrievalReference, RetrievalRefreshDisposition, RetrievalRequest,
        RetrievalVerificationStatus,
    },
};
use zg_host_native::{
    HostError, TaskControl, WatchRequest, WorkspaceChange, WorkspaceChangeBatch,
    WorkspaceWatchSessionPort, WorkspaceWatcherFactoryPort,
};

use crate::job_scheduler::{IndexExecutor, SchedulerConfig};

use super::WorkspaceRuntimeManager;

#[test]
fn watch_template_does_not_replay_model_configuration_or_transient_scan_and_consent() {
    use zg_engine::api::index::options::{Device, EmbeddingModelSpec};

    let template = super::index_template(&IndexOptions {
        api_key: Some("one-operation-key".into()),
        endpoint: Some("https://example.test/embeddings".into()),
        device: Some(Device::Cpu),
        model_cache: Some("saved-cache".into()),
        runtime_api_key: Some("temporary-key".into()),
        runtime_device: Some(Device::Auto),
        runtime_model_cache: Some("temporary-cache".into()),
        allow_remote: true,
        rebuild: true,
        reset_paths: true,
        scan: ScanRulesUpdate {
            max_depth: Some(Some(2)),
            ..ScanRulesUpdate::default()
        },
        changes: vec![IndexChange::Rescan],
        embedding: Some(EmbeddingModelSpec {
            reference: "local/potion-code-16m-v2".into(),
            revision: None,
            cache_dir: Some("local-model-cache".into()),
            endpoint: None,
            device: Device::Cpu,
        }),
        ..IndexOptions::default()
    });
    assert!(template.runtime_api_key.is_none());
    assert!(template.runtime_device.is_none());
    assert!(template.runtime_model_cache.is_none());
    assert!(!template.allow_remote);
    assert!(!template.rebuild);
    assert!(!template.reset_paths);
    assert_eq!(template.scan, ScanRulesUpdate::default());
    assert!(template.changes.is_empty());
    assert!(template.model_cache.is_none());
    assert!(template.api_key.is_none());
    assert!(template.endpoint.is_none());
    assert!(template.embedding.is_none());
    assert!(template.device.is_none());
}

#[derive(Default)]
struct RecordingExecutor {
    calls: Mutex<Vec<IndexOptions>>,
    maintains: Mutex<Vec<std::path::PathBuf>>,
    drops: AtomicUsize,
    fail: AtomicBool,
}

struct FailingExecutor;

#[async_trait]
impl IndexExecutor for FailingExecutor {
    async fn index(&self, _options: IndexOptions) -> Result<IndexResult, EngineError> {
        Err(EngineError::internal("fixture index failed"))
    }
}

#[async_trait]
impl IndexExecutor for RecordingExecutor {
    async fn index(&self, options: IndexOptions) -> Result<IndexResult, EngineError> {
        self.calls
            .lock()
            .expect("calls should be writable")
            .push(options);
        if self.fail.load(Ordering::Acquire) {
            return Err(EngineError::internal("fixture index failed"));
        }
        Ok(IndexResult::default())
    }

    async fn drop_index(&self, _options: InfoOptions) -> Result<bool, EngineError> {
        self.drops.fetch_add(1, Ordering::AcqRel);
        Ok(true)
    }

    async fn maintain(&self, root: PathBuf) -> Result<(), EngineError> {
        self.maintains
            .lock()
            .expect("maintains should be writable")
            .push(root);
        Ok(())
    }
}

struct ManualWatcherFactory {
    receiver: Arc<tokio::sync::Mutex<mpsc::Receiver<WorkspaceChangeBatch>>>,
    watches: Mutex<Vec<WatchRequest>>,
    closes: Arc<AtomicUsize>,
}

struct ManualWatchSession {
    receiver: Arc<tokio::sync::Mutex<mpsc::Receiver<WorkspaceChangeBatch>>>,
    closes: Arc<AtomicUsize>,
}

#[async_trait]
impl WorkspaceWatcherFactoryPort for ManualWatcherFactory {
    async fn watch(
        &self,
        request: &WatchRequest,
        _control: &TaskControl,
    ) -> Result<Arc<dyn WorkspaceWatchSessionPort>, HostError> {
        self.watches
            .lock()
            .expect("watches should be writable")
            .push(request.clone());
        Ok(Arc::new(ManualWatchSession {
            receiver: Arc::clone(&self.receiver),
            closes: Arc::clone(&self.closes),
        }))
    }
}

#[async_trait]
impl WorkspaceWatchSessionPort for ManualWatchSession {
    async fn next_changes(&self, control: &TaskControl) -> Result<WorkspaceChangeBatch, HostError> {
        let mut receiver = self.receiver.lock().await;
        tokio::select! {
            () = control.cancellation.cancelled() => Err(HostError::cancelled(
                "workspace watcher operation was cancelled",
            )),
            batch = receiver.recv() => batch.ok_or_else(|| HostError::resource_closed(
                "workspace watcher change stream has been closed",
            )),
        }
    }

    async fn close(&self) -> Result<(), HostError> {
        self.closes.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }
}

struct BusyWatcherFactory {
    inner: ManualWatcherFactory,
    busy: AtomicBool,
    blocked: tokio::sync::Notify,
}

#[async_trait]
impl WorkspaceWatcherFactoryPort for BusyWatcherFactory {
    async fn watch(
        &self,
        request: &WatchRequest,
        control: &TaskControl,
    ) -> Result<Arc<dyn WorkspaceWatchSessionPort>, HostError> {
        if self.busy.load(Ordering::Acquire) {
            self.blocked.notify_one();
            return Err(HostError::storage_failure(
                "engine-file-selection",
                "workspace is locked by successor",
            ));
        }
        self.inner.watch(request, control).await
    }
}

struct GatedExecutor {
    started: mpsc::UnboundedSender<IndexOptions>,
    release: tokio::sync::Semaphore,
}

#[async_trait]
impl IndexExecutor for GatedExecutor {
    async fn index(&self, options: IndexOptions) -> Result<IndexResult, EngineError> {
        self.started.send(options).expect("job should be observed");
        self.release
            .acquire()
            .await
            .expect("gate should stay open")
            .forget();
        Ok(IndexResult::default())
    }
}

fn inspected_info() -> zg_engine::api::info::InfoResult {
    use zg_engine::api::info::result::{
        IndexCompatibility, IndexStats, InfoSource, WorkspaceIndexPolicy,
    };
    zg_engine::api::info::InfoResult {
        root: "/workspace".into(),
        indexed: true,
        compatibility: IndexCompatibility::Compatible { version: 2 },
        index_policy: WorkspaceIndexPolicy::Enabled,
        home: "/workspace/.zvec-grep".into(),
        index_path: "/workspace/.zvec-grep/index".into(),
        source: InfoSource::Index,
        workspace_index: None,
        status: Some(IndexStats::default()),
        storage_error: None,
        suggestion: None,
    }
}

#[test]
fn invalidating_status_keeps_only_the_completion_baseline() {
    let mut cached = super::CachedIndexStatus::default();
    let mut info = inspected_info();
    let stats = info.status.as_mut().expect("index status");
    stats.files_scanned = 1001;
    stats.files_unchanged = 1000;
    let epoch = cached.invalidate();
    assert!(cached.record(epoch, &info, None));
    cached.invalidate();
    assert!(cached.snapshot.is_none());
    let stats = cached
        .completion_baseline
        .as_ref()
        .and_then(|baseline| baseline.stats.as_ref())
        .expect("completion baseline");
    assert_eq!((stats.files_unchanged, stats.files_scanned), (1000, 1001));
}

#[test]
fn invalidation_rejects_a_scan_that_started_before_a_change() {
    use zg_engine::api::info::result::IndexStatus;
    let mut cache = super::CachedIndexStatus::default();
    assert!(cache.snapshot.is_none());
    let scan = cache.invalidate();
    cache.invalidate(); // A watcher notification or write arrives while scanning.
    assert!(!cache.record(scan, &inspected_info(), None));
    assert!(cache.snapshot.is_none());
    let new_scan = cache.invalidate();
    assert!(cache.record(new_scan, &inspected_info(), None));
    let snapshot = cache.snapshot.as_ref().expect("fresh inspection");
    assert_eq!(snapshot.status, IndexStatus::Ready);
    assert!(snapshot.checked_epoch_ms > 0);
    assert!(snapshot.stats.is_some());
    cache.invalidate();
    assert!(cache.snapshot.is_none());
}

/// The forced TMPDIR may sit inside an indexed worktree; use a system temp
/// base outside any workspace ancestor so status discovery sees no index.
fn outside_tempdir() -> tempfile::TempDir {
    #[cfg(unix)]
    let base = std::env::var_os("ZG_TEST_OUTSIDE_TMPDIR").map_or_else(
        || std::path::PathBuf::from("/tmp"),
        std::path::PathBuf::from,
    );
    #[cfg(not(unix))]
    let base = std::env::temp_dir();
    tempfile::Builder::new()
        .prefix("zg-daemon-fixture-")
        .tempdir_in(base)
        .expect("workspace outside indexed ancestors")
}

#[tokio::test]
async fn inspection_populates_runtime_memory_and_drop_removes_it() {
    use zg_engine::api::info::result::IndexStatus;
    use zg_transport_mcp::IndexOperationProvider;
    let workspace = outside_tempdir();
    let root = workspace.path().canonicalize().expect("root");
    let engine = zg_engine::ZvecGrep::new();
    let manager = WorkspaceRuntimeManager::native(Arc::new(zg_engine::ZvecGrep::new()));
    let options = InfoOptions {
        root: Some(root.clone()),
        include_status: true,
    };
    assert!(IndexOperationProvider::runtime_snapshot(&manager, &root).is_none());
    let reply = manager
        .info(&engine, options.clone())
        .await
        .expect("inspection");
    assert_eq!(reply.index_status(), IndexStatus::Uninitialized);
    let snapshot = IndexOperationProvider::runtime_snapshot(&manager, &root).expect("runtime");
    assert_eq!(
        snapshot.index_status.expect("inspection").status,
        IndexStatus::Uninitialized
    );
    assert!(!snapshot.watcher_active);
    assert!(
        !root.join(".zvec-grep").exists(),
        "inspection must not create storage"
    );
    manager.drop_index(options).await.expect("drop");
    assert!(IndexOperationProvider::runtime_snapshot(&manager, &root).is_none());
    manager.shutdown_all().await.expect("shutdown");
    engine.close();
}

#[tokio::test]
async fn direct_and_resident_retrieval_share_reference_verification_semantics() {
    use zg_transport_mcp::IndexOperationProvider;

    let workspace = tempdir().expect("isolated workspace");
    let root = workspace
        .path()
        .canonicalize()
        .expect("canonical workspace");
    let metadata = root.join(".zvec-grep");
    std::fs::create_dir_all(&metadata).expect("workspace metadata");
    let manifest = serde_json::json!({
        "sourceRoot": {
            "recordedPath": root.to_string_lossy(),
            "recordedUsername": null
        },
        "scan": {},
        "indexVersion": null,
        "storageGeneration": null,
        "createdTime": 0,
        "updatedTime": 0,
        "index": { "state": "uninitialized" }
    });
    std::fs::write(
        metadata.join("manifest.json"),
        serde_json::to_vec(&manifest).expect("manifest JSON"),
    )
    .expect("isolated manifest");
    let relative_path = PathBuf::from("src/lib.rs");
    let content = b"pub fn reference_check() -> &'static str { \"verified\" }\n".to_vec();
    std::fs::create_dir_all(root.join("src")).expect("source directory");
    std::fs::write(root.join(&relative_path), &content).expect("write project fixture");
    let reference = RetrievalReference {
        version: 1,
        workspace: root.clone(),
        scope: zg_engine::api::retrieval::RetrievalScope::default(),
        relative_path,
        source_sha256: hex::encode(Sha256::digest(&content)),
        start_byte: 0,
        end_byte: content.len(),
    };
    let material = String::from_utf8(content).expect("fixture UTF-8");
    let engine = Arc::new(zg_engine::ZvecGrep::new());
    let manager = WorkspaceRuntimeManager::native(Arc::clone(&engine));
    for policy in [
        zg_engine::api::context::options::RefreshPolicy::Off,
        zg_engine::api::context::options::RefreshPolicy::Wait,
    ] {
        let mut request = RetrievalRequest::new(
            root.clone(),
            RetrievalAction::Verify {
                references: vec![reference.clone()],
                asserted_material: vec![material.clone()],
            },
        );
        request.refresh = Some(policy);
        let direct = engine
            .retrieve(request.clone())
            .await
            .expect("direct retrieval verification");
        let resident = IndexOperationProvider::retrieve(&manager, &engine, request)
            .await
            .expect("resident retrieval verification");

        assert_eq!(direct.status, resident.status);
        assert_eq!(direct.verifications, resident.verifications);
        assert_eq!(direct.usage.reference_checks, 1);
        assert_eq!(
            resident.usage.reference_checks,
            direct.usage.reference_checks
        );
        let expected_refresh = if policy == zg_engine::api::context::options::RefreshPolicy::Off {
            RetrievalRefreshDisposition::Off
        } else {
            RetrievalRefreshDisposition::WaitSatisfied
        };
        assert_eq!(direct.refresh, expected_refresh);
        assert_eq!(resident.refresh, expected_refresh);
        assert_eq!(
            resident.verifications[0].status,
            RetrievalVerificationStatus::Verified
        );
    }
    manager
        .shutdown_all()
        .await
        .expect("shutdown runtime manager");
}

#[tokio::test]
async fn direct_and_resident_indexed_retrieval_share_off_background_and_wait_results() {
    use zg_engine::api::retrieval::{RetrievalNeed, RetrievalRefreshDisposition};
    use zg_transport_mcp::IndexOperationProvider;

    let endpoint = LocalEmbeddingServer::start().expect("loopback embedding endpoint");
    let workspace = tempdir().expect("isolated indexed workspace");
    let root = workspace
        .path()
        .canonicalize()
        .expect("canonical workspace");
    std::fs::create_dir_all(root.join("src")).expect("source directory");
    std::fs::write(
        root.join("src/lib.rs"),
        "pub fn freshness_probe() -> &'static str { \"resident_retrieval_marker\" }\n",
    )
    .expect("source file");

    let engine = Arc::new(zg_engine::ZvecGrep::new());
    engine
        .index(IndexOptions {
            root: Some(root.clone()),
            embedding: Some(EmbeddingModelSpec {
                reference: "qwen/text-embedding-v4".into(),
                revision: None,
                cache_dir: None,
                endpoint: None,
                device: Device::Cpu,
            }),
            endpoint: Some(format!("http://{}/embeddings", endpoint.address)),
            allow_remote: true,
            api_key: Some("loopback-test-key".into()),
            ..IndexOptions::default()
        })
        .await
        .expect("build disposable index");

    let manager = WorkspaceRuntimeManager::native(Arc::clone(&engine));
    for policy in [
        zg_engine::api::context::options::RefreshPolicy::Off,
        zg_engine::api::context::options::RefreshPolicy::Background,
        zg_engine::api::context::options::RefreshPolicy::Wait,
    ] {
        let mut request = RetrievalRequest::new(
            root.clone(),
            RetrievalAction::Discover {
                need: RetrievalNeed {
                    original: "Find the source-backed freshness probe behavior".into(),
                    anchors: vec!["freshness_probe".into()],
                    emphasis: Vec::new(),
                },
            },
        );
        request.routes = vec![zg_engine::api::context::options::ContextRouteMode::Fts];
        request.refresh = Some(policy);
        request.allow_remote = true;

        let direct = engine
            .retrieve(request.clone())
            .await
            .expect("direct indexed retrieval");
        let resident = IndexOperationProvider::retrieve(&manager, &engine, request)
            .await
            .expect("resident indexed retrieval");

        assert!(
            !direct.passages.is_empty(),
            "the fixture is indexed and searchable"
        );
        assert_eq!(direct.status, resident.status, "{policy:?}");
        assert_eq!(direct.stop, resident.stop, "{policy:?}");
        assert_eq!(direct.groups, resident.groups, "{policy:?}");
        assert_eq!(direct.links, resident.links, "{policy:?}");
        assert_eq!(direct.passages, resident.passages, "{policy:?}");
        assert_eq!(direct.usage.actions, resident.usage.actions, "{policy:?}");
        assert_eq!(direct.usage.queries, resident.usage.queries, "{policy:?}");
        assert_eq!(
            direct.usage.candidates, resident.usage.candidates,
            "{policy:?}"
        );
        assert_eq!(
            direct.usage.evidence.source_bytes_read, resident.usage.evidence.source_bytes_read,
            "{policy:?}"
        );
        match policy {
            zg_engine::api::context::options::RefreshPolicy::Off => {
                assert_eq!(direct.refresh, RetrievalRefreshDisposition::Off);
                assert_eq!(resident.refresh, RetrievalRefreshDisposition::Off);
            }
            zg_engine::api::context::options::RefreshPolicy::Background => {
                assert_eq!(direct.refresh, RetrievalRefreshDisposition::CurrentView);
                assert!(matches!(
                    resident.refresh,
                    RetrievalRefreshDisposition::Scheduled
                        | RetrievalRefreshDisposition::Idle
                        | RetrievalRefreshDisposition::Failed
                ));
            }
            zg_engine::api::context::options::RefreshPolicy::Wait => {
                assert_eq!(direct.refresh, RetrievalRefreshDisposition::WaitSatisfied);
                assert_eq!(resident.refresh, RetrievalRefreshDisposition::WaitSatisfied);
            }
        }
    }
    manager.shutdown_all().await.expect("runtime shutdown");
    engine.close();
}

#[tokio::test]
async fn failed_rebuild_invalidates_the_previous_status() {
    let workspace = tempdir().expect("workspace");
    let root = workspace.path().canonicalize().expect("root");
    let (_sender, receiver) = mpsc::channel(4);
    let manager = WorkspaceRuntimeManager::new(
        Arc::new(FailingExecutor),
        Arc::new(ManualWatcherFactory {
            receiver: Arc::new(tokio::sync::Mutex::new(receiver)),
            watches: Mutex::new(Vec::new()),
            closes: Arc::new(AtomicUsize::new(0)),
        }),
        SchedulerConfig::default(),
    );
    let runtime = manager
        .runtime(root.clone(), &IndexOptions::default())
        .expect("runtime");
    let epoch = super::lock(&runtime.index_status).invalidate();
    assert!(super::lock(&runtime.index_status).record(epoch, &inspected_info(), None));
    let submitted = manager
        .submit_index(
            IndexOptions {
                root: Some(root),
                rebuild: true,
                ..IndexOptions::default()
            },
            true,
        )
        .await
        .expect("job result");
    assert_eq!(submitted.job.state, crate::job_scheduler::JobState::Failed);
    assert!(super::lock(&runtime.index_status).snapshot.is_none());
    manager.shutdown_all().await.expect("shutdown");
}

#[tokio::test]
async fn wait_refresh_propagates_job_failure() {
    let workspace = tempdir().expect("workspace");
    let (_sender, receiver) = mpsc::channel(4);
    let manager = WorkspaceRuntimeManager::new(
        Arc::new(FailingExecutor),
        Arc::new(ManualWatcherFactory {
            receiver: Arc::new(tokio::sync::Mutex::new(receiver)),
            watches: Mutex::new(Vec::new()),
            closes: Arc::new(AtomicUsize::new(0)),
        }),
        SchedulerConfig::default(),
    );
    let error = manager
        .refresh_index(
            IndexOptions {
                root: Some(workspace.path().to_path_buf()),
                ..IndexOptions::default()
            },
            true,
        )
        .await
        .expect_err("failed refresh cannot report freshness");
    assert_eq!(error.code(), EngineError::INTERNAL);
    assert_eq!(error.message(), "fixture index failed");
    manager.shutdown_all().await.expect("shutdown");
}

#[tokio::test]
async fn search_refresh_execution_can_exceed_lock_timeout() {
    let request = zg_engine::api::context::ContextOptions {
        lock_timeout_ms: Some(1),
        ..Default::default()
    };
    super::wait_for_search_refresh(&request, async {
        tokio::time::sleep(Duration::from_millis(20)).await;
        Ok(())
    })
    .await
    .expect("admitted work is not bounded by the lock timeout");
}

#[tokio::test]
async fn search_refresh_can_cancel_non_resolving_work() {
    let signal = tokio_util::sync::CancellationToken::new();
    let request = zg_engine::api::context::ContextOptions {
        signal: Some(signal.clone()),
        ..Default::default()
    };
    let waiter = tokio::spawn(async move {
        super::wait_for_search_refresh::<()>(&request, std::future::pending()).await
    });
    tokio::task::yield_now().await;
    signal.cancel();
    let error = tokio::time::timeout(Duration::from_secs(1), waiter)
        .await
        .expect("cancel stuck work")
        .expect("waiter")
        .expect_err("cancelled");
    assert_eq!(error.code(), EngineError::CANCELLED);
}

#[tokio::test]
async fn waiting_search_bounds_external_workspace_lock_admission() {
    use zg_engine::{
        ZvecGrep,
        api::context::{ContextOptions, options::RefreshPolicy},
    };
    use zg_transport_mcp::IndexOperationProvider;
    let workspace = tempdir().expect("workspace");
    let home = workspace.path().join(".zvec-grep");
    std::fs::create_dir_all(home.join("locks")).expect("lock directory");
    std::fs::write(home.join("manifest.json"), "{}").expect("manifest marker");
    let writer = std::fs::File::create(home.join("locks/home")).expect("writer lock");
    writer.lock().expect("exclusive workspace lock");
    let engine = Arc::new(ZvecGrep::new());
    let manager = WorkspaceRuntimeManager::native(engine.clone());
    let result = tokio::time::timeout(
        Duration::from_secs(1),
        manager.search(
            &engine,
            ContextOptions {
                root: Some(workspace.path().to_path_buf()),
                refresh: Some(RefreshPolicy::Wait),
                lock_timeout_ms: Some(25),
                ..Default::default()
            },
        ),
    )
    .await
    .expect("request timeout must cover the external file lock");
    assert_eq!(
        result.expect_err("writer is still active").code(),
        EngineError::RESOURCE_BUSY
    );
    drop(writer);
    manager.shutdown_all().await.expect("shutdown");
}

#[tokio::test]
async fn background_refresh_returns_before_indexing_finishes() {
    let workspace = tempdir().expect("workspace");
    let (started, mut jobs) = mpsc::unbounded_channel();
    let executor = Arc::new(GatedExecutor {
        started,
        release: tokio::sync::Semaphore::new(0),
    });
    let (_sender, receiver) = mpsc::channel(4);
    let manager = WorkspaceRuntimeManager::new(
        executor.clone(),
        Arc::new(ManualWatcherFactory {
            receiver: Arc::new(tokio::sync::Mutex::new(receiver)),
            watches: Mutex::new(Vec::new()),
            closes: Arc::new(AtomicUsize::new(0)),
        }),
        SchedulerConfig::default(),
    );
    tokio::time::timeout(
        Duration::from_secs(2),
        manager.refresh_index(
            IndexOptions {
                root: Some(workspace.path().to_path_buf()),
                ..IndexOptions::default()
            },
            false,
        ),
    )
    .await
    .expect("background must return without a permit")
    .expect("scheduled");
    jobs.recv().await.expect("refresh should start");
    assert_eq!(manager.snapshot().jobs.running, 1);
    executor.release.add_permits(1);
    manager
        .inner
        .scheduler
        .wait_for_root_idle(&workspace.path().canonicalize().expect("root"))
        .await;
    manager.shutdown_all().await.expect("shutdown");
}

#[tokio::test]
async fn waiting_search_can_cancel_or_time_out_behind_a_running_job() {
    use zg_engine::{
        ZvecGrep,
        api::context::{ContextOptions, options::RefreshPolicy},
    };
    use zg_transport_mcp::IndexOperationProvider;
    let workspace = tempdir().expect("workspace");
    let (started, mut jobs) = mpsc::unbounded_channel();
    let executor = Arc::new(GatedExecutor {
        started,
        release: tokio::sync::Semaphore::new(0),
    });
    let (_sender, receiver) = mpsc::channel(4);
    let manager = WorkspaceRuntimeManager::new(
        executor.clone(),
        Arc::new(ManualWatcherFactory {
            receiver: Arc::new(tokio::sync::Mutex::new(receiver)),
            watches: Mutex::new(Vec::new()),
            closes: Arc::new(AtomicUsize::new(0)),
        }),
        SchedulerConfig::default(),
    );
    let root = workspace.path().canonicalize().expect("root");
    manager
        .submit_index(
            IndexOptions {
                root: Some(root.clone()),
                ..IndexOptions::default()
            },
            false,
        )
        .await
        .expect("submit writer");
    let running = jobs.recv().await.expect("writer running");
    let (progress, mut updates) = mpsc::unbounded_channel();
    let reporter = zg_engine::api::index::progress::IndexProgressReporter::new(move |event| {
        let _ = progress.send(event);
    });
    let signal = tokio_util::sync::CancellationToken::new();
    let request = ContextOptions {
        root: Some(root.clone()),
        refresh: Some(RefreshPolicy::Wait),
        signal: Some(signal.clone()),
        on_progress: Some(reporter),
        ..ContextOptions::default()
    };
    let waiting = tokio::spawn({
        let manager = manager.clone();
        async move { manager.search(&ZvecGrep::new(), request).await }
    });
    running.on_progress.expect("scheduler reporter").report(
        zg_engine::api::index::progress::IndexProgress {
            phase: zg_engine::api::index::progress::IndexProgressPhase::Indexing,
            files_total: Some(7),
            files_indexed: Some(2),
            files_failed: Some(0),
            detail: None,
            embedding: None,
        },
    );
    let event = tokio::time::timeout(Duration::from_secs(2), updates.recv())
        .await
        .expect("public Wait receives live progress")
        .expect("progress event");
    assert_eq!(event.files_total, Some(7));
    signal.cancel();
    let error = tokio::time::timeout(Duration::from_secs(2), waiting)
        .await
        .expect("cancel promptly")
        .expect("search task")
        .expect_err("cancelled search");
    assert_eq!(error.code(), EngineError::CANCELLED);
    let error = manager
        .search(
            &ZvecGrep::new(),
            ContextOptions {
                root: Some(root.clone()),
                refresh: Some(RefreshPolicy::Wait),
                lock_timeout_ms: Some(10),
                ..ContextOptions::default()
            },
        )
        .await
        .expect_err("bounded wait");
    assert_eq!(error.code(), EngineError::RESOURCE_BUSY);
    assert_eq!(
        manager.snapshot().jobs.running,
        1,
        "other callers' job remains active"
    );
    executor.release.add_permits(1);
    manager.inner.scheduler.wait_for_root_idle(&root).await;
    manager.shutdown_all().await.expect("shutdown");
}

#[tokio::test]
async fn wait_refresh_drains_running_and_watcher_successor_jobs() {
    let workspace = tempdir().expect("workspace");
    let root = workspace.path().canonicalize().expect("root");
    let (started, mut jobs) = mpsc::unbounded_channel();
    let executor = Arc::new(GatedExecutor {
        started,
        release: tokio::sync::Semaphore::new(0),
    });
    let (sender, receiver) = mpsc::channel(4);
    let manager = WorkspaceRuntimeManager::new(
        executor.clone(),
        Arc::new(ManualWatcherFactory {
            receiver: Arc::new(tokio::sync::Mutex::new(receiver)),
            watches: Mutex::new(Vec::new()),
            closes: Arc::new(AtomicUsize::new(0)),
        }),
        SchedulerConfig::default(),
    );
    let options = IndexOptions {
        root: Some(root.clone()),
        ..IndexOptions::default()
    };
    manager
        .submit_index(options.clone(), false)
        .await
        .expect("initial job");
    jobs.recv().await.expect("initial job started");
    let waiting_manager = manager.clone();
    let waiting = tokio::spawn(async move { waiting_manager.refresh_index(options, true).await });
    tokio::time::timeout(Duration::from_secs(2), async {
        while !manager.runtime_snapshot(&root).watcher_active {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("refresh waits for the running job after flushing its watcher");
    assert!(!waiting.is_finished());
    executor.release.add_permits(1);
    let refresh = jobs.recv().await.expect("refresh started");
    assert_eq!(refresh.changes, [IndexChange::Rescan]);
    sender
        .send(WorkspaceChangeBatch {
            changes: vec![WorkspaceChange::Upsert(PathBuf::from("late.rs"))],
        })
        .await
        .expect("watcher event");
    tokio::time::timeout(Duration::from_secs(2), async {
        while manager.snapshot().jobs.queued == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("watcher successor should queue");
    executor.release.add_permits(1);
    jobs.recv().await.expect("watcher successor started");
    assert!(
        !waiting.is_finished(),
        "wait must include watcher successors"
    );
    executor.release.add_permits(1);
    tokio::time::timeout(Duration::from_secs(2), waiting)
        .await
        .expect("wait finishes")
        .expect("task")
        .expect("fresh");
    assert_eq!(manager.snapshot().jobs.running, 0);
    assert_eq!(manager.snapshot().jobs.queued, 0);
    manager.shutdown_all().await.expect("shutdown");
}

#[tokio::test]
async fn successful_index_starts_one_watcher_and_changes_submit_a_narrow_job() {
    let workspace = tempdir().expect("workspace should be created");
    let canonical_root = std::fs::canonicalize(workspace.path()).expect("root should resolve");
    let executor = Arc::new(RecordingExecutor::default());
    let (sender, receiver) = mpsc::channel(4);
    let watchers = Arc::new(ManualWatcherFactory {
        receiver: Arc::new(tokio::sync::Mutex::new(receiver)),
        watches: Mutex::new(Vec::new()),
        closes: Arc::new(AtomicUsize::new(0)),
    });
    let manager = WorkspaceRuntimeManager::new(
        executor.clone(),
        watchers.clone(),
        SchedulerConfig::default(),
    );

    let indexed = manager
        .submit_index(
            IndexOptions {
                root: Some(workspace.path().to_path_buf()),
                embedding_concurrency: Some(8),
                ..IndexOptions::default()
            },
            true,
        )
        .await
        .expect("index should complete");
    assert_eq!(indexed.job.canonical_root, canonical_root);
    assert_eq!(manager.snapshot().active_runtimes, 1);
    assert!(manager.runtime_snapshot(&canonical_root).watcher_active);
    let runtime = manager
        .runtime(canonical_root.clone(), &IndexOptions::default())
        .expect("runtime");
    assert_eq!(
        watchers
            .watches
            .lock()
            .expect("watches should be readable")
            .len(),
        1
    );

    let epoch = super::lock(&runtime.index_status).invalidate();
    assert!(super::lock(&runtime.index_status).record(epoch, &inspected_info(), None));

    sender
        .send(WorkspaceChangeBatch {
            changes: vec![WorkspaceChange::Upsert(PathBuf::from("src/lib.rs"))],
        })
        .await
        .expect("watch change should be delivered");
    tokio::time::timeout(std::time::Duration::from_secs(1), async {
        while executor
            .calls
            .lock()
            .expect("calls should be readable")
            .len()
            < 2
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("watch index should run");
    assert!(super::lock(&runtime.index_status).snapshot.is_none());
    {
        let calls = executor.calls.lock().expect("calls should be readable");
        assert_eq!(calls[0].embedding_concurrency, Some(8));
        assert_eq!(calls[1].embedding_concurrency, None);
        assert_eq!(
            calls[1].changes,
            [IndexChange::Upsert(PathBuf::from("src/lib.rs"))]
        );
    }

    sender
        .send(WorkspaceChangeBatch {
            changes: vec![WorkspaceChange::Rescan],
        })
        .await
        .expect("reconcile should be delivered");
    tokio::time::timeout(std::time::Duration::from_secs(1), async {
        while executor
            .calls
            .lock()
            .expect("calls should be readable")
            .len()
            < 3
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("reconcile index should run");
    {
        let calls = executor.calls.lock().expect("calls should be readable");
        assert_eq!(calls[2].changes, [IndexChange::Rescan]);
        assert_eq!(calls[2].embedding_concurrency, None);
    }
}

async fn assert_nested_index_after_parent_query(rebuild: bool) {
    use zg_engine::{
        ZvecGrep,
        api::{
            context::{
                ContextOptions,
                options::{ContextRoute, ContextRouteMode, RefreshPolicy},
            },
            index::options::{Device, EmbeddingModelSpec, ScanRulesUpdate},
        },
    };
    use zg_transport_mcp::IndexOperationProvider;

    let directory = tempdir().expect("nested workspaces");
    let root = std::fs::canonicalize(directory.path()).expect("parent root");
    let child = root.join("sub");
    std::fs::create_dir(root.join("docs")).expect("parent sources");
    std::fs::create_dir_all(child.join("src")).expect("child sources");
    let engine = Arc::new(ZvecGrep::new());
    let mut options = IndexOptions {
        root: Some(root.clone()),
        embedding: Some(EmbeddingModelSpec {
            reference: "local/potion-retrieval-32m".into(),
            revision: None,
            cache_dir: None,
            endpoint: None,
            device: Device::Cpu,
        }),
        scan: ScanRulesUpdate {
            globs: Some(vec!["docs/**".into()]),
            ..ScanRulesUpdate::default()
        },
        ..IndexOptions::default()
    };
    engine.index(options.clone()).await.expect("parent index");
    // Isolate root routing from native events that can legitimately refresh
    // the parent manifest's timestamp while the child index is being built.
    let (_sender, receiver) = mpsc::channel(4);
    let manager = WorkspaceRuntimeManager::new(
        Arc::new(super::ZvecGrepIndexExecutor {
            engine: Arc::clone(&engine),
        }),
        Arc::new(ManualWatcherFactory {
            receiver: Arc::new(tokio::sync::Mutex::new(receiver)),
            watches: Mutex::new(Vec::new()),
            closes: Arc::new(AtomicUsize::new(0)),
        }),
        SchedulerConfig::default(),
    );
    let result = IndexOperationProvider::search(
        &manager,
        &engine,
        ContextOptions {
            root: Some(child.clone()),
            routes: vec![ContextRoute {
                mode: ContextRouteMode::Fts,
                query: "needle".into(),
            }],
            refresh: Some(RefreshPolicy::Wait),
            auto_update: false,
            ..ContextOptions::default()
        },
    )
    .await
    .expect("query discovers and refreshes parent index");
    assert_eq!(result.root, root);
    assert_eq!(manager.snapshot().active_runtimes, 1);
    let parent_manifest = root.join(".zvec-grep/manifest.json");
    let before = std::fs::read(&parent_manifest).expect("parent manifest");

    options.root = Some(child.clone());
    options.embedding.as_mut().expect("child model").reference = "local/potion-code-16m-v2".into();
    options.scan.globs = Some(vec!["src/**".into()]);
    options.rebuild = rebuild;
    let indexed = manager
        .submit_index(options, true)
        .await
        .expect("child submission");
    assert_eq!(
        indexed.job.state,
        super::JobState::Succeeded,
        "{:?}",
        indexed.job.error
    );
    assert_eq!(indexed.job.canonical_root, child);
    assert!(child.join(".zvec-grep/manifest.json").is_file());
    assert_eq!(
        std::fs::read(parent_manifest).expect("parent manifest unchanged"),
        before
    );
    assert_eq!(
        engine
            .info(InfoOptions {
                root: Some(child.clone()),
                include_status: false
            })
            .await
            .expect("child info")
            .root,
        child
    );
    assert_eq!(manager.snapshot().active_runtimes, 2);
    manager.shutdown_all().await.expect("runtime shutdown");
    engine.close();
}

#[tokio::test]
async fn nested_index_after_parent_query_uses_child_root() {
    assert_nested_index_after_parent_query(false).await;
}

#[tokio::test]
async fn nested_index_rebuild_after_parent_query_keeps_parent() {
    assert_nested_index_after_parent_query(true).await;
}

#[tokio::test]
async fn failed_index_keeps_the_runtime_visible_without_starting_a_watcher() {
    let workspace = tempdir().expect("workspace should be created");
    let (_sender, receiver) = mpsc::channel(1);
    let watchers = Arc::new(ManualWatcherFactory {
        receiver: Arc::new(tokio::sync::Mutex::new(receiver)),
        watches: Mutex::new(Vec::new()),
        closes: Arc::new(AtomicUsize::new(0)),
    });
    let manager = WorkspaceRuntimeManager::new(
        Arc::new(FailingExecutor),
        watchers.clone(),
        SchedulerConfig::default(),
    );

    let failed = manager
        .submit_index(
            IndexOptions {
                root: Some(workspace.path().to_path_buf()),
                ..IndexOptions::default()
            },
            true,
        )
        .await
        .expect("failed job should remain inspectable");

    assert_eq!(failed.job.state, crate::job_scheduler::JobState::Failed);
    assert_eq!(manager.snapshot().active_runtimes, 1);
    assert!(
        watchers
            .watches
            .lock()
            .expect("watches should be readable")
            .is_empty()
    );
}

#[tokio::test]
async fn drop_stops_the_watcher_releases_the_runtime_and_then_drops_storage() {
    let workspace = tempdir().expect("workspace should be created");
    let executor = Arc::new(RecordingExecutor::default());
    let (_sender, receiver) = mpsc::channel(1);
    let watchers = Arc::new(ManualWatcherFactory {
        receiver: Arc::new(tokio::sync::Mutex::new(receiver)),
        watches: Mutex::new(Vec::new()),
        closes: Arc::new(AtomicUsize::new(0)),
    });
    let manager = WorkspaceRuntimeManager::new(
        executor.clone(),
        watchers.clone(),
        SchedulerConfig::default(),
    );
    let indexed = manager
        .submit_index(
            IndexOptions {
                root: Some(workspace.path().to_path_buf()),
                ..IndexOptions::default()
            },
            true,
        )
        .await
        .expect("index should activate the runtime");

    let removed = manager
        .drop_index(InfoOptions {
            root: Some(workspace.path().to_path_buf()),
            include_status: false,
        })
        .await
        .expect("drop should complete");

    assert!(removed);
    assert_eq!(watchers.closes.load(Ordering::Acquire), 1);
    assert_eq!(executor.drops.load(Ordering::Acquire), 1);
    assert_eq!(manager.snapshot().active_runtimes, 0);
    assert!(manager.job_for_root(&indexed.job.canonical_root).is_none());
    assert!(matches!(
        manager.inner.scheduler.wait(indexed.job.id).await,
        Err(crate::job_scheduler::SchedulerError::UnknownJob(_))
    ));
}

#[tokio::test]
async fn shutdown_closes_all_watchers_and_rejects_later_jobs() {
    let workspace = tempdir().expect("workspace should be created");
    let executor = Arc::new(RecordingExecutor::default());
    let (_sender, receiver) = mpsc::channel(1);
    let watchers = Arc::new(ManualWatcherFactory {
        receiver: Arc::new(tokio::sync::Mutex::new(receiver)),
        watches: Mutex::new(Vec::new()),
        closes: Arc::new(AtomicUsize::new(0)),
    });
    let manager =
        WorkspaceRuntimeManager::new(executor, watchers.clone(), SchedulerConfig::default());
    let options = IndexOptions {
        root: Some(workspace.path().to_path_buf()),
        ..IndexOptions::default()
    };
    manager
        .submit_index(options.clone(), true)
        .await
        .expect("index should activate a watcher");

    manager.shutdown_all().await.expect("shutdown should drain");

    assert_eq!(watchers.closes.load(Ordering::Acquire), 1);
    assert_eq!(manager.snapshot().active_runtimes, 0);
    assert!(manager.submit_index(options, false).await.is_err());
}
#[tokio::test]
async fn manual_updates_replace_the_watcher_once_without_replaying_configuration() {
    use zg_engine::api::index::options::ScanRulesUpdate;
    let workspace = tempdir().expect("workspace");
    let root = workspace.path().canonicalize().expect("root");
    let executor = Arc::new(RecordingExecutor::default());
    let (sender, receiver) = mpsc::channel(4);
    let watchers = Arc::new(ManualWatcherFactory {
        receiver: Arc::new(tokio::sync::Mutex::new(receiver)),
        watches: Mutex::new(Vec::new()),
        closes: Arc::new(AtomicUsize::new(0)),
    });
    let manager = WorkspaceRuntimeManager::new(
        executor.clone(),
        watchers.clone(),
        SchedulerConfig::default(),
    );
    manager
        .submit_index(
            IndexOptions {
                root: Some(root.clone()),
                ..IndexOptions::default()
            },
            true,
        )
        .await
        .expect("initial index");
    manager
        .submit_index(
            IndexOptions {
                root: Some(root.clone()),
                rebuild: true,
                reset_paths: true,
                allow_remote: true,
                embedding_concurrency: Some(8),
                authorized_remote: vec![zg_engine::authorization::IndexAuthorization {
                    root: root.clone(),
                    workspace_roots: vec![root.clone()],
                    model: "qwen/text-embedding-v4".into(),
                    endpoint: "https://once.example.test/embedding".into(),
                    endpoint_host: "once.example.test".into(),
                }],
                scan: ScanRulesUpdate {
                    globs: Some(vec!["*.rs".into()]),
                    include_hidden: Some(false),
                    max_depth: Some(None),
                    ..ScanRulesUpdate::default()
                },
                ..IndexOptions::default()
            },
            true,
        )
        .await
        .expect("manual reconfiguration");
    assert_eq!(watchers.watches.lock().expect("watches").len(), 2);
    assert_eq!(watchers.closes.load(Ordering::Acquire), 1);
    sender
        .send(WorkspaceChangeBatch {
            changes: vec![WorkspaceChange::Upsert("changed.rs".into())],
        })
        .await
        .expect("watch change");
    tokio::time::timeout(Duration::from_secs(2), async {
        while executor.calls.lock().expect("calls").len() < 3 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("watch job starts");
    manager.inner.scheduler.wait_for_root_idle(&root).await;
    {
        let calls = executor.calls.lock().expect("calls");
        assert_eq!(calls[1].embedding_concurrency, Some(8));
        let watched = &calls[2];
        assert_eq!(watched.embedding_concurrency, None);
        assert_eq!(watched.scan, ScanRulesUpdate::default());
        assert!(!watched.rebuild);
        assert!(!watched.reset_paths);
        assert!(!watched.allow_remote);
        assert!(watched.authorized_remote.is_empty());
        assert_eq!(
            watched.changes,
            vec![IndexChange::Upsert("changed.rs".into())]
        );
    }
    assert_eq!(
        watchers.watches.lock().expect("watches").len(),
        2,
        "watch completion must not restart its own session"
    );
    manager.shutdown_all().await.expect("shutdown");
}

#[tokio::test]
async fn pending_policy_retries_after_a_busy_successor_without_losing_the_old_watcher() {
    use zg_engine::api::index::options::ScanRulesUpdate;
    let workspace = tempdir().expect("workspace");
    let root = workspace.path().canonicalize().expect("root");
    let (started, mut calls) = mpsc::unbounded_channel();
    let executor = Arc::new(GatedExecutor {
        started,
        release: tokio::sync::Semaphore::new(0),
    });
    let (_sender, receiver) = mpsc::channel(4);
    let watchers = Arc::new(BusyWatcherFactory {
        inner: ManualWatcherFactory {
            receiver: Arc::new(tokio::sync::Mutex::new(receiver)),
            watches: Mutex::new(Vec::new()),
            closes: Arc::new(AtomicUsize::new(0)),
        },
        busy: AtomicBool::new(false),
        blocked: tokio::sync::Notify::new(),
    });
    let manager = WorkspaceRuntimeManager::new(
        executor.clone(),
        watchers.clone(),
        SchedulerConfig::default(),
    );
    let runtime = manager
        .runtime(root.clone(), &IndexOptions::default())
        .expect("runtime");
    manager
        .ensure_watching(Arc::clone(&runtime))
        .await
        .expect("old watcher");
    watchers.busy.store(true, Ordering::Release);
    manager
        .submit_index(
            IndexOptions {
                root: Some(root.clone()),
                embedding_concurrency: Some(5),
                scan: ScanRulesUpdate {
                    include_hidden: Some(true),
                    ..ScanRulesUpdate::default()
                },
                ..IndexOptions::default()
            },
            false,
        )
        .await
        .expect("manual reconfiguration");
    calls.recv().await.expect("manual writer starts");
    let successor = manager
        .inner
        .scheduler
        .submit(
            root.clone(),
            IndexOptions {
                root: Some(root.clone()),
                changes: vec![IndexChange::Rescan],
                ..IndexOptions::default()
            },
            crate::job_scheduler::JobReason::Watch,
        )
        .expect("watch successor");
    executor.release.add_permits(1);
    calls.recv().await.expect("successor starts");
    tokio::time::timeout(Duration::from_secs(2), watchers.blocked.notified())
        .await
        .expect("policy refresh observes busy writer");
    assert_eq!(watchers.inner.closes.load(Ordering::Acquire), 0);
    assert!(super::lock(&runtime.pending_watcher_configuration).is_some());
    watchers.busy.store(false, Ordering::Release);
    executor.release.add_permits(1);
    manager
        .inner
        .scheduler
        .wait(successor.job.id)
        .await
        .expect("successor completes");
    tokio::time::timeout(Duration::from_secs(2), async {
        while watchers.inner.watches.lock().expect("watches").len() < 2
            || super::lock(&runtime.pending_watcher_configuration).is_some()
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("pending policy is retried after idle");
    assert_eq!(watchers.inner.closes.load(Ordering::Acquire), 1);
    assert_eq!(
        super::lock(&runtime.index_template).embedding_concurrency,
        None
    );
    assert!(super::lock(&runtime.pending_watcher_configuration).is_none());
    manager.shutdown_all().await.expect("shutdown");
}

#[tokio::test]
async fn failed_manual_update_preserves_the_live_watcher_and_execution_template() {
    use zg_engine::api::index::options::ScanRulesUpdate;
    let workspace = tempdir().expect("workspace");
    let root = workspace.path().canonicalize().expect("root");
    let executor = Arc::new(RecordingExecutor::default());
    let (_sender, receiver) = mpsc::channel(4);
    let watchers = Arc::new(ManualWatcherFactory {
        receiver: Arc::new(tokio::sync::Mutex::new(receiver)),
        watches: Mutex::new(Vec::new()),
        closes: Arc::new(AtomicUsize::new(0)),
    });
    let manager = WorkspaceRuntimeManager::new(
        executor.clone(),
        watchers.clone(),
        SchedulerConfig::default(),
    );
    manager
        .submit_index(
            IndexOptions {
                root: Some(root.clone()),
                embedding_concurrency: Some(2),
                ..IndexOptions::default()
            },
            true,
        )
        .await
        .expect("initial index");
    executor.fail.store(true, Ordering::Release);
    let failed = manager
        .submit_index(
            IndexOptions {
                root: Some(root.clone()),
                embedding_concurrency: Some(99),
                scan: ScanRulesUpdate {
                    include_hidden: Some(true),
                    ..ScanRulesUpdate::default()
                },
                ..IndexOptions::default()
            },
            true,
        )
        .await
        .expect("failed result");
    assert_eq!(failed.job.state, crate::job_scheduler::JobState::Failed);
    assert_eq!(watchers.watches.lock().expect("watches").len(), 1);
    assert_eq!(watchers.closes.load(Ordering::Acquire), 0);
    let runtime = manager
        .runtime(root.clone(), &IndexOptions::default())
        .expect("runtime");
    assert_eq!(
        super::lock(&runtime.index_template).embedding_concurrency,
        None
    );
    assert!(manager.runtime_snapshot(&root).watcher_active);
    {
        let calls = executor.calls.lock().expect("calls");
        assert_eq!(calls[0].embedding_concurrency, Some(2));
        assert_eq!(calls[1].embedding_concurrency, Some(99));
    }
    manager.shutdown_all().await.expect("shutdown");
}

mod freshness;
mod lifecycle;

struct LocalEmbeddingServer {
    address: SocketAddr,
    stopping: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl LocalEmbeddingServer {
    fn start() -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let stopping = Arc::new(AtomicBool::new(false));
        let worker = thread::spawn({
            let stopping = Arc::clone(&stopping);
            move || {
                while !stopping.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, _)) => serve_embedding(stream).expect("local embedding reply"),
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(2));
                        }
                        Err(error) => panic!("embedding listener: {error}"),
                    }
                }
            }
        });
        Ok(Self {
            address,
            stopping,
            worker: Some(worker),
        })
    }
}

impl Drop for LocalEmbeddingServer {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.address);
        if let Some(worker) = self.worker.take() {
            let joined = worker.join();
            if !thread::panicking() {
                assert!(joined.is_ok(), "embedding server thread exits cleanly");
            }
        }
    }
}

fn serve_embedding(mut stream: TcpStream) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut request = Vec::new();
    let mut buffer = [0; 4096];
    let (body_start, body_len) = loop {
        let count = stream.read(&mut buffer)?;
        if count == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        request.extend_from_slice(&buffer[..count]);
        if let Some(end) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
            let header = String::from_utf8_lossy(&request[..end]).to_ascii_lowercase();
            let length = header
                .lines()
                .find_map(|line| line.strip_prefix("content-length:"))
                .ok_or(std::io::ErrorKind::InvalidData)?
                .trim()
                .parse::<usize>()
                .map_err(|_| std::io::ErrorKind::InvalidData)?;
            break (end + 4, length);
        }
    };
    while request.len() < body_start + body_len {
        let count = stream.read(&mut buffer)?;
        if count == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        request.extend_from_slice(&buffer[..count]);
    }
    let body: serde_json::Value =
        serde_json::from_slice(&request[body_start..body_start + body_len])?;
    let dimension = usize::try_from(body["dimensions"].as_u64().unwrap_or(1024))
        .map_err(|_| std::io::ErrorKind::InvalidData)?;
    let inputs = body["input"]
        .as_array()
        .ok_or(std::io::ErrorKind::InvalidData)?;
    let data = inputs
        .iter()
        .enumerate()
        .map(|(index, input)| {
            let text = input.as_str().unwrap_or_default();
            let mut vector = vec![0.0_f32; dimension];
            for token in text.split(|character: char| !character.is_alphanumeric()) {
                if token.is_empty() {
                    continue;
                }
                let hash = token
                    .to_ascii_lowercase()
                    .bytes()
                    .fold(0usize, |state, byte| {
                        state.wrapping_mul(31).wrapping_add(usize::from(byte))
                    });
                vector[hash % dimension] += 1.0;
            }
            serde_json::json!({ "index": index, "embedding": vector })
        })
        .collect::<Vec<_>>();
    let response = serde_json::to_vec(&serde_json::json!({ "data": data }))?;
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        response.len()
    )?;
    stream.write_all(&response)
}
