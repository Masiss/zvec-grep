    use std::{sync::Arc, time::Duration};

    use async_trait::async_trait;
    use axum::http::{HeaderValue, header::ORIGIN};
    use futures::StreamExt;
    use tokio::sync::Notify;
    use zg_engine::api::index::{IndexOptions, IndexResult};
    use zg_host_native::{
        HostError, TaskControl, WatchRequest, WorkspaceWatchSessionPort,
        WorkspaceWatcherFactoryPort,
    };

    use crate::{
        job_scheduler::{IndexExecutor, JobState, SchedulerConfig},
        workspace_runtime::WorkspaceRuntimeManager,
    };

    use super::*;

    struct BlockingIndexExecutor {
        started: Notify,
    }

    #[async_trait]
    impl IndexExecutor for BlockingIndexExecutor {
        async fn index(
            &self,
            options: IndexOptions,
        ) -> Result<IndexResult, zg_engine::EngineError> {
            self.started.notify_one();
            options.signal.expect("scheduler signal").cancelled().await;
            Err(zg_engine::EngineError::cancelled("test index cancelled"))
        }
    }

    struct UnusedWatcherFactory;

    #[async_trait]
    impl WorkspaceWatcherFactoryPort for UnusedWatcherFactory {
        async fn watch(
            &self,
            _request: &WatchRequest,
            _control: &TaskControl,
        ) -> Result<Arc<dyn WorkspaceWatchSessionPort>, HostError> {
            Err(HostError::cancelled("watcher is not used by this test"))
        }
    }

    async fn next_stream_job<S, E>(events: &mut S) -> zg_daemon_protocol::JobView
    where
        S: futures::Stream<Item = Result<bytes::Bytes, E>> + Unpin,
        E: std::fmt::Debug,
    {
        loop {
            let bytes = events
                .next()
                .await
                .expect("stream remains open")
                .expect("stream frame");
            if let zg_daemon_protocol::IndexStreamEvent::Job(job) =
                serde_json::from_slice(&bytes).expect("stream event")
            {
                return job;
            }
        }
    }

    #[tokio::test]
    async fn index_stream_disconnect_cancels_its_exclusive_job() {
        let executor = Arc::new(BlockingIndexExecutor {
            started: Notify::new(),
        });
        let runtimes = WorkspaceRuntimeManager::new(
            executor.clone(),
            Arc::new(UnusedWatcherFactory),
            SchedulerConfig::default(),
        );
        let directory = tempfile::tempdir().expect("workspace");
        let root = directory.path().canonicalize().expect("canonical root");
        let state = ControlState {
            shutdown: CancellationToken::new(),
            listen_port: 7999,
            engine: Arc::new(ZvecGrep::new()),
            runtimes: runtimes.clone(),
        };
        let mut headers = HeaderMap::new();
        headers.insert(HOST, HeaderValue::from_static("127.0.0.1:7999"));
        let response = stream_index(
            State(state),
            headers,
            Json(IndexOptions {
                root: Some(root),
                ..IndexOptions::default()
            }),
        )
        .await;
        let mut events = response.into_body().into_data_stream();
        let job = tokio::time::timeout(Duration::from_secs(2), next_stream_job(&mut events))
            .await
            .expect("exclusive job event arrives");
        tokio::time::timeout(Duration::from_secs(1), executor.started.notified())
            .await
            .expect("exclusive job starts");
        drop(events);
        let completed =
            tokio::time::timeout(Duration::from_secs(2), runtimes.wait_index_job(job.id))
                .await
                .expect("disconnect cancellation is bounded")
                .expect("cancelled job completion");
        assert_eq!(completed.job.state, JobState::Cancelled);
        runtimes.shutdown_all().await.expect("runtime shutdown");
    }

    #[tokio::test]
    async fn index_stream_disconnect_does_not_cancel_a_coalesced_job() {
        let executor = Arc::new(BlockingIndexExecutor {
            started: Notify::new(),
        });
        let runtimes = WorkspaceRuntimeManager::new(
            executor.clone(),
            Arc::new(UnusedWatcherFactory),
            SchedulerConfig::default(),
        );
        let directory = tempfile::tempdir().expect("workspace");
        let root = directory.path().canonicalize().expect("canonical root");
        let state = ControlState {
            shutdown: CancellationToken::new(),
            listen_port: 7999,
            engine: Arc::new(ZvecGrep::new()),
            runtimes: runtimes.clone(),
        };
        let mut headers = HeaderMap::new();
        headers.insert(HOST, HeaderValue::from_static("127.0.0.1:7999"));

        let first_response = stream_index(
            State(state.clone()),
            headers.clone(),
            Json(IndexOptions {
                root: Some(root.clone()),
                ..IndexOptions::default()
            }),
        )
        .await;
        let mut first_events = first_response.into_body().into_data_stream();
        let first_job =
            tokio::time::timeout(Duration::from_secs(2), next_stream_job(&mut first_events))
                .await
                .expect("first job event arrives");
        tokio::time::timeout(Duration::from_secs(1), executor.started.notified())
            .await
            .expect("first job starts");

        let second_response = stream_index(
            State(state),
            headers,
            Json(IndexOptions {
                root: Some(root),
                ..IndexOptions::default()
            }),
        )
        .await;
        let mut second_events = second_response.into_body().into_data_stream();
        let second_job =
            tokio::time::timeout(Duration::from_secs(2), next_stream_job(&mut second_events))
                .await
                .expect("coalesced job event arrives");
        assert_eq!(second_job.id, first_job.id);

        drop(first_events);
        drop(second_events);
        assert!(
            tokio::time::timeout(
                Duration::from_millis(100),
                runtimes.wait_index_job(first_job.id)
            )
            .await
            .is_err(),
            "disconnects must not cancel shared work"
        );
        assert_eq!(
            runtimes
                .job_views()
                .into_iter()
                .find(|job| job.id == first_job.id)
                .expect("shared job remains resident")
                .state,
            zg_daemon_protocol::JobViewState::Running
        );
        assert!(runtimes.cancel_job(first_job.id));
        let completed = tokio::time::timeout(
            Duration::from_secs(2),
            runtimes.wait_index_job(first_job.id),
        )
        .await
        .expect("shared job cleanup is bounded")
        .expect("cancelled shared job completion");
        assert_eq!(completed.job.state, JobState::Cancelled);
        runtimes.shutdown_all().await.expect("runtime shutdown");
    }

    #[tokio::test]
    async fn index_stream_tracks_and_cancels_its_exact_same_root_followup() {
        let executor = Arc::new(BlockingIndexExecutor {
            started: Notify::new(),
        });
        let runtimes = WorkspaceRuntimeManager::new(
            executor.clone(),
            Arc::new(UnusedWatcherFactory),
            SchedulerConfig::default(),
        );
        let directory = tempfile::tempdir().expect("workspace");
        let root = directory.path().canonicalize().expect("canonical root");
        let active = runtimes
            .submit_index(
                IndexOptions {
                    root: Some(root.clone()),
                    ..IndexOptions::default()
                },
                false,
            )
            .await
            .expect("active job");
        tokio::time::timeout(Duration::from_secs(1), executor.started.notified())
            .await
            .expect("blocking index starts");

        let state = ControlState {
            shutdown: CancellationToken::new(),
            listen_port: 7999,
            engine: Arc::new(ZvecGrep::new()),
            runtimes: runtimes.clone(),
        };
        let mut headers = HeaderMap::new();
        headers.insert(HOST, HeaderValue::from_static("127.0.0.1:7999"));
        let response = stream_index(
            State(state),
            headers,
            Json(IndexOptions {
                root: Some(root.clone()),
                rebuild: true,
                ..IndexOptions::default()
            }),
        )
        .await;
        let mut events = response.into_body().into_data_stream();
        let followup = tokio::time::timeout(Duration::from_secs(2), next_stream_job(&mut events))
            .await
            .expect("job event arrives");

        assert_ne!(followup.id, active.job.id);
        assert_eq!(followup.root, root);
        assert_eq!(followup.blocking_job_id, Some(active.job.id));
        assert!(runtimes.cancel_job(followup.id));
        let followup_done =
            tokio::time::timeout(Duration::from_secs(2), runtimes.wait_index_job(followup.id))
                .await
                .expect("selected followup cleanup is bounded")
                .expect("selected followup finishes");
        assert_eq!(followup_done.job.state, JobState::Cancelled);
        assert_eq!(
            runtimes
                .job_views()
                .into_iter()
                .find(|job| job.id == active.job.id)
                .expect("blocking job remains")
                .state,
            zg_daemon_protocol::JobViewState::Running
        );
        assert!(runtimes.cancel_job(active.job.id));
        assert_eq!(
            tokio::time::timeout(
                Duration::from_secs(2),
                runtimes.wait_index_job(active.job.id)
            )
            .await
            .expect("blocking job cleanup is bounded")
            .expect("blocking job finishes")
            .job
            .state,
            JobState::Cancelled
        );
        runtimes.shutdown_all().await.expect("runtime shutdown");
    }

    #[test]
    fn shutdown_rejects_hostile_origin_without_cancelling() {
        let shutdown = CancellationToken::new();
        let headers = headers("127.0.0.1:7999", &["https://untrusted.example"]);

        let (status, _) = shutdown_response(&shutdown, 7999, &headers);

        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(!shutdown.is_cancelled());
    }

    #[test]
    fn shutdown_accepts_native_and_exact_origin_requests() {
        for (host, origins, port) in [
            ("127.0.0.1:7999", Vec::new(), 7999),
            ("127.0.0.1:7999", vec!["http://127.0.0.1:7999"], 7999),
            ("[::1]:7999", vec!["http://[::1]:7999"], 7999),
            ("LOCALHOST:7999", vec!["HTTP://LOCALHOST:7999"], 7999),
            ("localhost:80", Vec::new(), 80),
            ("localhost:80", vec!["http://localhost:80"], 80),
            ("localhost", Vec::new(), 80),
            ("localhost", vec!["http://localhost"], 80),
        ] {
            let shutdown = CancellationToken::new();
            let headers = headers(host, &origins);

            let (status, _) = shutdown_response(&shutdown, port, &headers);

            assert_eq!(status, StatusCode::ACCEPTED, "host={host}");
            assert!(shutdown.is_cancelled(), "host={host}");
        }
    }

    #[test]
    fn shutdown_rejects_mismatched_and_malformed_authorities() {
        for (host, origin, port) in [
            ("localhost:8000", None, 7999),
            ("localhost", None, 7999),
            ("untrusted.example:7999", None, 7999),
            ("localhost:7999", Some("http://127.0.0.1:7999"), 7999),
            ("localhost:7999", Some("http://localhost:8000"), 7999),
            ("localhost:7999", Some("https://localhost:7999"), 7999),
            ("localhost:7999", Some("null"), 7999),
            ("localhost:7999", Some(""), 7999),
            ("localhost:7999", Some("not-an-origin"), 7999),
            ("localhost:7999", Some("http://localhost:65536"), 7999),
            ("localhost:7999", Some("http://localhost:7999/"), 7999),
            ("localhost:7999", Some("http://localhost:7999?"), 7999),
            ("localhost:7999", Some("http://localhost:7999#"), 7999),
            ("localhost:7999", Some("http://user@localhost:7999"), 7999),
            // Invalid explicit port in Host must be rejected even when daemon listens on 80.
            ("localhost:bogus", None, 80),
            ("localhost:99999", None, 80),
            ("127.0.0.1:bogus", None, 80),
            // Invalid explicit port in Origin must be rejected.
            ("localhost:80", Some("http://localhost:bogus"), 80),
        ] {
            let origins = origin.into_iter().collect::<Vec<_>>();
            assert!(
                !valid_shutdown_origin(&headers(host, &origins), port),
                "host={host}, origin={origin:?}"
            );
        }
    }

    #[test]
    fn shutdown_rejects_duplicate_host_and_origin_headers() {
        let mut duplicate_host = headers("localhost:7999", &[]);
        duplicate_host.append(HOST, HeaderValue::from_static("localhost:7999"));
        assert!(!valid_shutdown_origin(&duplicate_host, 7999));

        let duplicate_origin = headers(
            "localhost:7999",
            &["http://localhost:7999", "http://localhost:7999"],
        );
        assert!(!valid_shutdown_origin(&duplicate_origin, 7999));
    }

    fn headers(host: &str, origins: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(
            HOST,
            HeaderValue::from_str(host).expect("valid Host header"),
        );
        for origin in origins {
            headers.append(
                ORIGIN,
                HeaderValue::from_str(origin).expect("valid Origin header"),
            );
        }
        headers
    }
