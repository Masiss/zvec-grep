    use std::{path::Path, time::Duration};

    use tempfile::TempDir;

    use super::{
        DaemonInstanceRecord, InstanceLock, STARTUP_FILE, StartupLock, StartupRecord, daemon_dir,
        hostname, instance_path, read_instance_record, start_server, validate_daemon_protocol,
    };
    use crate::{DaemonError, ServerConfig};

    #[test]
    fn daemon_protocol_accepts_only_current_version_and_explains_incompatibility() {
        assert!(validate_daemon_protocol(7, Some(2)).is_ok());
        assert!(matches!(
            validate_daemon_protocol(7, None),
            Err(DaemonError::LegacyDaemon { pid: 7 })
        ));
        for actual in [1, 3] {
            assert!(matches!(
                validate_daemon_protocol(7, Some(actual)),
                Err(DaemonError::ProtocolMismatch {
                    pid: 7,
                    actual: found,
                    expected: 2,
                }) if found == actual
            ));
        }
    }

    #[tokio::test]
    async fn start_server_refuses_live_legacy_daemon_without_replacing_it() {
        let home = TempDir::new().expect("temp home");
        let config = ServerConfig::new(
            "127.0.0.1:7999".parse().expect("listen"),
            home.path().to_owned(),
        );
        let path = instance_path(home.path());
        std::fs::create_dir_all(path.parent().expect("daemon dir")).expect("create dir");
        let legacy = DaemonInstanceRecord {
            pid: std::process::id(),
            hostname: hostname(),
            instance_token: uuid::Uuid::new_v4(),
            started_at: 1,
            updated_at: 1,
            server_url: "http://127.0.0.1:7999/mcp".to_owned(),
            listen: "127.0.0.1:7999".to_owned(),
            ready: true,
            mcp_toolset: "full".to_owned(),
            daemon_protocol_version: None,
            observability: None,
        };
        std::fs::write(
            &path,
            serde_json::to_vec(&legacy).expect("serialize legacy"),
        )
        .expect("write record");
        let error = start_server(Path::new("/nonexistent/zg"), &config)
            .await
            .expect_err("legacy must fail closed");
        assert!(matches!(error, DaemonError::LegacyDaemon { pid } if pid == std::process::id()));
        assert_eq!(
            read_instance_record(home.path())
                .await
                .expect("read")
                .expect("record"),
            legacy
        );
    }

    #[tokio::test]
    async fn instance_lock_replaces_an_incomplete_record_with_complete_states() {
        let home = TempDir::new().expect("temp home");
        let config = ServerConfig::new(
            "127.0.0.1:7999".parse().expect("listen address"),
            home.path().to_owned(),
        );
        let path = instance_path(home.path());
        std::fs::create_dir_all(path.parent().expect("daemon directory"))
            .expect("daemon directory");
        std::fs::write(&path, b"{").expect("incomplete record");

        let mut lock = InstanceLock::acquire(&config).await.expect("instance lock");
        let starting = read_instance_record(home.path())
            .await
            .expect("starting record")
            .expect("starting record exists");
        assert!(!starting.ready);
        assert_eq!(
            starting.daemon_protocol_version,
            Some(super::DAEMON_PROTOCOL_VERSION)
        );

        lock.mark_ready().await.expect("ready record");
        let ready = read_instance_record(home.path())
            .await
            .expect("ready record")
            .expect("ready record exists");
        assert!(ready.ready);
        assert_eq!(
            ready.daemon_protocol_version,
            starting.daemon_protocol_version
        );
        assert_eq!(ready.instance_token, starting.instance_token);
        assert!(
            std::fs::read_dir(path.parent().expect("daemon directory"))
                .expect("daemon files")
                .all(|entry| !entry
                    .expect("daemon file")
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".tmp"))
        );

        lock.release().await.expect("release instance lock");
        assert!(
            read_instance_record(home.path())
                .await
                .expect("released record")
                .is_none()
        );
    }

    #[tokio::test]
    async fn instance_lock_replaces_a_record_left_under_the_current_pid() {
        // A container restart runs the new daemon with the crashed one's PID
        // and hostname, so the leftover record names this very process.
        let home = TempDir::new().expect("temp home");
        let config = ServerConfig::new(
            "127.0.0.1:7999".parse().expect("listen address"),
            home.path().to_owned(),
        );
        let path = instance_path(home.path());
        std::fs::create_dir_all(path.parent().expect("daemon directory"))
            .expect("daemon directory");
        let stale = DaemonInstanceRecord {
            pid: std::process::id(),
            hostname: hostname(),
            instance_token: uuid::Uuid::new_v4(),
            started_at: 1,
            updated_at: 1,
            server_url: "http://127.0.0.1:7999".to_owned(),
            listen: "127.0.0.1:7999".to_owned(),
            ready: true,
            mcp_toolset: "full".to_owned(),
            daemon_protocol_version: None,
            observability: None,
        };
        std::fs::write(&path, serde_json::to_vec(&stale).expect("stale record"))
            .expect("write stale record");

        let lock = InstanceLock::acquire(&config).await.expect("instance lock");
        let current = read_instance_record(home.path())
            .await
            .expect("current record")
            .expect("current record exists");
        assert_ne!(current.instance_token, stale.instance_token);

        lock.release().await.expect("release instance lock");
    }

    #[tokio::test]
    async fn startup_lock_replaces_a_record_left_under_the_current_pid() {
        let home = TempDir::new().expect("temp home");
        let path = daemon_dir(home.path()).join(STARTUP_FILE);
        std::fs::create_dir_all(path.parent().expect("daemon directory"))
            .expect("daemon directory");
        let stale = StartupRecord {
            pid: std::process::id(),
            hostname: hostname(),
            token: uuid::Uuid::new_v4(),
        };
        std::fs::write(&path, serde_json::to_vec(&stale).expect("stale record"))
            .expect("write stale record");

        let lock = StartupLock::acquire(home.path())
            .await
            .expect("startup lock");
        assert_ne!(lock.record.token, stale.token);

        lock.release().await.expect("release startup lock");
    }

    #[tokio::test]
    async fn instance_lock_held_by_this_process_is_not_replaced() {
        let home = TempDir::new().expect("temp home");
        let config = ServerConfig::new(
            "127.0.0.1:7999".parse().expect("listen address"),
            home.path().to_owned(),
        );
        let lock = InstanceLock::acquire(&config).await.expect("instance lock");

        let second = InstanceLock::acquire(&config).await;
        assert!(
            matches!(second, Err(DaemonError::AlreadyRunning { pid }) if pid == std::process::id())
        );
        let current = read_instance_record(home.path())
            .await
            .expect("current record")
            .expect("current record exists");
        assert_eq!(current.instance_token, lock.record.instance_token);

        lock.release().await.expect("release instance lock");
    }

    #[tokio::test]
    async fn interleaved_instance_lock_acquisitions_admit_one_owner() {
        let home = TempDir::new().expect("temp home");
        let config = ServerConfig::new(
            "127.0.0.1:7999".parse().expect("listen address"),
            home.path().to_owned(),
        );

        // Poll the first acquisition once so it publishes the lock file and
        // parks on its temporary-file cleanup, then let the second one run.
        let mut first = Box::pin(InstanceLock::acquire(&config));
        let first_ready =
            std::future::poll_fn(|cx| std::task::Poll::Ready(first.as_mut().poll(cx).is_ready()))
                .await;
        assert!(
            !first_ready,
            "first acquisition should park after publishing"
        );
        assert!(instance_path(home.path()).exists());

        let second = InstanceLock::acquire(&config).await;
        assert!(
            matches!(second, Err(DaemonError::AlreadyRunning { pid }) if pid == std::process::id())
        );
        let mut lock = first.await.expect("first owner keeps the lock");
        lock.mark_ready().await.expect("owner keeps its lock");

        lock.release().await.expect("release instance lock");
    }

    #[tokio::test]
    async fn cancelled_instance_lock_acquisition_releases_its_token() {
        let home = TempDir::new().expect("temp home");
        let config = ServerConfig::new(
            "127.0.0.1:7999".parse().expect("listen address"),
            home.path().to_owned(),
        );

        // Cancel an acquisition after it publishes the lock file. Its record
        // stays behind under this PID, but the token must not stay held.
        let mut cancelled = Box::pin(InstanceLock::acquire(&config));
        let cancelled_ready = std::future::poll_fn(|cx| {
            std::task::Poll::Ready(cancelled.as_mut().poll(cx).is_ready())
        })
        .await;
        assert!(!cancelled_ready, "acquisition should park after publishing");
        drop(cancelled);
        let leftover = read_instance_record(home.path())
            .await
            .expect("leftover record")
            .expect("leftover record exists");

        let lock = InstanceLock::acquire(&config).await.expect("instance lock");
        assert_ne!(lock.record.instance_token, leftover.instance_token);

        lock.release().await.expect("release instance lock");
    }

    #[tokio::test]
    async fn interleaved_startup_lock_acquisitions_admit_one_owner() {
        let home = TempDir::new().expect("temp home");
        let wait = Duration::from_millis(200);

        let (first, second) = tokio::join!(
            tokio::time::timeout(wait, StartupLock::acquire(home.path())),
            tokio::time::timeout(wait, StartupLock::acquire(home.path())),
        );
        let lock = match (first, second) {
            (Ok(Ok(lock)), Err(_)) | (Err(_), Ok(Ok(lock))) => lock,
            (first, second) => panic!(
                "expected exactly one owner, got {:?} and {:?}",
                first.map(|result| result.map(|_| ())),
                second.map(|result| result.map(|_| ()))
            ),
        };
        let path = daemon_dir(home.path()).join(STARTUP_FILE);
        let current: StartupRecord =
            serde_json::from_slice(&std::fs::read(&path).expect("startup record"))
                .expect("startup record json");
        assert_eq!(current, lock.record);

        lock.release().await.expect("release startup lock");
    }
