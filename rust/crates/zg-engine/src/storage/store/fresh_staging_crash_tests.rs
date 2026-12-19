use std::{
    fs,
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use super::*;
use crate::{
    domain::{
        Content, Entity, EntityFragment, EntityId, FileIndexStatus, FileRecord, FileSnapshot,
        FragmentId, MaintenanceConfig, Range, SourcePath,
    },
    storage::types::BulkIngestFile,
};

const CHILD_ROOT: &str = "ZG_TEST_FRESH_STAGING_CRASH_ROOT";
const CHILD_TEST: &str =
    "storage::store::fresh_staging_crash_tests::crash_after_fresh_staging_rollover";
const ROW_COUNT: usize = 1_001;

struct CrashWriter(Child);

impl Drop for CrashWriter {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn interrupted_staging_writer(root: &Path) -> ! {
    let storage_path = root.join("staging-index");
    let config = MaintenanceConfig::new(1_000, 0.4, 0.5, 1_000).expect("valid minimum segment cap");
    let store = IndexStore::open_with(
        WorkspaceIndexStorageOptions::ReadWrite {
            storage_path: storage_path.clone(),
            embeddings: vec![fixture_model()],
        },
        StoreMode::BulkIngestion,
        Some(config),
    )
    .expect("open bulk-ingestion store");

    let relative_path = SourcePath::new("rollover.txt").expect("source path");
    let file_id = store
        .resolve_file_ids(&[relative_path.to_path_buf()])
        .expect("reserve file ID")[0];
    let source = FileRecord::new(
        file_id,
        relative_path,
        FileSnapshot {
            size_bytes: 1,
            modified_epoch_ms: None,
            content_hash: Some(crate::utils::sha256(b"fresh staging crash fixture")),
        },
        FileIndexStatus::NotIndexed,
    )
    .expect("file record");
    let mut entities = Vec::with_capacity(ROW_COUNT);
    let mut entries = Vec::with_capacity(ROW_COUNT);
    for ordinal in 0..ROW_COUNT {
        let content = Content::Text(format!("crash fixture document {ordinal}"));
        let entity_id = EntityId::new(source.id(), &content, Range::Full).expect("entity ID");
        let fragment = EntityFragment {
            id: FragmentId::new(&entity_id, 0),
            range: Range::Full,
        };
        entities.push(
            Entity::new(
                entity_id.clone(),
                source.id(),
                Range::Full,
                content,
                None,
                vec![fragment.clone()],
            )
            .expect("entity"),
        );
        entries.push(IndexedFragment {
            model: "fixture/fixture".into(),
            entity_id,
            fragment_id: fragment.id,
            input_fingerprint: String::new(),
            vector: vec![1.0, 0.0, 0.0],
            vector_reused: false,
        });
    }
    let graph = FileGraphResult::default();
    let input = BulkIngestFile {
        file: &source,
        entities: &entities,
        entries: &entries,
        graph: &graph,
    };
    let results = store
        .bulk_ingest_files(&[input])
        .expect("bulk ingest across the configured 1,000-row cap");
    assert_eq!(results.len(), 1);
    assert!(results[0].is_ok(), "bulk ingest: {:?}", results[0]);
    store.force_maintenance().expect("force maintenance pass");
    assert!(storage_path.join(FRESH_STAGING_MARKER).is_file());
    fs::write(root.join("fresh-staging-ready"), b"ready").expect("signal ready");
    // Parent kills this process without running native destructors.
    loop {
        std::thread::park();
    }
}

fn fixture_model() -> crate::domain::model::EmbeddingModelInfo {
    use crate::domain::model::{EmbeddingMetric, EmbeddingModelInfo, ModelInfo};

    EmbeddingModelInfo::new(
        ModelInfo::new(
            "fixture",
            "fixture",
            [
                crate::domain::ContentKind::Text,
                crate::domain::ContentKind::Code,
                crate::domain::ContentKind::Image,
            ],
            32,
        )
        .expect("valid model metadata"),
        3,
        EmbeddingMetric::Cosine,
        None,
        None,
    )
    .expect("valid embedding metadata")
}

#[test]
fn crash_after_fresh_staging_rollover() {
    if let Some(root) = std::env::var_os(CHILD_ROOT) {
        interrupted_staging_writer(Path::new(&root));
    }

    let temporary = tempfile::tempdir().expect("temporary test root");
    let ready = temporary.path().join("fresh-staging-ready");
    let log_path = temporary.path().join("fresh-staging-child.log");
    let log = fs::File::create(&log_path).expect("child output");
    let mut child = CrashWriter(
        Command::new(std::env::current_exe().expect("test executable"))
            .args(["--exact", CHILD_TEST, "--nocapture", "--test-threads=1"])
            .env(CHILD_ROOT, temporary.path())
            .stdin(Stdio::null())
            .stderr(log.try_clone().expect("child error output"))
            .stdout(log)
            .spawn()
            .expect("fresh-staging writer child"),
    );
    let deadline = Instant::now() + Duration::from_secs(120);
    while !ready.exists() {
        assert!(
            child.0.try_wait().expect("child status").is_none() && Instant::now() < deadline,
            "writer did not reach crash checkpoint: {}",
            fs::read_to_string(&log_path).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    child.0.kill().expect("interrupt fresh-staging writer");
    assert!(!child.0.wait().expect("reap writer").success());

    let storage_path = temporary.path().join("staging-index");
    assert!(
        storage_path.join(FRESH_STAGING_MARKER).is_file(),
        "durable fresh-staging marker must survive process death"
    );
    IndexStore::open(WorkspaceIndexStorageOptions::ReadOnly { storage_path })
        .err()
        .expect("read-only open must fail closed for interrupted staging");
}
