use super::super::types::StoragePathFilter;
use super::*;

/// Forces the planner to seal on the next finalize, so maintenance hooks run.
struct SegmentCapGuard;

impl SegmentCapGuard {
    fn new() -> Self {
        set_segment_cap_for_test(1);
        Self
    }
}

impl Drop for SegmentCapGuard {
    fn drop(&mut self) {
        set_segment_cap_for_test(0);
    }
}

struct MaintenanceLeaseBusyGuard;

impl MaintenanceLeaseBusyGuard {
    fn new() -> Self {
        set_maintenance_lease_test_busy(true);
        Self
    }
}

impl Drop for MaintenanceLeaseBusyGuard {
    fn drop(&mut self) {
        set_maintenance_lease_test_busy(false);
    }
}

struct MaintenanceLeaseForceGuard;

impl MaintenanceLeaseForceGuard {
    fn new() -> Self {
        set_maintenance_lease_test_force(true);
        Self
    }
}

impl Drop for MaintenanceLeaseForceGuard {
    fn drop(&mut self) {
        set_maintenance_lease_test_force(false);
    }
}

struct ChildProcessGuard(std::process::Child);

impl Drop for ChildProcessGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

use crate::domain::SourcePath;
use crate::domain::model::EmbeddingMetric;
use crate::domain::{
    CodeMetadata, Content, Entity, EntityFragment, EntityId, EntityMetadata, FileRecord,
    FileSnapshot, FragmentId, Range, SymbolType,
};

static M3_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn m3_test_guard() -> std::sync::MutexGuard<'static, ()> {
    M3_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Test input keeps canonical entities and model outputs separate, as the writer does.
#[derive(Clone)]
struct FixtureEntity {
    entity: Entity,
    model: String,
    vector: Vec<f32>,
    fts_text: String,
}

fn fixture_records(
    fixtures: &[FixtureEntity],
) -> (Vec<Entity>, Vec<super::super::types::IndexedFragment>) {
    let entities = fixtures
        .iter()
        .map(|fixture| fixture.entity.clone())
        .collect();
    let entries =
        fixtures
            .iter()
            .flat_map(|fixture| {
                fixture.entity.fragments().iter().map(|fragment| {
                    super::super::types::IndexedFragment {
                        entity_id: fixture.entity.id().clone(),
                        fragment_id: fragment.id.clone(),
                        model: fixture.model.clone(),
                        vector: fixture.vector.clone(),
                        fts_text: fixture.fts_text.clone(),
                    }
                })
            })
            .collect();
    (entities, entries)
}

impl IndexStore {
    fn replace_fixture_file(
        &self,
        file: &FileRecord,
        fixtures: &[FixtureEntity],
    ) -> EngineResult<()> {
        let (entities, entries) = fixture_records(fixtures);
        self.replace_file(file, &entities, &entries)
    }
}

fn file_at(storage: &IndexStore, path: &str) -> (FileRecord, FixtureEntity) {
    let (file, mut entry) = fixture(None, "template", "orchard", vec![1.0, 0.0, 0.0]);
    let relative_path = SourcePath::new(path).expect("source path");
    let id = storage
        .resolve_file_ids(&[relative_path.to_path_buf()])
        .expect("reserve identity")[0];
    let file = FileRecord::new(
        id,
        relative_path,
        file.snapshot().clone(),
        file.index_status().clone(),
    )
    .expect("file record");
    entry.entity = fixture_entity(
        file.id(),
        entry.entity.content().clone(),
        entry.entity.metadata().cloned(),
    );
    (file, entry)
}

#[test]
fn store_state_lock_wait_telemetry_is_thread_local_and_resettable() {
    let temporary = tempfile::tempdir().expect("workspace");
    let storage = open(temporary.path(), false);
    let _ = IndexStore::take_state_lock_wait_telemetry_for_test();

    storage.list_files().expect("read file catalog");
    let (count, total_ns, max_ns) = IndexStore::take_state_lock_wait_telemetry_for_test();
    assert!(count >= 1);
    assert!(total_ns >= max_ns);

    assert_eq!(
        IndexStore::take_state_lock_wait_telemetry_for_test(),
        (0, 0, 0)
    );
    storage.close().expect("close storage");
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Compare FTS and ANN across the same complete metadata fixture"
)]
fn directory_and_filename_filters_match_both_retrieval_collections() {
    let directory = tempfile::tempdir().expect("workspace");
    let storage = open(directory.path(), false);
    let paths = [
        "main.rs",
        "src/main.rs",
        "src/nested/lib.rs",
        "src/main.ts",
        "src-old/main.rs",
        "docs/readme.md",
        "src/under_score.rs",
        "src/percent%.rs",
        "src/quote'name.rs",
    ];
    let mut files = Vec::new();
    for path in paths {
        let (file, entry) = file_at(&storage, path);
        storage
            .replace_fixture_file(&file, &[entry])
            .expect("indexed fixture");
        files.push(file);
    }
    let src = SourcePath::new("src").expect("path");
    let nested = SourcePath::new("src/nested").expect("path");
    let cases = [
        (
            StoragePathFilter::Directory(src.clone()),
            vec![1, 2, 3, 6, 7, 8],
        ),
        (
            StoragePathFilter::Not(Box::new(StoragePathFilter::Directory(src.clone()))),
            vec![0, 4, 5],
        ),
        (
            StoragePathFilter::Not(Box::new(StoragePathFilter::Or(vec![
                StoragePathFilter::Directory(src.clone()),
                StoragePathFilter::FileNameExact("main.rs".into()),
            ]))),
            vec![5],
        ),
        (
            StoragePathFilter::FileNameExact("main.rs".into()),
            vec![0, 1, 4],
        ),
        (
            StoragePathFilter::FileNamePrefix("main".into()),
            vec![0, 1, 3, 4],
        ),
        (
            StoragePathFilter::FileNameSuffix(".rs".into()),
            vec![0, 1, 2, 4, 6, 7, 8],
        ),
        (
            StoragePathFilter::Not(Box::new(StoragePathFilter::Not(Box::new(
                StoragePathFilter::FileNameSuffix(".md".into()),
            )))),
            vec![5],
        ),
        (StoragePathFilter::FileNamePrefix("under_".into()), vec![6]),
        (
            StoragePathFilter::FileNameExact("quote'name.rs".into()),
            vec![8],
        ),
        (StoragePathFilter::FileNameSuffix("%.rs".into()), vec![7]),
        (
            StoragePathFilter::And(vec![
                StoragePathFilter::Directory(src.clone()),
                StoragePathFilter::FileNameSuffix(".rs".into()),
                StoragePathFilter::Not(Box::new(StoragePathFilter::Directory(nested.clone()))),
            ]),
            vec![1, 6, 7, 8],
        ),
        (
            StoragePathFilter::Or(vec![
                StoragePathFilter::Directory(nested.clone()),
                StoragePathFilter::FileNameSuffix(".md".into()),
            ]),
            vec![2, 5],
        ),
        (StoragePathFilter::None, vec![]),
        (
            StoragePathFilter::Not(Box::new(StoragePathFilter::All)),
            vec![],
        ),
        (
            StoragePathFilter::Not(Box::new(StoragePathFilter::None)),
            (0..files.len()).collect(),
        ),
        (StoragePathFilter::And(vec![]), (0..files.len()).collect()),
        (StoragePathFilter::Or(vec![]), vec![]),
    ];
    for (path, indices) in cases {
        let filter = StorageSearchFilter {
            path: Some(path.clone()),
            ..StorageSearchFilter::default()
        };
        let mut expected = indices
            .into_iter()
            .map(|index| files[index].id())
            .collect::<Vec<_>>();
        expected.sort();
        for hits in [
            storage
                .search_fts("orchard", 20, Some(&filter))
                .expect("FTS"),
            storage
                .search_vector("fixture/fixture-model", &[1.0, 0.0, 0.0], 20, Some(&filter))
                .expect("vector"),
        ] {
            let mut actual = hits.into_iter().map(|hit| hit.file_id).collect::<Vec<_>>();
            actual.sort();
            assert_eq!(actual, expected, "{path:?}");
        }
    }
    storage
        .delete_file(files[2].id())
        .expect("delete nested file");
    let filter = StorageSearchFilter {
        path: Some(StoragePathFilter::Directory(nested.clone())),
        ..StorageSearchFilter::default()
    };
    assert!(
        storage
            .search_vector("fixture/fixture-model", &[1.0, 0.0, 0.0], 20, Some(&filter))
            .expect("no stale vectors")
            .is_empty()
    );
    storage.close().expect("close storage");
    let reader = open(directory.path(), true);
    assert!(
        reader
            .search_vector("fixture/fixture-model", &[1.0, 0.0, 0.0], 20, Some(&filter))
            .expect("reopened filter")
            .is_empty()
    );
    assert!(reader.resolve_file_ids(&[PathBuf::from("new.rs")]).is_err());
    reader.close().expect("close reader");
}

#[test]
fn file_id_reservations_survive_reopen_and_rebuilds_are_independent() {
    let temporary = tempfile::tempdir().expect("workspace");
    let first_home = temporary.path().join("first");
    let second_home = temporary.path().join("second");
    let first = open(&first_home, false);
    let (file, entry) = file_at(&first, "src/main.rs");
    first.replace_fixture_file(&file, &[entry]).expect("write");
    let reserved = first
        .resolve_file_ids(&[PathBuf::from("pending.rs")])
        .expect("reserve")[0];
    first.close().expect("close storage");
    let reopened = open(&first_home, false);
    assert_eq!(
        reopened
            .resolve_file_ids(&[PathBuf::from("src/main.rs")])
            .expect("stored ID"),
        [file.id()]
    );
    // Reservations remain consumed even without a stored file record.
    assert_eq!(
        reopened
            .resolve_file_ids(&[PathBuf::from("different.rs")])
            .expect("new ID"),
        [FileId::new(reserved.get() + 1)]
    );
    reopened.close().expect("close");
    let second = open(&second_home, false);
    assert_eq!(
        second
            .resolve_file_ids(&[PathBuf::from("unrelated.rs")])
            .expect("new generation"),
        [FileId::new(0)]
    );
    second.close().expect("close");
}

#[test]
fn deleting_a_record_releases_its_path_but_never_reuses_a_live_id() {
    let temporary = tempfile::tempdir().expect("workspace");
    let storage = open(temporary.path(), false);
    let (file, entry) = file_at(&storage, "src/main.rs");
    storage
        .replace_fixture_file(&file, &[entry])
        .expect("write");
    storage.delete_file(file.id()).expect("delete");
    let (replacement, entry) = file_at(&storage, "src/main.rs");
    assert_ne!(file.id(), replacement.id());
    storage
        .replace_fixture_file(&replacement, &[entry])
        .expect("replace");
    let (mismatched, entry) = file_at(&storage, "other.rs");
    let mismatched = FileRecord::new(
        mismatched.id(),
        replacement.relative_path().clone(),
        mismatched.snapshot().clone(),
        mismatched.index_status().clone(),
    )
    .expect("file record");
    assert!(storage.replace_fixture_file(&mismatched, &[entry]).is_err());
    storage.close().expect("close storage");
    let reopened = open(temporary.path(), false);
    assert_eq!(
        reopened
            .resolve_file_ids(&[PathBuf::from("src/main.rs")])
            .expect("retained"),
        [replacement.id()]
    );
    assert!(
        reopened
            .resolve_file_ids(&[PathBuf::from("new.rs")])
            .expect("new")[0]
            > replacement.id()
    );
    reopened.close().expect("close");
}

#[test]
fn failed_files_retain_queryable_paths_and_directory_ownership() {
    let temporary = tempfile::tempdir().expect("workspace");
    let storage = open(temporary.path(), false);
    let (file, _) = file_at(&storage, "src/deep/failed.rs");
    let expected = [0, 1];
    storage
        .mark_file_failed(&file, "extraction failed")
        .expect("record failure");
    assert_eq!(
        storage.list_file_paths().expect("paths"),
        [(file.id(), file.relative_path().to_path_buf())]
    );
    storage.close().expect("close storage");

    let path = temporary.path().join("files");
    let mut options = zvec_rust::CollectionOptions::new().expect("options");
    options.set_read_only(true).expect("read only");
    #[cfg(windows)]
    let path = dunce::simplified(&path);
    let files = zvec_rust::Collection::open(path.to_str().expect("native path"), Some(&options))
        .expect("inspect files");
    let mut docs = files.iter_with_options(None, false).expect("iterator");
    let doc = docs.next().expect("failed file").expect("document");
    for key in expected {
        let mut query = zvec_rust::SearchQuery::scalar(2).expect("query");
        query
            .set_filter(&format!("ancestor_directory_ids CONTAIN_ANY ({key})"))
            .expect("directory filter");
        assert_eq!(files.query(&query).expect("directory membership").len(), 1);
    }
    assert_eq!(
        doc.get_string("file_name").expect("file name"),
        Some("failed.rs".into())
    );
    assert!(docs.next().is_none());
}

#[test]
fn query_attributes_follow_replacement_failure_deletion_and_reopen() {
    let temporary = tempfile::tempdir().expect("workspace");
    let storage = open(temporary.path(), false);
    let (mut file, entry) = file_at(&storage, "source.txt");
    file.set_snapshot(FileSnapshot {
        modified_epoch_ms: Some(0),
        ..file.snapshot().clone()
    })
    .expect("file snapshot");
    storage
        .replace_fixture_file(&file, &[entry])
        .expect("write");
    assert_eq!(
        storage.list_file_attributes().expect("attributes"),
        [StoredFileAttributes::from(&file)]
    );

    file.set_snapshot(FileSnapshot {
        modified_epoch_ms: None,
        ..file.snapshot().clone()
    })
    .expect("file snapshot");
    storage
        .mark_file_failed(&file, "extractor failed")
        .expect("replace with failed record");
    assert_eq!(
        storage.list_file_attributes().expect("updated attributes"),
        [StoredFileAttributes::from(&file)]
    );
    storage.close().expect("close storage");

    let reopened = open(temporary.path(), false);
    assert_eq!(
        reopened
            .list_file_attributes()
            .expect("persisted attributes"),
        [StoredFileAttributes::from(&file)]
    );
    reopened.delete_file(file.id()).expect("delete");
    assert!(
        reopened
            .list_file_attributes()
            .expect("deleted attributes")
            .is_empty()
    );
    reopened.close().expect("close");
}

fn schema() -> EmbeddingModelInfo {
    EmbeddingModelInfo::new(
        crate::domain::model::ModelInfo::new(
            "fixture".to_owned(),
            "fixture-model".to_owned(),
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
fn stored_model_info_preserves_metadata_and_only_checks_index_fields() {
    let directory = tempfile::tempdir().expect("fixture directory");
    let home = directory.path();
    let original = EmbeddingModelInfo::new(
        schema().model().clone(),
        3,
        EmbeddingMetric::DotProduct,
        Some(8192),
        Some(1_048_576),
    )
    .expect("model");
    IndexStore::open(WorkspaceIndexStorageOptions::ReadWrite {
        storage_path: home.to_owned(),
        embeddings: vec![original.clone()],
    })
    .expect("create index")
    .close()
    .expect("close index");
    let descriptor = home.join("schema.json");
    let persisted = fs::read(&descriptor).expect("read descriptor");
    let record: serde_json::Value = serde_json::from_slice(&persisted).expect("descriptor JSON");
    assert_eq!(
        record,
        serde_json::json!({"path_encoding": "components", "embeddings": [original]})
    );
    assert_eq!(
        read_json::<SchemaRecord>(&descriptor)
            .expect("read model info")
            .embeddings()
            .expect("valid model info"),
        vec![original.clone()]
    );

    let current = EmbeddingModelInfo::new(
        crate::domain::model::ModelInfo::new(
            "fixture",
            "fixture-model",
            original.model().content_kinds().iter().copied(),
            64,
        )
        .expect("model"),
        3,
        EmbeddingMetric::DotProduct,
        Some(4096),
        None,
    )
    .expect("embedding");

    IndexStore::open(WorkspaceIndexStorageOptions::ReadWrite {
        storage_path: home.to_owned(),
        embeddings: vec![current.clone()],
    })
    .expect("runtime metadata changes do not invalidate an index")
    .close()
    .expect("close reused index");

    for (field, value) in [
        ("provider", serde_json::json!("other")),
        ("name", serde_json::json!("other")),
        ("dimension", serde_json::json!(4)),
        ("metric", serde_json::json!("cosine")),
    ] {
        let mut data = serde_json::to_value(&current).expect("metadata");
        if matches!(field, "provider" | "name") {
            data["model"][field] = value;
        } else {
            data[field] = value;
        }
        let changed = serde_json::from_value(data).expect("valid model metadata");
        let error = IndexStore::open(WorkspaceIndexStorageOptions::ReadWrite {
            storage_path: home.to_owned(),
            embeddings: vec![changed],
        })
        .err()
        .expect("index fields must match");
        assert!(
            error.message().contains("rebuild the index")
                || error
                    .help()
                    .is_some_and(|help| help.contains("zg --index --rebuild")),
            "{field}"
        );
    }
    assert_eq!(
        fs::read(descriptor).expect("unchanged descriptor"),
        persisted
    );
}

#[test]
fn rejects_corrupt_embedding_limits_before_opening_native_storage() {
    let directory = tempfile::tempdir().expect("fixture directory");
    let path = directory.path();
    for field in ["maxBatchSize", "maxInputTokens", "maxImageBytes"] {
        let mut record =
            serde_json::to_value(SchemaRecord::new(&[schema()])).expect("descriptor JSON");
        if field == "maxBatchSize" {
            record["embeddings"][0]["model"][field] = serde_json::json!(0);
        } else {
            record["embeddings"][0][field] = serde_json::json!(0);
        }
        fs::write(
            path.join("schema.json"),
            serde_json::to_vec(&record).expect("encode descriptor"),
        )
        .expect("write corrupt descriptor");
        for options in [
            WorkspaceIndexStorageOptions::ReadOnly {
                storage_path: directory.path().to_owned(),
            },
            WorkspaceIndexStorageOptions::ReadWrite {
                storage_path: directory.path().to_owned(),
                embeddings: vec![schema()],
            },
        ] {
            let error = IndexStore::open(options).err().expect("corrupt metadata");
            assert_eq!(error.code(), EngineError::STORAGE_FAILURE);
            assert!(error.message().contains("schema.json"));
        }
    }
    assert_eq!(fs::read_dir(path).expect("storage files").count(), 2);
}

#[test]
fn initializes_schema_only_in_empty_storage() {
    let directory = tempfile::tempdir().expect("fixture directory");
    let path = directory.path();
    open(directory.path(), false)
        .close()
        .expect("initialize empty storage");
    assert!(path.join("schema.json").is_file());
    open(directory.path(), true)
        .close()
        .expect("reopen initialized storage");
}

#[test]
fn rejects_existing_collections_without_schema_before_opening_them() {
    for collection in ["files", "directories", "entities", "fragments_existing"] {
        let directory = tempfile::tempdir().expect("fixture directory");
        let path = directory.path();
        let collection_path = path.join(collection);
        fs::create_dir_all(&collection_path).expect("existing collection");
        let marker = collection_path.join("preserved");
        fs::write(&marker, "existing data").expect("existing collection data");
        for options in [
            WorkspaceIndexStorageOptions::ReadOnly {
                storage_path: directory.path().to_owned(),
            },
            WorkspaceIndexStorageOptions::ReadWrite {
                storage_path: directory.path().to_owned(),
                embeddings: vec![schema()],
            },
        ] {
            let error = IndexStore::open(options)
                .err()
                .expect("missing schema must reject existing storage");
            assert_eq!(error.code(), EngineError::STORAGE_FAILURE);
            assert!(error.message().contains("missing its schema"));
            assert!(error.message().contains("rebuild the index"));
            assert!(!path.join("schema.json").exists());
            assert_eq!(
                fs::read_to_string(&marker).expect("preserved data"),
                "existing data"
            );
        }
    }
}

fn open(path: &Path, read_only: bool) -> IndexStore {
    let options = if read_only {
        WorkspaceIndexStorageOptions::ReadOnly {
            storage_path: path.to_owned(),
        }
    } else {
        WorkspaceIndexStorageOptions::ReadWrite {
            storage_path: path.to_owned(),
            embeddings: vec![schema()],
        }
    };
    IndexStore::open(options).expect("open real zvec storage")
}

fn fixture(
    storage: Option<&IndexStore>,
    name: &str,
    text: &str,
    vector: Vec<f32>,
) -> (FileRecord, FixtureEntity) {
    let relative_path = crate::domain::SourcePath::new(format!("{name}.txt")).expect("source path");
    let id = storage.map_or_else(
        || FileId::new(1),
        |storage| {
            storage
                .resolve_file_ids(&[relative_path.to_path_buf()])
                .expect("reserve file ID")[0]
        },
    );
    let file = FileRecord::new(
        id,
        relative_path,
        FileSnapshot {
            size_bytes: text.len() as u64,
            modified_epoch_ms: Some(1),
            content_hash: Some(crate::utils::sha256_hex(text.as_bytes())),
        },
        FileIndexStatus::NotIndexed,
    )
    .expect("file record");
    let content = Content::Text(text.to_owned());
    let entry = FixtureEntity {
        fts_text: format!("quoted'\\name\0suffix\n{text}\n"),
        model: "fixture/fixture-model".into(),
        entity: fixture_entity(
            id,
            content,
            Some(EntityMetadata::Code(CodeMetadata {
                symbol_type: Some(SymbolType::Function),
                symbol_name: Some("quoted'\\name\0suffix".to_owned()),
                scope: None,
                signature: None,
                visibility: None,
                language: None,
                documentation: None,
            })),
        ),
        vector,
    };
    (file, entry)
}

fn fixture_entity(file_id: FileId, content: Content, metadata: Option<EntityMetadata>) -> Entity {
    let id = EntityId::new(file_id, &content, Range::Full).expect("entity id");
    let fragment = EntityFragment {
        id: FragmentId::new(&id, 0),
        range: Range::Full,
    };
    Entity::new(id, file_id, Range::Full, content, metadata, vec![fragment]).expect("valid entity")
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "Keep the storage lifecycle in execution order"
)]
fn persists_filters_and_replaces_complete_files() {
    let directory = tempfile::tempdir().expect("fixture directory");
    let home = directory.path();
    let storage = open(home, false);
    let (first, entry) = fixture(
        Some(&storage),
        "first",
        "orchard\0苹果 数据库",
        vec![1.0, 0.0, 0.0],
    );
    let (second, other) = fixture(
        Some(&storage),
        "second",
        "orchard vineyard",
        vec![0.0, 1.0, 0.0],
    );
    storage
        .replace_fixture_file(&first, std::slice::from_ref(&entry))
        .expect("first file");
    storage
        .replace_fixture_file(&second, &[other])
        .expect("second file");

    let filter = StorageSearchFilter {
        path: None,
        file_ids: Some(vec![first.id()]),
        entity_ids: Some(vec![entry.entity.id().clone()]),
        symbol_names: Some(vec!["quoted'\\name\0suffix".to_owned()]),
        symbol_types: Some(vec![SymbolType::Function]),
    };
    for query in ["orchard", "数据库", "orchard\0"] {
        let hits = storage
            .search_fts(query, 10, Some(&filter))
            .expect("filtered FTS");
        assert_eq!(hits.len(), 1);
        let loaded = storage.load_search_hits(&hits).expect("FTS result details");
        assert_eq!(
            loaded.fragments[&hits[0].document_id],
            entry.entity.fragments()[0]
        );
    }
    let hits = storage
        .search_vector("fixture/fixture-model", &[1.0, 0.0, 0.0], 10, Some(&filter))
        .expect("filtered ANN");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].file_id, first.id());
    let loaded = storage.load_search_hits(&hits).expect("ANN result details");
    let stored = &loaded.entities[&hits[0].entity_id];
    assert_eq!(stored.file.snapshot(), first.snapshot());
    assert!(stored.file.index_status().is_indexed());
    let ranked = storage
        .search_vector("fixture/fixture-model", &[1.0, 0.0, 0.0], 10, None)
        .expect("ranked ANN");
    assert_eq!(ranked.len(), 2);
    let loaded = storage
        .load_search_hits(&ranked)
        .expect("ranked result details");
    assert_eq!(
        loaded.fragments[&ranked[0].document_id],
        entry.entity.fragments()[0]
    );
    for rejected in [
        StorageSearchFilter {
            file_ids: Some(vec![second.id()]),
            ..filter.clone()
        },
        StorageSearchFilter {
            entity_ids: Some(vec![
                EntityId::new(first.id(), &Content::Text("missing".into()), Range::Full)
                    .expect("entity id"),
            ]),
            ..filter.clone()
        },
        StorageSearchFilter {
            symbol_names: Some(vec!["quoted'\\name suffix".to_owned()]),
            ..filter.clone()
        },
        StorageSearchFilter {
            symbol_types: Some(vec![SymbolType::Value]),
            ..filter.clone()
        },
    ] {
        assert!(
            storage
                .search_fts("orchard", 10, Some(&rejected))
                .expect("FTS exclusion")
                .is_empty()
        );
        assert!(
            storage
                .search_vector(
                    "fixture/fixture-model",
                    &[1.0, 0.0, 0.0],
                    10,
                    Some(&rejected)
                )
                .expect("ANN exclusion")
                .is_empty()
        );
    }
    assert_eq!(loaded.entities[entry.entity.id()].entity, entry.entity);
    let empty = StorageSearchFilter {
        file_ids: Some(Vec::new()),
        ..StorageSearchFilter::default()
    };
    assert!(
        storage
            .search_fts("orchard", 10, Some(&empty))
            .expect("empty filter")
            .is_empty()
    );
    assert!(
        storage
            .search_vector("fixture/fixture-model", &[1.0, 0.0, 0.0], 10, Some(&empty))
            .expect("empty filter")
            .is_empty()
    );

    storage
        .mark_file_failed(&first, "fixture extraction error")
        .expect("mark failed");
    assert!(
        storage
            .search_fts("数据库", 10, None)
            .expect("old content removed")
            .is_empty()
    );
    assert!(
        storage
            .search_vector("fixture/fixture-model", &entry.vector, 10, Some(&filter))
            .expect("old vector removed")
            .is_empty()
    );
    assert_eq!(
        storage.list_files().expect("files")[0]
            .index_status()
            .error(),
        Some("fixture extraction error")
    );
    storage
        .replace_fixture_file(&first, &[entry])
        .expect("retry failed file");
    storage.delete_file(second.id()).expect("delete file");
    storage.close().expect("close writer");
    assert_eq!(
        storage.list_files().expect_err("closed lease").code(),
        EngineError::RESOURCE_CLOSED
    );
    let reader = open(home, true);
    assert_eq!(reader.list_files().expect("reopened files").len(), 1);
    assert_eq!(
        reader
            .search_fts("数据库", 10, None)
            .expect("reopened FTS")
            .len(),
        1
    );
    assert_eq!(
        reader
            .search_vector("fixture/fixture-model", &[1.0, 0.0, 0.0], 10, None)
            .expect("reopened ANN")
            .len(),
        1
    );
    assert!(reader.delete_file(first.id()).is_err());
    let second_reader = open(home, true);
    reader.close().expect("close one reader");
    assert_eq!(
        second_reader
            .list_files()
            .expect("other lease survives")
            .len(),
        1
    );
    assert!(IndexStore::delete(home).is_err());
    second_reader.close().expect("close other reader");
    IndexStore::delete(home).expect("drop storage");
    assert!(!directory_exists(home).expect("absence"));
}

#[test]
fn deletion_rejects_an_external_storage_lock_and_succeeds_after_release() {
    let directory = tempfile::tempdir().expect("workspace");
    let home = directory.path().join("index");
    fs::create_dir(&home).expect("index directory");
    let record = home.join("record");
    fs::write(&record, b"preserve while locked").expect("stored record");

    let reader = acquire_storage_lock(&home, true).expect("external reader lock");
    let error = IndexStore::delete(&home).expect_err("active reader prevents deletion");
    assert_eq!(error.code(), EngineError::RESOURCE_BUSY);
    assert_eq!(
        fs::read(&record).expect("preserved record"),
        b"preserve while locked"
    );
    drop(reader);

    IndexStore::delete(&home).expect("delete closed storage");
    assert!(!home.exists());
    IndexStore::delete(&home).expect("deletion is idempotent");
}

#[test]
fn close_preserves_failure_status() {
    let directory = tempfile::tempdir().expect("fixture directory");
    let home = directory.path();
    let storage = open(home, false);
    let (file, entry) = fixture(Some(&storage), "source", "orchard", vec![1.0, 0.0, 0.0]);
    let (failed, _) = fixture(Some(&storage), "failed", "unreadable", vec![0.0, 1.0, 0.0]);
    storage
        .replace_fixture_file(&file, &[entry])
        .expect("small write");
    storage
        .mark_file_failed(&failed, "fixture failure")
        .expect("failed source");
    storage.close().expect("close storage");
    storage.close().expect("close is idempotent");
    drop(storage);

    let reader = open(home, true);
    assert_eq!(
        reader
            .search_fts("orchard", 10, None)
            .expect("finalized source")
            .len(),
        1
    );
    let files = reader.list_files().expect("finalized file status");
    let stored = files
        .iter()
        .find(|file| file.id() == failed.id())
        .expect("failed source remains");
    let status = stored.index_status();
    assert_eq!(status.error(), Some("fixture failure"));
    assert_eq!(status.indexed_epoch_ms(), None);
    reader.close().expect("close reader");
}

#[test]
fn failed_write_invalidates_storage_trust_before_running() {
    let directory = tempfile::tempdir().expect("fixture directory");
    let home = directory.path().join("index");
    let storage = open(&home, false);
    crate::storage::health::write(&home).expect("seed verified trust record");
    assert!(crate::storage::health::trusted(&home));

    let error = storage
        .write(|_| {
            Err::<(), _>(EngineError::storage_failure(
                "injected partial-write failure",
            ))
        })
        .expect_err("injected write failure");
    assert_eq!(error.code(), EngineError::STORAGE_FAILURE);
    assert!(crate::storage::health::read(&home).is_none());

    storage.close().expect("close storage");
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "verify invalid writes leave the same writer usable"
)]
fn rejects_invalid_writes_without_poisoning_storage() {
    let directory = tempfile::tempdir().expect("fixture directory");
    let home = directory.path();
    let storage = open(home, false);
    let (file, mut entry) = fixture(
        Some(&storage),
        "source",
        "healthy document",
        vec![1.0, 0.0, 0.0],
    );
    for invalid in [vec![1.0], vec![f32::NAN, 0.0, 0.0]] {
        entry.vector = invalid;
        assert_eq!(
            storage
                .replace_fixture_file(&file, std::slice::from_ref(&entry))
                .expect_err("invalid vector")
                .code(),
            EngineError::INVALID_ARGUMENT
        );
        assert!(
            storage
                .list_files()
                .expect("storage still usable")
                .is_empty()
        );
    }
    entry.vector = vec![1.0, 0.0, 0.0];
    storage
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("valid write after rejections");
    let healthy_files = storage.list_files().expect("healthy file records");
    entry.vector = vec![1.0];
    assert_eq!(
        storage
            .replace_fixture_file(&file, &[entry])
            .expect_err("invalid replacement of source")
            .code(),
        EngineError::INVALID_ARGUMENT
    );
    assert_eq!(
        storage.list_files().expect("preserved file records"),
        healthy_files
    );
    assert_eq!(
        storage
            .search_fts("healthy", 10, None)
            .expect("invalid input leaves accepted writes readable")
            .len(),
        1
    );
    assert!(
        IndexStore::open(WorkspaceIndexStorageOptions::ReadOnly {
            storage_path: home.to_owned(),
        })
        .is_err(),
        "readers cannot open during a writer lease"
    );
    storage.close().expect("close writer");
    let mut incompatible = schema();
    {
        let mut metadata = serde_json::to_value(&incompatible).expect("model metadata");
        metadata["dimension"] = serde_json::json!(4);
        incompatible = serde_json::from_value(metadata).expect("valid model metadata");
    }
    assert!(
        IndexStore::open(WorkspaceIndexStorageOptions::ReadWrite {
            storage_path: home.to_owned(),
            embeddings: vec![incompatible],
        })
        .is_err()
    );
    let storage = open(home, false);
    assert_eq!(
        storage
            .list_files()
            .expect("schema rejection preserved index")
            .len(),
        1
    );
    storage.close().expect("close writer");
}

#[test]
fn persists_zero_cosine_vector_without_failing_its_file() {
    let directory = tempfile::tempdir().expect("fixture directory");
    let writer = open(directory.path(), false);
    let (file, entry) = fixture(
        Some(&writer),
        "zero",
        "hexadecimal shading data",
        vec![0.0, 0.0, 0.0],
    );
    writer
        .replace_fixture_file(&file, &[entry])
        .expect("zvec accepts a zero vector");
    writer.close().expect("persist zero vector");

    let reader = open(directory.path(), true);
    let files = reader.list_files().expect("read indexed file");
    assert_eq!(files.len(), 1);
    assert!(files[0].index_status().is_indexed());
    assert_eq!(
        reader
            .search_fts("hexadecimal", 10, None)
            .expect("search text from zero-vector fragment")
            .len(),
        1
    );
    reader.close().expect("close reader");
}

#[test]
fn invalid_file_states_and_owners_leave_storage_unchanged() {
    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = open(directory.path(), false);
    let (file, entry) = fixture(
        Some(&storage),
        "state",
        "source content",
        vec![1.0, 0.0, 0.0],
    );
    let mut unread = file.clone();
    unread
        .set_snapshot(FileSnapshot {
            content_hash: None,
            ..unread.snapshot().clone()
        })
        .expect("unread file snapshot");
    assert!(
        storage
            .replace_fixture_file(&unread, std::slice::from_ref(&entry))
            .is_err()
    );
    let other = FileRecord::new(
        FileId::new(99),
        file.relative_path().clone(),
        file.snapshot().clone(),
        file.index_status().clone(),
    )
    .expect("file record");
    assert!(
        storage
            .replace_fixture_file(&other, std::slice::from_ref(&entry))
            .is_err()
    );
    let mut duplicate_entity = entry.clone();
    duplicate_entity.entity = Entity::new(
        entry.entity.id().clone(),
        entry.entity.file_id(),
        entry.entity.source_range(),
        entry.entity.content().clone(),
        entry.entity.metadata().cloned(),
        vec![EntityFragment {
            id: FragmentId::new(entry.entity.id(), 1),
            range: Range::Full,
        }],
    )
    .expect("valid entity with duplicate ID");
    let mut duplicate_fragment = entry.clone();
    duplicate_fragment.entity = Entity::new(
        EntityId::new(file.id(), &Content::Text("other".into()), Range::Full).expect("entity id"),
        entry.entity.file_id(),
        entry.entity.source_range(),
        entry.entity.content().clone(),
        entry.entity.metadata().cloned(),
        entry.entity.fragments().to_vec(),
    )
    .expect("valid entity with duplicate fragment ID");
    for (duplicate, expected_error) in [
        (duplicate_entity, "duplicate entity id"),
        (duplicate_fragment, "duplicate fragment id"),
    ] {
        let error = storage
            .replace_fixture_file(&file, &[entry.clone(), duplicate])
            .expect_err("canonical IDs must be unique across the batch");
        assert_eq!(error.message(), expected_error);
    }
    let (entities, entries) = fixture_records(std::slice::from_ref(&entry));
    let mut wrong_owner = entries[0].clone();
    wrong_owner.entity_id =
        EntityId::new(file.id(), &Content::Text("unrelated".into()), Range::Full)
            .expect("entity id");
    let mut unknown_fragment = entries[0].clone();
    unknown_fragment.fragment_id = FragmentId::new(entry.entity.id(), 1);
    for invalid in [
        vec![],
        vec![entries[0].clone(), entries[0].clone()],
        vec![wrong_owner],
        vec![unknown_fragment],
    ] {
        assert!(
            storage.replace_file(&file, &entities, &invalid).is_err(),
            "every canonical fragment requires exactly one projection of its owner"
        );
    }
    assert!(storage.list_files().expect("no partial records").is_empty());
    storage
        .replace_fixture_file(&file, &[])
        .expect("successful empty extraction");
    storage.close().expect("close empty storage");
    let reader = open(directory.path(), true);
    let files = reader.list_files().expect("read empty indexed source");
    assert_eq!(files.len(), 1);
    assert!(files[0].index_status().is_indexed());
    assert_eq!(files[0].index_status().entity_count(), 0);
    assert_eq!(files[0].snapshot(), file.snapshot());
    reader.close().expect("close reader");
}

#[test]
fn writes_fragments_across_native_batch_boundaries() {
    let directory = tempfile::tempdir().expect("fixture directory");
    let home = directory.path();
    let storage = open(home, false);
    let (file, prototype) = fixture(Some(&storage), "batch", "harvest", vec![1.0, 0.0, 0.0]);
    let entries = (0..1025)
        .map(|index| {
            let entity = fixture_entity(
                file.id(),
                Content::Text(format!("harvest {index}")),
                prototype.entity.metadata().cloned(),
            );
            FixtureEntity {
                model: "fixture/fixture-model".into(),
                entity,
                vector: prototype.vector.clone(),
                fts_text: prototype.fts_text.clone(),
            }
        })
        .collect::<Vec<_>>();
    storage
        .replace_fixture_file(&file, &entries)
        .expect("batched write");
    let last = entries.last().expect("last batch entry");
    let filter = StorageSearchFilter {
        entity_ids: Some(vec![last.entity.id().clone()]),
        ..StorageSearchFilter::default()
    };
    assert_eq!(
        storage
            .search_fts("harvest", 1030, None)
            .expect("all batches")
            .len(),
        entries.len()
    );
    let hits = storage
        .search_vector(
            "fixture/fixture-model",
            &prototype.vector,
            10,
            Some(&filter),
        )
        .expect("last batch ANN");
    assert_eq!(hits.len(), 1);
    let loaded = storage
        .load_search_hits(&hits)
        .expect("last batch result details");
    assert_eq!(
        loaded.fragments[&hits[0].document_id],
        last.entity.fragments()[0]
    );
    storage
        .replace_fixture_file(&file, &[])
        .expect("replace with empty file");
    assert!(
        storage
            .search_fts("harvest", 10, None)
            .expect("no stale fragments")
            .is_empty()
    );
    assert!(
        storage
            .search_vector(
                "fixture/fixture-model",
                &prototype.vector,
                10,
                Some(&filter)
            )
            .expect("no stale vector")
            .is_empty()
    );
    storage.close().expect("close storage");
}

#[cfg(unix)]
#[test]
fn reopened_readers_detect_non_unicode_names_without_loading_the_allocation_cache() {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};
    let temporary = tempfile::tempdir().expect("workspace");
    let storage = open(temporary.path(), false);
    let (file, _) = fixture(None, "native", "source", vec![1.0, 0.0, 0.0]);
    let relative_path =
        SourcePath::new(OsString::from_vec(b"src/\xff.rs".to_vec())).expect("native path");
    let id = storage
        .resolve_file_ids(&[relative_path.to_path_buf()])
        .expect("ID")[0];
    let file = FileRecord::new(
        id,
        relative_path,
        file.snapshot().clone(),
        file.index_status().clone(),
    )
    .expect("file record");
    storage
        .mark_file_failed(&file, "fixture")
        .expect("file record");
    assert!(storage.has_non_unicode_file_names().expect("writer"));
    storage.close().expect("close storage");
    let reader = open(temporary.path(), true);
    assert!(reader.has_non_unicode_file_names().expect("reader"));
    reader.close().expect("close");
    let writer = open(temporary.path(), false);
    writer.delete_file(file.id()).expect("delete");
    writer.close().expect("close storage");
    let reader = open(temporary.path(), true);
    assert!(!reader.has_non_unicode_file_names().expect("empty reader"));
    reader.close().expect("close");
}

#[test]
fn directory_collection_preserves_membership_after_reopen_and_replacement() {
    let home = tempfile::tempdir().expect("workspace");
    let storage = open(home.path(), false);
    let (file, entry) = file_at(&storage, "src/nested/file.rs");
    storage
        .replace_fixture_file(&file, &[entry])
        .expect("indexed source");
    storage.close().expect("close storage");
    assert!(home.path().join("directories").is_dir());
    let filter = StorageSearchFilter {
        path: Some(StoragePathFilter::Directory(
            crate::domain::SourcePath::new("src").expect("path"),
        )),
        ..StorageSearchFilter::default()
    };
    let reader = open(home.path(), true);
    assert_eq!(
        reader
            .search_fts("orchard", 10, Some(&filter))
            .expect("directory query")
            .len(),
        1
    );
    reader.close().expect("close reader");
    let writer = open(home.path(), false);
    let (_, entry) = file_at(&writer, "src/nested/file.rs");
    writer
        .replace_fixture_file(&file, &[entry])
        .expect("reindex source");
    writer.close().expect("close recovered storage");
    let reader = open(home.path(), true);
    assert_eq!(
        reader
            .search_fts("orchard", 10, Some(&filter))
            .expect("recovered directory query")
            .len(),
        1
    );
    reader.close().expect("close reader");
}

fn multi_model_schema() -> Vec<EmbeddingModelInfo> {
    let text = schema();
    let mut vision = schema();
    {
        let mut metadata = serde_json::to_value(&vision).expect("model metadata");
        metadata["model"]["name"] = serde_json::json!("vision");
        vision = serde_json::from_value(metadata).expect("valid model metadata");
    }
    {
        let mut metadata = serde_json::to_value(&vision).expect("model metadata");
        metadata["dimension"] = serde_json::json!(2);
        vision = serde_json::from_value(metadata).expect("valid model metadata");
    }
    vec![text, vision]
}

fn open_multi_model(path: &Path) -> IndexStore {
    IndexStore::open(WorkspaceIndexStorageOptions::ReadWrite {
        storage_path: path.to_owned(),
        embeddings: multi_model_schema(),
    })
    .expect("multi-model storage")
}

fn multi_model_file(storage: &IndexStore) -> (FileRecord, Vec<FixtureEntity>) {
    let (file, text) = fixture(
        Some(storage),
        "nested/mixed",
        "orchard text",
        vec![1.0, 0.0, 0.0],
    );
    let mut image = text.clone();
    image.model = "fixture/vision".into();
    image.vector = vec![0.0, 1.0];
    let content = Content::Image(
        crate::domain::ImageContent::new(vec![1, 2, 3], crate::domain::FileFormat::Png)
            .expect("image"),
    );
    image.entity = fixture_entity(file.id(), content, image.entity.metadata().cloned());
    image.fts_text = "quoted'\\name\0suffix\n[image:png]\n".into();
    (file, vec![text, image])
}

fn vector_index_completeness(storage: &IndexStore, model: &str) -> f32 {
    storage
        .read(|state| {
            let stats = state
                .fragments
                .collection(model)?
                .stats()
                .expect("native index statistics");
            assert_eq!(stats.indexes.len(), 1);
            Ok(stats.indexes[0].completeness)
        })
        .expect("vector index completeness")
}

#[test]
fn committed_rows_are_searchable_before_optimize_and_optimize_preserves_results() {
    let directory = tempfile::tempdir().expect("workspace");
    let storage = open(directory.path(), false);
    let (file, entry) = fixture(
        Some(&storage),
        "unoptimized",
        "orchard unoptimized",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("write file");
    let model = entry.model.clone();
    let fts_before = storage
        .search_fts("orchard", 10, None)
        .expect("FTS before optimize");
    assert_eq!(fts_before.len(), 1);
    assert_eq!(fts_before[0].entity_id, entry.entity.id().clone());
    let vector_before = storage
        .search_vector(&model, &[1.0, 0.0, 0.0], 10, None)
        .expect("vector before optimize");
    assert_eq!(vector_before.len(), 1);
    assert_eq!(vector_before[0].entity_id, entry.entity.id().clone());
    let completeness_before = vector_index_completeness(&storage, &model);

    storage.finalize_writes().expect("optimize");
    let fts_after = storage
        .search_fts("orchard", 10, None)
        .expect("FTS after optimize");
    let vector_after = storage
        .search_vector(&model, &[1.0, 0.0, 0.0], 10, None)
        .expect("vector after optimize");
    let completeness_after = vector_index_completeness(&storage, &model);
    assert_eq!(
        fts_after
            .iter()
            .map(|hit| &hit.entity_id)
            .collect::<Vec<_>>(),
        fts_before
            .iter()
            .map(|hit| &hit.entity_id)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        vector_after
            .iter()
            .map(|hit| &hit.entity_id)
            .collect::<Vec<_>>(),
        vector_before
            .iter()
            .map(|hit| &hit.entity_id)
            .collect::<Vec<_>>()
    );
    // This test records native visibility, not a promise that every future
    // native version reaches full ANN completeness before optimize.
    assert!(
        completeness_after >= completeness_before,
        "optimize must not reduce ANN completeness ({completeness_before} -> {completeness_after})"
    );
    storage.close().expect("close");
}

#[test]
fn parallel_optimization_joins_every_collection_after_success_or_failure() {
    use std::sync::{
        Barrier,
        atomic::{AtomicUsize, Ordering},
    };

    for fail in [false, true] {
        let started = Barrier::new(4);
        let completed = AtomicUsize::new(0);
        let optimize = |index| {
            started.wait();
            completed.fetch_add(1, Ordering::SeqCst);
            if fail && index == 0 {
                Err(EngineError::storage_failure("injected optimize failure"))
            } else {
                Ok(())
            }
        };
        let result =
            optimize_collections([&|| optimize(0), &|| optimize(1), &|| optimize(2), &|| {
                optimize(3)
            }]);
        assert_eq!(completed.load(Ordering::SeqCst), 4);
        if fail {
            assert!(
                result
                    .expect_err("optimize failure")
                    .message()
                    .contains("injected")
            );
        } else {
            result.expect("all collections optimized");
        }
    }
}

#[test]
fn partial_optimization_is_retried_on_the_same_store_and_after_reopening() {
    for reopen in [false, true] {
        let home = tempfile::tempdir().expect("workspace");
        let writer = open(home.path(), false);
        let (file, entry) = fixture(Some(&writer), "source", "orchard", vec![1.0, 0.0, 0.0]);
        writer.replace_fixture_file(&file, &[entry]).expect("file");
        writer.close().expect("flush without optimizing");

        let writer = open(home.path(), false);
        assert!(vector_index_completeness(&writer, "fixture/fixture-model") < 1.0);
        let error = writer
            .finalize_writes_with(|state| {
                optimize_collections([
                    &|| state.directories.optimize(),
                    &|| state.entities.optimize(),
                    &|| {
                        Err(EngineError::storage_failure(
                            "injected files optimize failure",
                        ))
                    },
                    &|| state.fragments.optimize(),
                ])
            })
            .expect_err("one collection failed");
        assert!(error.message().contains("injected"));
        assert!(vector_index_completeness(&writer, "fixture/fixture-model") >= 1.0);

        let writer = if reopen {
            writer.close().expect("close after partial failure");
            open(home.path(), false)
        } else {
            writer
        };
        let mut retried = false;
        writer
            .finalize_writes_with(|state| {
                retried = true;
                optimize_collections([
                    &|| state.directories.optimize(),
                    &|| state.entities.optimize(),
                    &|| state.files.optimize(),
                    &|| state.fragments.optimize(),
                ])
            })
            .expect("retry partial optimization");
        assert!(retried, "retry skipped (reopen={reopen})");
        writer.close().expect("close after success");

        let writer = open(home.path(), false);
        writer
            .finalize_writes_with(|_| panic!("successful optimization must not repeat"))
            .expect("completed optimization survives reopening");
        assert_eq!(
            writer.search_fts("orchard", 10, None).expect("FTS").len(),
            1
        );
        writer.close().expect("close verified store");
    }
}

#[test]
fn finalization_builds_every_model_index_in_reopened_flush_only_storage() {
    let _guard = m3_test_guard();
    let home = tempfile::tempdir().expect("workspace");
    let _cap = SegmentCapGuard::new();
    let writer = open_multi_model(home.path());
    let (file, entries) = multi_model_file(&writer);
    writer
        .replace_fixture_file(&file, &entries)
        .expect("complete file");
    writer.close().expect("flush without optimizing");

    let writer = open_multi_model(home.path());
    for entry in &entries {
        assert!(vector_index_completeness(&writer, &entry.model) < 1.0);
    }
    writer.finalize_writes().expect("finish existing indexes");
    writer.finalize_writes().expect("unchanged finalization");
    writer.close().expect("close optimized writer");

    let reader = open(home.path(), true);
    for entry in &entries {
        assert!(vector_index_completeness(&reader, &entry.model) >= 1.0);
        let hits = reader
            .search_vector(&entry.model, &entry.vector, 10, None)
            .expect("optimized model retrieval");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].document_id, entry.entity.fragments()[0].id.as_str());
    }
    assert_eq!(reader.search_fts("name", 10, None).expect("FTS").len(), 2);
    reader.close().expect("close reader");
}

#[test]
fn finalization_preserves_replacements_and_deletions_after_reopen() {
    let _guard = m3_test_guard();
    let home = tempfile::tempdir().expect("workspace");
    let _cap = SegmentCapGuard::new();
    let writer = open(home.path(), false);
    let (first, entry) = fixture(Some(&writer), "first", "orchard", vec![1.0, 0.0, 0.0]);
    let (second, other) = fixture(Some(&writer), "second", "vineyard", vec![0.0, 1.0, 0.0]);
    writer
        .replace_fixture_file(&first, &[entry])
        .expect("first");
    writer
        .replace_fixture_file(&second, &[other])
        .expect("second");
    writer.finalize_writes().expect("build initial indexes");
    let (replacement, entry) = fixture(Some(&writer), "first", "meadow", vec![0.0, 0.0, 1.0]);
    writer
        .replace_fixture_file(&replacement, &[entry])
        .expect("replacement");
    writer.delete_file(second.id()).expect("deletion");
    writer.finalize_writes().expect("optimize changed indexes");
    writer.close().expect("close writer");

    let reader = open(home.path(), true);
    assert!(vector_index_completeness(&reader, "fixture/fixture-model") >= 1.0);
    for removed in ["orchard", "vineyard"] {
        assert!(
            reader
                .search_fts(removed, 10, None)
                .expect("removed FTS")
                .is_empty()
        );
    }
    let hits = reader
        .search_fts("meadow", 10, None)
        .expect("replacement FTS");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].file_id, first.id());
    let vectors = reader
        .search_vector("fixture/fixture-model", &[0.0, 0.0, 1.0], 10, None)
        .expect("replacement vector");
    assert_eq!(vectors.len(), 1);
    assert_eq!(vectors[0].document_id, hits[0].document_id);
    reader.close().expect("close reader");
}

#[test]
fn model_tables_partition_fragments_and_failed_files_clear_every_partition() {
    let home = tempfile::tempdir().expect("workspace");
    let writer = open_multi_model(home.path());
    let (file, entries) = multi_model_file(&writer);
    writer
        .replace_fixture_file(&file, &entries)
        .expect("complete file");
    writer.close().expect("close storage");

    let storage_path = home.path();
    let mut collections = fs::read_dir(storage_path)
        .expect("storage layout")
        .map(|entry| entry.expect("directory entry"))
        .filter(|entry| entry.file_type().expect("type").is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    collections.sort();
    let mut expected = vec![
        "directories".to_owned(),
        "files".to_owned(),
        "entities".to_owned(),
        "fragments_438e".to_owned(),
        "fragments_d020".to_owned(),
        "reconciliation".to_owned(),
    ];
    expected.sort();
    assert_eq!(
        collections, expected,
        "three canonical collections, one per model, and the additive reconciliation sidecar"
    );

    let reader = open(home.path(), true);
    for (model, vector, id) in [
        (
            "fixture/fixture-model",
            vec![1.0, 0.0, 0.0],
            entries[0].entity.fragments()[0].id.as_str(),
        ),
        (
            "fixture/vision",
            vec![0.0, 1.0],
            entries[1].entity.fragments()[0].id.as_str(),
        ),
    ] {
        let hits = reader
            .search_vector(model, &vector, 10, None)
            .expect("partition query");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].document_id, id);
        let loaded = reader.load_search_hits(&hits).expect("canonical fragment");
        assert_eq!(loaded.fragments[id].id.as_str(), id);
    }
    assert!(
        reader
            .search_vector("fixture/unknown", &[1.0, 0.0], 10, None)
            .is_err()
    );
    assert!(
        reader
            .search_vector("fixture/vision", &[1.0, 0.0, 0.0], 10, None)
            .is_err()
    );
    // Indexed owner metadata is searchable in both disjoint partitions.
    let hits = reader.search_fts("name", 10, None).expect("all-table FTS");
    assert_eq!(hits.len(), 2);
    assert_ne!(hits[0].document_id, hits[1].document_id);
    reader.close().expect("close reader");

    let writer = open_multi_model(home.path());
    writer
        .mark_file_failed(&file, "vision request failed")
        .expect("file failure");
    let failed = writer.list_files().expect("failed files");
    assert!(
        matches!(failed[0].index_status(), FileIndexStatus::Failed { error } if error == "vision request failed")
    );
    assert!(
        writer
            .search_fts("name", 10, None)
            .expect("no FTS remnants")
            .is_empty()
    );
    for entry in &entries {
        assert!(
            writer
                .search_vector(&entry.model, &entry.vector, 10, None)
                .expect("no vector remnants")
                .is_empty()
        );
    }
    writer.close().expect("persist failure");
    let native = open(home.path(), true);
    assert_eq!(native.list_files().expect("failure remains").len(), 1);
    let loaded = native
        .load_search_hits(&hits)
        .expect("removed canonical entities are skipped");
    assert!(loaded.entities.is_empty());
    assert!(loaded.fragments.is_empty());
}

#[test]
fn colliding_model_collection_names_are_rejected_before_opening_storage() {
    let home = tempfile::tempdir().expect("workspace");
    let embeddings = ["model-188", "model-215"]
        .into_iter()
        .map(|name| {
            let mut metadata = serde_json::to_value(schema()).expect("model metadata");
            metadata["model"]["name"] = serde_json::json!(name);
            serde_json::from_value(metadata).expect("valid model metadata")
        })
        .collect::<Vec<_>>();
    let error = IndexStore::open(WorkspaceIndexStorageOptions::ReadWrite {
        storage_path: home.path().to_owned(),
        embeddings: embeddings.clone(),
    })
    .err()
    .expect("colliding collection names");
    assert_eq!(error.code(), EngineError::INVALID_ARGUMENT);
    assert!(
        error
            .message()
            .contains("share index collection fragments_ccb7")
    );
    assert_eq!(
        fs::read_dir(home.path())
            .expect("untouched storage")
            .count(),
        0
    );

    fs::write(
        home.path().join("schema.json"),
        serde_json::to_vec(&SchemaRecord::new(&embeddings)).expect("descriptor JSON"),
    )
    .expect("write conflicting schema");
    let error = IndexStore::open(WorkspaceIndexStorageOptions::ReadOnly {
        storage_path: home.path().to_owned(),
    })
    .err()
    .expect("stored collection names also require validation");
    assert_eq!(error.code(), EngineError::STORAGE_FAILURE);
    assert!(
        error
            .message()
            .contains("share index collection fragments_ccb7")
    );
    assert!(!home.path().join("fragments_ccb7").exists());
}

#[test]
fn model_set_changes_require_rebuild_and_order_does_not() {
    let home = tempfile::tempdir().expect("workspace");
    open_multi_model(home.path())
        .close()
        .expect("close storage");
    let mut reversed = multi_model_schema();
    reversed.reverse();
    IndexStore::open(WorkspaceIndexStorageOptions::ReadWrite {
        storage_path: home.path().to_owned(),
        embeddings: reversed,
    })
    .expect("same models in different order")
    .close()
    .expect("close");
    for embeddings in [vec![schema()], vec![schema(), schema()]] {
        assert!(
            IndexStore::open(WorkspaceIndexStorageOptions::ReadWrite {
                storage_path: home.path().to_owned(),
                embeddings,
            })
            .is_err()
        );
    }
}

#[test]
fn deleting_the_highest_id_does_not_reuse_it_after_reopen() {
    let root = tempfile::tempdir().expect("workspace");
    let store = open(root.path(), false);
    let (first, first_entry) = file_at(&store, "first.txt");
    let (last, last_entry) = file_at(&store, "last.txt");
    store
        .replace_fixture_file(&first, &[first_entry])
        .expect("first");
    store
        .replace_fixture_file(&last, &[last_entry])
        .expect("last");
    store.delete_file(last.id()).expect("delete highest ID");
    store.close().expect("close");

    let reopened = open(root.path(), false);
    let next = reopened
        .resolve_file_ids(&["next.txt".into()])
        .expect("next")[0];
    assert!(next > last.id());
    reopened
        .delete_file(first.id())
        .expect("delete remaining file");
    reopened.close().expect("close empty index");
    let empty = open(root.path(), false);
    assert!(empty.list_files().expect("files").is_empty());
    let fresh = empty
        .resolve_file_ids(&["fresh.txt".into()])
        .expect("fresh")[0];
    assert!(fresh > next);
    empty.close().expect("close");
}

#[test]
fn relocated_storage_preserves_identity_and_updates_only_the_snapshot() {
    let root = tempfile::tempdir().expect("workspace");
    let original = root.path().join("original");
    let relocated = root.path().join("relocated");
    let store = open(&original, false);
    let (file, entry) = file_at(&store, "rooms/客厅/design.txt");
    store
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("file");
    let reserved = store
        .resolve_file_ids(&["pending.txt".into()])
        .expect("reserve")[0];
    store.close().expect("close");
    fs::rename(&original, &relocated).expect("move index");

    let writer = open(&relocated, false);
    assert_eq!(
        writer
            .resolve_file_ids(&[file.relative_path().to_path_buf()])
            .expect("same ID"),
        [file.id()]
    );
    let filter = StorageSearchFilter {
        path: Some(StoragePathFilter::Directory(
            SourcePath::new("rooms/客厅").expect("directory"),
        )),
        ..StorageSearchFilter::default()
    };
    let hits = writer
        .search_fts("orchard", 10, Some(&filter))
        .expect("directory query");
    assert_eq!(hits.len(), 1);
    let stored = writer.load_search_hits(&hits).expect("entity");
    assert_eq!(stored.entities[entry.entity.id()].entity, entry.entity);
    let mut refreshed = stored.entities[entry.entity.id()].file.clone();
    refreshed
        .set_snapshot(FileSnapshot {
            modified_epoch_ms: Some(123_456),
            ..refreshed.snapshot().clone()
        })
        .expect("snapshot");
    writer
        .update_file_snapshot(&refreshed)
        .expect("refresh timestamp");
    let updated = writer.load_search_hits(&hits).expect("preserved entity");
    assert_eq!(updated.entities[entry.entity.id()].file, refreshed);
    assert_eq!(updated.entities[entry.entity.id()].entity, entry.entity);
    assert_eq!(
        writer.list_file_attributes().expect("attributes")[0].modified_epoch_ms,
        Some(123_456)
    );
    let mut changed = refreshed.clone();
    changed
        .set_snapshot(FileSnapshot {
            content_hash: Some("different content".into()),
            ..changed.snapshot().clone()
        })
        .expect("different content");
    assert!(writer.update_file_snapshot(&changed).is_err());
    let mut changed = refreshed.clone();
    changed
        .set_snapshot(FileSnapshot {
            size_bytes: changed.snapshot().size_bytes + 1,
            ..changed.snapshot().clone()
        })
        .expect("different size");
    assert!(writer.update_file_snapshot(&changed).is_err());
    assert_eq!(
        writer.load_search_hits(&hits).expect("unchanged").entities[entry.entity.id()].file,
        refreshed
    );
    let next = writer
        .resolve_file_ids(&["new.txt".into()])
        .expect("new ID")[0];
    assert!(next > reserved);
    writer.close().expect("close");
    let reader = open(&relocated, true);
    assert_eq!(
        reader.list_files().expect("persisted snapshot"),
        [refreshed]
    );
    reader.close().expect("close reader");
}

#[test]
fn native_path_schema_requires_rebuild_without_mutating_collections() {
    let root = tempfile::tempdir().expect("workspace");
    let bytes =
        serde_json::to_vec(&serde_json::json!({"embeddings": [schema()]})).expect("old schema");
    let path = root.path().join("schema.json");
    fs::write(&path, &bytes).expect("old descriptor");
    for options in [
        WorkspaceIndexStorageOptions::ReadOnly {
            storage_path: root.path().to_owned(),
        },
        WorkspaceIndexStorageOptions::ReadWrite {
            storage_path: root.path().to_owned(),
            embeddings: vec![schema()],
        },
    ] {
        let error = IndexStore::open(options)
            .err()
            .expect("reject old encoding");
        assert!(error.message().contains("rebuild the index"));
        assert_eq!(fs::read(&path).expect("unchanged descriptor"), bytes);
        assert!(!root.path().join("files").exists());
    }
}

#[test]
fn missing_or_malformed_collections_are_not_recreated() {
    let root = tempfile::tempdir().expect("workspace");
    open(root.path(), false).close().expect("create index");
    let missing = root.path().join("directories");
    fs::remove_dir_all(&missing).expect("remove collection");
    for malformed in [false, true] {
        if malformed {
            fs::write(&missing, b"not a directory").expect("invalid collection entry");
        }
        for options in [
            WorkspaceIndexStorageOptions::ReadOnly {
                storage_path: root.path().to_owned(),
            },
            WorkspaceIndexStorageOptions::ReadWrite {
                storage_path: root.path().to_owned(),
                embeddings: vec![schema()],
            },
        ] {
            let error = IndexStore::open(options)
                .err()
                .expect("reject incomplete storage");
            if malformed {
                assert_eq!(error.code(), EngineError::INVALID_ARGUMENT);
                assert_eq!(
                    fs::read(&missing).expect("unchanged entry"),
                    b"not a directory"
                );
            } else {
                assert!(error.message().contains("rebuild the index"));
                assert!(!missing.exists());
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn critical_storage_symlinks_are_rejected_before_opening_the_target() {
    let root = tempfile::tempdir().expect("workspace");
    let outside = root.path().join("outside");
    fs::create_dir(&outside).expect("outside");
    for name in [
        "storage.lock",
        "schema.json",
        "file-ids.json",
        "optimize.pending",
    ] {
        let index = root.path().join(name.replace('.', "-"));
        fs::create_dir(&index).expect("index directory");
        if matches!(name, "file-ids.json" | "optimize.pending") {
            open(&index, false).close().expect("create index");
            if name == "file-ids.json" {
                fs::remove_file(index.join(name)).expect("remove allocation");
            }
        }
        let target = outside.join(name);
        fs::write(&target, "preserve").expect("outside record");
        std::os::unix::fs::symlink(&target, index.join(name)).expect("alias");
        let error = IndexStore::open(WorkspaceIndexStorageOptions::ReadWrite {
            storage_path: index,
            embeddings: vec![schema()],
        })
        .err()
        .expect("reject storage alias");
        assert!(error.message().contains("symbolic link"));
        assert_eq!(
            fs::read_to_string(target).expect("preserved target"),
            "preserve"
        );
    }
}

#[test]
fn reusable_vectors_are_scoped_to_their_owning_file() {
    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = open(directory.path(), false);
    let (file_a, entry_a) = fixture(Some(&storage), "owner-a", "owner a", vec![1.0, 0.0, 0.0]);
    let (file_b, _entry_b) = fixture(Some(&storage), "owner-b", "owner b", vec![0.0, 1.0, 0.0]);
    storage
        .replace_fixture_file(&file_a, std::slice::from_ref(&entry_a))
        .expect("write owner a");
    let fragment_id = entry_a.entity.fragments()[0].id.as_str().to_owned();
    assert!(
        storage
            .load_reusable_vectors(
                file_a.id(),
                &entry_a.model,
                std::slice::from_ref(&fragment_id)
            )
            .expect("owner fetch")
            .contains_key(&fragment_id)
    );
    assert!(
        storage
            .load_reusable_vectors(
                file_b.id(),
                &entry_a.model,
                std::slice::from_ref(&fragment_id)
            )
            .expect("foreign fetch")
            .is_empty(),
        "a per-file sidecar must not read another file's vector"
    );

    let mut metrics = crate::storage::types::VectorReadbackMetrics::default();
    let batched = storage
        .load_reusable_vectors_batch(
            &[
                crate::storage::types::StoredVectorKey {
                    file_id: file_a.id(),
                    model: entry_a.model.clone(),
                    fragment_id: fragment_id.clone(),
                },
                crate::storage::types::StoredVectorKey {
                    file_id: file_b.id(),
                    model: entry_a.model.clone(),
                    fragment_id,
                },
            ],
            &mut metrics,
        )
        .expect("owner-scoped batch fetch");
    assert_eq!(batched.len(), 1);
    assert!(
        batched.contains_key(&crate::storage::types::StoredVectorKey {
            file_id: file_a.id(),
            model: entry_a.model.clone(),
            fragment_id: entry_a.entity.fragments()[0].id.as_str().to_owned(),
        })
    );
    assert_eq!(metrics.storage_calls, 1);
    assert_eq!(metrics.native_fetch_calls, 1);
    assert_eq!(metrics.rows_requested, 2);
    assert_eq!(metrics.native_ids_requested, 1);
    assert_eq!(metrics.rows_returned, 1);
    assert_eq!(metrics.rows_matched, 1);
}

#[test]
fn reconciliation_manifest_survives_reopen_and_is_removed_with_the_file() {
    use crate::storage::manifest::{FileManifest, FragmentManifestEntry};

    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = open(directory.path(), false);
    let (file, entry) = fixture(
        Some(&storage),
        "manifest-lifecycle",
        "manifest lifecycle",
        vec![0.5, -0.25, 1.0],
    );
    storage
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("write file");
    let mut manifest = FileManifest::new(file.id());
    manifest.fragments.push(FragmentManifestEntry {
        fragment_id: entry.entity.fragments()[0].id.as_str().to_owned(),
        model: entry.model.clone(),
        embedding_fingerprint: "a".repeat(64),
        vector_fingerprint: crate::storage::manifest::vector_fingerprint(&entry.vector),
    });
    assert!(
        storage
            .publish_embedding_manifest(&mut manifest)
            .expect("publish")
    );
    storage.close().expect("close storage");

    let storage = open(directory.path(), false);
    let loaded = storage
        .load_embedding_manifest(file.id())
        .expect("load manifest")
        .expect("manifest survives reopen");
    assert_eq!(loaded.fragments.len(), 1);
    let vectors = storage
        .load_reusable_vectors(
            file.id(),
            &entry.model,
            &[entry.entity.fragments()[0].id.as_str().to_owned()],
        )
        .expect("load vector");
    let vector = vectors
        .get(entry.entity.fragments()[0].id.as_str())
        .expect("stored vector");
    assert_eq!(vector.len(), entry.vector.len());
    assert_eq!(
        vector[0].to_bits(),
        half::f16::from_f32(entry.vector[0]).to_f32().to_bits()
    );

    storage.delete_file(file.id()).expect("delete file");
    assert!(
        storage
            .load_embedding_manifest(file.id())
            .expect("load deleted manifest")
            .is_none()
    );
}

#[test]
fn missing_or_invalid_reconciliation_sidecar_never_blocks_reopen_or_queries() {
    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = open(directory.path(), false);
    let (file, entry) = fixture(
        Some(&storage),
        "manifest-missing",
        "manifest missing",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("write file");
    storage.close().expect("close storage");

    let manifest_path = directory
        .path()
        .join("reconciliation")
        .join(format!("file-{:08x}.json", file.id().get()));
    fs::create_dir_all(manifest_path.parent().expect("manifest parent"))
        .expect("manifest directory");
    fs::write(&manifest_path, b"not json").expect("corrupt sidecar");
    let storage = open(directory.path(), false);
    assert!(
        storage
            .load_embedding_manifest(file.id())
            .expect("invalid sidecar is ignored")
            .is_none()
    );
    assert_eq!(
        storage
            .search_fts("manifest", 10, None)
            .expect("query after sidecar corruption")
            .len(),
        1
    );
    storage.close().expect("close storage");

    fs::remove_dir_all(directory.path().join("reconciliation")).expect("rollback sidecar");
    let storage = open(directory.path(), false);
    assert!(
        storage
            .load_embedding_manifest(file.id())
            .expect("missing sidecar is ignored")
            .is_none()
    );
    assert_eq!(
        storage
            .search_fts("manifest", 10, None)
            .expect("query after sidecar rollback")
            .len(),
        1
    );
}

#[test]
fn fragment_optimize_releases_the_store_state_lock_for_readers() {
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use crate::storage::fragments::{OPTIMIZE_TEST_ACTIVE, set_optimize_test_hook};

    let _guard = m3_test_guard();
    let _cap = SegmentCapGuard::new();

    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = Arc::new(open(directory.path(), false));
    let (file, entry) = fixture(
        Some(&storage),
        "lock-isolation",
        "lock isolation",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("write file");
    let finalizer = Arc::clone(&storage);
    let worker = std::thread::spawn(move || {
        set_optimize_test_hook(1_500, false);
        finalizer.finalize_writes()
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    while !OPTIMIZE_TEST_ACTIVE.load(Ordering::Acquire) {
        assert!(Instant::now() < deadline, "fragment optimize did not start");
        std::thread::yield_now();
    }
    // The state lock must still be released while the native optimize runs.
    // `list_files` takes the maintenance gate (M5), so probe the state lock
    // through a path that does not create a native iterator.
    let started = Instant::now();
    storage
        .probe_state_lock()
        .expect("state lock while optimizing");
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_millis(700),
        "store state lock was held during native optimize: {elapsed:?}"
    );
    worker.join().expect("finalizer").expect("finalize");
    assert!(!OPTIMIZE_TEST_ACTIVE.load(Ordering::Acquire));
    storage.close().expect("close");
}

#[test]
fn fragment_optimize_allows_concurrent_writes_and_queries() {
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use crate::storage::fragments::{OPTIMIZE_TEST_ACTIVE, set_optimize_test_hook};

    let _guard = m3_test_guard();
    let _cap = SegmentCapGuard::new();

    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = Arc::new(open(directory.path(), false));
    let (first, first_entry) = fixture(
        Some(&storage),
        "concurrent-first",
        "concurrent first",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&first, std::slice::from_ref(&first_entry))
        .expect("write first file");
    let finalizer = Arc::clone(&storage);
    let worker = std::thread::spawn(move || {
        set_optimize_test_hook(1_500, false);
        finalizer.finalize_writes()
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    while !OPTIMIZE_TEST_ACTIVE.load(Ordering::Acquire) {
        assert!(Instant::now() < deadline, "fragment optimize did not start");
        std::thread::yield_now();
    }

    let (second, second_entry) = fixture(
        Some(&storage),
        "concurrent-second",
        "concurrent second",
        vec![0.0, 1.0, 0.0],
    );
    storage
        .replace_fixture_file(&second, std::slice::from_ref(&second_entry))
        .expect("write while optimizing");
    assert_eq!(
        storage
            .search_fts("concurrent", 10, None)
            .expect("query while optimizing")
            .len(),
        2
    );
    worker.join().expect("finalizer").expect("finalize");
    assert!(!OPTIMIZE_TEST_ACTIVE.load(Ordering::Acquire));
    let marker = directory.path().join("optimize.pending");
    assert!(
        marker.exists(),
        "concurrent write must preserve optimization debt"
    );
    storage.finalize_writes().expect("retry preserved debt");
    assert!(!marker.exists(), "successful retry must clear the marker");
    storage.close().expect("close");
}

#[test]
fn close_waits_for_in_flight_fragment_optimization() {
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use crate::storage::fragments::{OPTIMIZE_TEST_ACTIVE, set_optimize_test_hook};

    let _guard = m3_test_guard();
    set_segment_cap_for_test(1);

    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = Arc::new(open(directory.path(), false));
    let (file, entry) = fixture(
        Some(&storage),
        "close-during-optimize",
        "close during optimize",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("write file");
    let finalizer = Arc::clone(&storage);
    let worker = std::thread::spawn(move || {
        set_optimize_test_hook(1_000, false);
        finalizer.finalize_writes()
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    while !OPTIMIZE_TEST_ACTIVE.load(Ordering::Acquire) {
        assert!(Instant::now() < deadline, "fragment optimize did not start");
        std::thread::yield_now();
    }
    let started = Instant::now();
    storage.close().expect("close waits for optimize");
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_millis(500),
        "close returned before native optimize completed: {elapsed:?}"
    );
    worker.join().expect("finalizer").expect("finalize");
    assert!(!OPTIMIZE_TEST_ACTIVE.load(Ordering::Acquire));
    set_segment_cap_for_test(0);
}

#[test]
fn fragment_optimize_failure_preserves_marker_and_retries_after_reopen() {
    use crate::storage::fragments::set_optimize_test_hook;

    let _guard = m3_test_guard();
    let _cap = SegmentCapGuard::new();

    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = open(directory.path(), false);
    let (file, entry) = fixture(
        Some(&storage),
        "optimize-failure",
        "optimize failure",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("write file");
    set_optimize_test_hook(0, true);
    assert!(storage.finalize_writes().is_err());
    let marker = directory.path().join("optimize.pending");
    assert!(marker.exists(), "failed optimize must retain retry intent");
    storage.close().expect("close after failure");

    let storage = open(directory.path(), false);
    assert!(marker.exists(), "reopen must retain retry intent");
    storage.finalize_writes().expect("retry after reopen");
    assert!(!marker.exists(), "retry must clear the marker");
    assert_eq!(
        storage
            .search_fts("optimize", 10, None)
            .expect("query after recovery")
            .len(),
        1
    );
}

#[test]
fn reconciliation_manifest_is_removed_when_rename_replaces_file_identity() {
    use crate::storage::manifest::{FileManifest, FragmentManifestEntry};

    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = open(directory.path(), false);
    let (file, entry) = fixture(
        Some(&storage),
        "manifest-before-rename",
        "manifest rename",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("write file");
    let mut manifest = FileManifest::new(file.id());
    manifest.fragments.push(FragmentManifestEntry {
        fragment_id: entry.entity.fragments()[0].id.as_str().to_owned(),
        model: entry.model.clone(),
        embedding_fingerprint: "a".repeat(64),
        vector_fingerprint: crate::storage::manifest::vector_fingerprint(&entry.vector),
    });
    storage
        .publish_embedding_manifest(&mut manifest)
        .expect("publish manifest");

    // Upstream treats a rename as delete + new identity; the old sidecar must
    // not survive and the new file must not reuse the old vector.
    storage.delete_file(file.id()).expect("delete old path");
    let (renamed, renamed_entry) = fixture(
        Some(&storage),
        "manifest-after-rename",
        "manifest renamed",
        vec![0.0, 1.0, 0.0],
    );
    storage
        .replace_fixture_file(&renamed, std::slice::from_ref(&renamed_entry))
        .expect("index renamed path");
    assert!(
        storage
            .load_embedding_manifest(file.id())
            .expect("old manifest")
            .is_none()
    );
    assert!(
        storage
            .load_embedding_manifest(renamed.id())
            .expect("new manifest")
            .is_none()
    );
    assert_eq!(
        storage
            .search_fts("manifest", 10, None)
            .expect("query renamed file")
            .len(),
        1
    );
}

#[test]
fn finalize_reports_per_stage_optimize_telemetry() {
    let _guard = m3_test_guard();
    let _cap = SegmentCapGuard::new();

    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = open(directory.path(), false);
    let (file, entry) = fixture(
        Some(&storage),
        "stage-telemetry",
        "stage telemetry",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("write file");

    let stages = storage
        .finalize_writes_detailed()
        .expect("finalize with telemetry");
    let names = stages
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>();
    for expected in [
        "index_flush_fragments",
        "index_flush_scalars",
        "index_optimize_fragments",
    ] {
        assert!(names.contains(&expected), "missing {expected} in {names:?}");
    }
    assert_eq!(
        names
            .iter()
            .filter(|name| name.starts_with("index_optimize_"))
            .count(),
        1,
        "at most one collection is maintained per pass: {names:?}"
    );
    assert!(
        storage
            .finalize_writes_detailed()
            .expect("no-op")
            .is_empty(),
        "no pending work must report no stages"
    );
    storage.close().expect("close");
}

#[test]
fn dirty_optimize_failure_preserves_marker_and_retries_after_reopen() {
    let _guard = m3_test_guard();
    let _cap = SegmentCapGuard::new();

    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = open(directory.path(), false);
    let (file, entry) = fixture(
        Some(&storage),
        "dirty-failure",
        "dirty failure",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("write file");

    set_dirty_optimize_test_failure(true);
    assert!(
        storage.finalize_writes().is_err(),
        "injected dirty failure must surface"
    );
    let marker = directory.path().join("optimize.pending");
    assert!(
        marker.exists(),
        "failed dirty stage must retain retry intent"
    );
    storage.close().expect("close after failure");
    set_dirty_optimize_test_failure(false);

    let storage = open(directory.path(), false);
    assert!(marker.exists(), "reopen must retain retry intent");
    storage
        .finalize_writes()
        .expect("retry dirty stage after reopen");
    assert!(!marker.exists(), "retry must clear the marker");
    assert_eq!(
        storage
            .search_fts("dirty", 10, None)
            .expect("query after recovery")
            .len(),
        1
    );
    storage.close().expect("close");
}

#[test]
#[ignore = "waived: zvec 0.8.1 native handle maintenance rejects readers/writers; engine gate is covered by iterator_reads_wait_for_native_optimize; see GC-TEST-COVERAGE.md"]
fn scalar_optimize_releases_the_store_state_lock_for_readers() {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let _guard = m3_test_guard();

    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = Arc::new(open(directory.path(), false));
    let (file, entry) = fixture(
        Some(&storage),
        "scalar-lock",
        "scalar lock",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("write file");

    let finalizer = Arc::clone(&storage);
    let worker = std::thread::spawn(move || {
        set_dirty_optimize_test_hook(1_500, false);
        finalizer.finalize_writes()
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    while !dirty_optimize_active_for_test() {
        assert!(Instant::now() < deadline, "scalar optimize did not start");
        std::thread::yield_now();
    }
    let started = Instant::now();
    let files = storage.list_files().expect("reader while optimizing");
    let hits = storage
        .search_fts("scalar", 10, None)
        .expect("query while optimizing");
    let elapsed = started.elapsed();
    assert_eq!(files.len(), 1);
    assert_eq!(hits.len(), 1);
    assert!(
        elapsed < Duration::from_millis(700),
        "state lock was held during scalar optimize: {elapsed:?}"
    );
    worker.join().expect("finalizer").expect("finalize");
    storage.close().expect("close");
}

#[test]
#[ignore = "waived: zvec 0.8.1 native handle maintenance rejects readers/writers; engine gate is covered by iterator_reads_wait_for_native_optimize; see GC-TEST-COVERAGE.md"]
fn scalar_optimize_allows_concurrent_writes_and_queries() {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let _guard = m3_test_guard();

    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = Arc::new(open(directory.path(), false));
    let (first, first_entry) = fixture(
        Some(&storage),
        "scalar-concurrent-first",
        "scalar concurrent first",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&first, std::slice::from_ref(&first_entry))
        .expect("write first file");

    let finalizer = Arc::clone(&storage);
    let worker = std::thread::spawn(move || {
        set_dirty_optimize_test_hook(1_500, false);
        finalizer.finalize_writes()
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    while !dirty_optimize_active_for_test() {
        assert!(Instant::now() < deadline, "scalar optimize did not start");
        std::thread::yield_now();
    }
    let (second, second_entry) = fixture(
        Some(&storage),
        "scalar-concurrent-second",
        "scalar concurrent second",
        vec![0.0, 1.0, 0.0],
    );
    storage
        .replace_fixture_file(&second, std::slice::from_ref(&second_entry))
        .expect("write while optimizing");
    assert_eq!(
        storage
            .search_fts("scalar concurrent", 10, None)
            .expect("query while optimizing")
            .len(),
        2
    );
    worker.join().expect("finalizer").expect("finalize");
    let marker = directory.path().join("optimize.pending");
    assert!(
        marker.exists(),
        "concurrent write must preserve optimization debt"
    );
    storage.finalize_writes().expect("retry preserved debt");
    assert!(!marker.exists(), "successful retry must clear the marker");
    storage.close().expect("close");
}

#[test]
#[ignore = "waived: zvec 0.8.1 native handle maintenance rejects readers/writers; engine gate is covered by iterator_reads_wait_for_native_optimize; see GC-TEST-COVERAGE.md"]
fn scalar_optimize_generation_change_preserves_marker() {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let _guard = m3_test_guard();

    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = Arc::new(open(directory.path(), false));
    let (file, entry) = fixture(
        Some(&storage),
        "scalar-generation",
        "scalar generation",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("write file");

    let finalizer = Arc::clone(&storage);
    let worker = std::thread::spawn(move || {
        set_dirty_optimize_test_hook(1_500, false);
        finalizer.finalize_writes()
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !dirty_optimize_active_for_test() {
        assert!(Instant::now() < deadline, "scalar optimize did not start");
        std::thread::yield_now();
    }
    let (new_file, new_entry) = fixture(
        Some(&storage),
        "scalar-generation-new",
        "scalar generation new",
        vec![0.0, 1.0, 0.0],
    );
    storage
        .replace_fixture_file(&new_file, std::slice::from_ref(&new_entry))
        .expect("write during optimize");
    worker.join().expect("finalizer").expect("finalize");

    let marker = directory.path().join("optimize.pending");
    assert!(
        marker.exists(),
        "generation change must preserve the retry marker"
    );
    let stages = storage
        .finalize_writes_detailed()
        .expect("finalize after generation change");
    assert!(
        !stages.is_empty(),
        "the retry must actually optimize the new debt"
    );
    assert!(!marker.exists(), "retry must clear the marker");
    assert_eq!(
        storage
            .search_fts("scalar generation", 10, None)
            .expect("query after retry")
            .len(),
        2
    );
    storage.close().expect("close");
}

#[test]
fn close_waits_for_in_flight_scalar_optimization() {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let _guard = m3_test_guard();
    set_segment_cap_for_test(1);

    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = Arc::new(open(directory.path(), false));
    let (file, entry) = fixture(
        Some(&storage),
        "scalar-close",
        "scalar close",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("write file");

    let finalizer = Arc::clone(&storage);
    let worker = std::thread::spawn(move || {
        set_dirty_optimize_test_hook(1_000, false);
        finalizer.finalize_writes()
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !dirty_optimize_active_for_test() {
        assert!(Instant::now() < deadline, "scalar optimize did not start");
        std::thread::yield_now();
    }
    let started = Instant::now();
    storage.close().expect("close waits for maintenance");
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_millis(500),
        "close returned before maintenance completed: {elapsed:?}"
    );
    worker.join().expect("finalizer").expect("finalize");
    set_segment_cap_for_test(0);
}

#[test]
#[ignore = "waived: zvec 0.8.1 native handle maintenance rejects readers/writers; engine gate is covered by iterator_reads_wait_for_native_optimize; see GC-TEST-COVERAGE.md"]
fn close_race_before_maintenance_lease_preserves_recovery() {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let _guard = m3_test_guard();

    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = Arc::new(open(directory.path(), false));
    let (file, entry) = fixture(
        Some(&storage),
        "scalar-close-race",
        "scalar close race",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("write file");

    let finalizer = Arc::clone(&storage);
    let worker = std::thread::spawn(move || {
        pause_finalize_after_snapshot_for_test();
        finalizer.finalize_writes()
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !finalize_snapshot_reached_for_test() {
        assert!(Instant::now() < deadline, "finalize did not snapshot");
        std::thread::yield_now();
    }
    // close wins the store lease and the maintenance lease; finalize is paused
    // between Phase A and Phase B.
    storage.close().expect("close wins the race");
    release_finalize_snapshot_for_test();
    worker
        .join()
        .expect("finalizer")
        .expect("finalize after close");

    let marker = directory.path().join("optimize.pending");
    assert!(
        marker.exists(),
        "close before the maintenance lease must preserve the marker"
    );
    drop(storage);

    let storage = open(directory.path(), false);
    let stages = storage
        .finalize_writes_detailed()
        .expect("retry after reopen");
    assert!(!stages.is_empty(), "reopen must retry the preserved debt");
    assert!(!marker.exists(), "retry must clear the marker");
    assert_eq!(
        storage
            .search_fts("scalar close race", 10, None)
            .expect("query after recovery")
            .len(),
        1
    );
    storage.close().expect("close");
}

#[test]
fn scalar_optimize_failure_retries_after_reopen() {
    let _guard = m3_test_guard();
    let _cap = SegmentCapGuard::new();

    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = open(directory.path(), false);
    let (file, entry) = fixture(
        Some(&storage),
        "scalar-failure",
        "scalar failure",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("write file");

    set_dirty_optimize_test_failure(true);
    assert!(
        storage.finalize_writes().is_err(),
        "injected scalar failure must surface"
    );
    let marker = directory.path().join("optimize.pending");
    assert!(marker.exists(), "failed scalar stage must keep the marker");
    storage.close().expect("close after failure");
    set_dirty_optimize_test_failure(false);

    let storage = open(directory.path(), false);
    assert!(marker.exists(), "reopen must retain the marker");
    storage.finalize_writes().expect("retry after reopen");
    assert!(!marker.exists(), "retry must clear the marker");
    assert_eq!(
        storage
            .search_fts("scalar failure", 10, None)
            .expect("query after recovery")
            .len(),
        1
    );
    storage.close().expect("close");
}

#[test]
fn iterator_reads_wait_for_native_optimize() {
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use crate::storage::fragments::{OPTIMIZE_TEST_ACTIVE, set_optimize_test_hook};

    let _guard = m3_test_guard();
    let _cap = SegmentCapGuard::new();

    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = Arc::new(open(directory.path(), false));
    let (file, entry) = fixture(
        Some(&storage),
        "iterator-gate",
        "iterator gate",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("write file");
    let finalizer = Arc::clone(&storage);
    let worker = std::thread::spawn(move || {
        set_optimize_test_hook(800, false);
        finalizer.finalize_writes()
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    while !OPTIMIZE_TEST_ACTIVE.load(Ordering::Acquire) {
        assert!(Instant::now() < deadline, "fragment optimize did not start");
        std::thread::yield_now();
    }
    let started = Instant::now();
    let files = storage.list_files().expect("reader after optimizing");
    let elapsed = started.elapsed();
    assert_eq!(files.len(), 1);
    assert!(
        elapsed >= Duration::from_millis(600),
        "iterator read did not wait for the maintenance gate: {elapsed:?}"
    );
    worker.join().expect("finalizer").expect("finalize");
    storage.close().expect("close");
}

#[test]
fn handle_keeps_collection_alive_across_close() {
    let _guard = m3_test_guard();
    let _cap = SegmentCapGuard::new();

    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = open(directory.path(), false);
    let (file, entry) = fixture(
        Some(&storage),
        "handle-lifetime",
        "handle lifetime",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("write file");
    let (directories, entities, files) =
        storage.scalar_handles_for_test().expect("checkout handles");

    storage.close().expect("close storage");
    drop(storage);

    // Arc keeps the native collections alive after the store and its state drop.
    directories.optimize().expect("optimize directories handle");
    entities.optimize().expect("optimize entities handle");
    files.optimize().expect("optimize files handle");
}

#[test]
fn crash_marker_between_phase_a_and_c_reopens() {
    let _guard = m3_test_guard();

    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = open(directory.path(), false);
    let (file, entry) = fixture(
        Some(&storage),
        "crash-marker",
        "crash marker",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("write file");
    let marker = directory.path().join("optimize.pending");
    std::fs::write(&marker, b"").expect("persist crash marker");
    storage.close().expect("close with pending marker");

    let storage = open(directory.path(), false);
    let stages = storage
        .finalize_writes_detailed()
        .expect("recover pending maintenance");
    assert!(!stages.is_empty(), "reopen must seed optimize debt");
    assert!(!marker.exists(), "recovery must clear the marker");
    assert_eq!(
        storage
            .search_fts("crash marker", 10, None)
            .expect("query after recovery")
            .len(),
        1
    );
    storage.close().expect("close");
}

#[test]
fn no_deadlock_finalize_reads_writes_close() {
    use std::sync::Arc;
    use std::sync::mpsc;
    use std::time::Duration;

    let _guard = m3_test_guard();
    let _cap = SegmentCapGuard::new();

    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = Arc::new(open(directory.path(), false));
    let (file, entry) = fixture(
        Some(&storage),
        "deadlock-first",
        "deadlock first",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("write file");
    storage.finalize_writes().expect("build initial index");

    let (done, finished) = mpsc::channel();
    let finalizer = {
        let storage = Arc::clone(&storage);
        let done = done.clone();
        std::thread::spawn(move || {
            for _ in 0..10 {
                let _ = storage.finalize_writes();
            }
            let _ = done.send(());
        })
    };
    let reader = {
        let storage = Arc::clone(&storage);
        let done = done.clone();
        std::thread::spawn(move || {
            for _ in 0..30 {
                let _ = storage.list_files();
                let _ = storage.search_fts("deadlock", 10, None);
            }
            let _ = done.send(());
        })
    };
    // Resolve identities before the stress starts: after close, resolve fails
    // and a panic inside this worker would hang the completion channel.
    let pending_writes = (0..10)
        .map(|index| {
            fixture(
                Some(&storage),
                &format!("deadlock-write-{index}"),
                "deadlock write",
                vec![0.0, 1.0, 0.0],
            )
        })
        .collect::<Vec<_>>();
    let writer = {
        let storage = Arc::clone(&storage);
        let done = done.clone();
        std::thread::spawn(move || {
            for (file, entry) in pending_writes {
                let _ = storage.replace_fixture_file(&file, &[entry]);
            }
            let _ = done.send(());
        })
    };

    std::thread::sleep(Duration::from_millis(20));
    storage.close().expect("close during stress");

    for _ in 0..3 {
        finished
            .recv_timeout(Duration::from_secs(30))
            .expect("threads must finish without deadlock");
    }
    finalizer.join().expect("finalizer");
    reader.join().expect("reader");
    writer.join().expect("writer");
}

#[test]
#[ignore = "waived: zvec 0.8.1 native direct handle maintenance can SIGABRT; the product path is serialized by the engine gate; see GC-TEST-COVERAGE.md"]
fn native_query_and_write_during_optimize_on_pinned_zvec() {
    use std::sync::Arc;

    let _guard = m3_test_guard();

    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = Arc::new(open(directory.path(), false));
    for index in 0..32 {
        let (file, entry) = fixture(
            Some(&storage),
            &format!("native-gate-{index}"),
            &format!("native gate {index}"),
            vec![1.0, 0.0, 0.0],
        );
        storage
            .replace_fixture_file(&file, std::slice::from_ref(&entry))
            .expect("write fixture");
    }
    storage.finalize_writes().expect("build initial index");
    let (directories, entities, files) =
        storage.scalar_handles_for_test().expect("checkout handles");

    let optimizer = std::thread::spawn(move || {
        for _ in 0..8 {
            directories.optimize().expect("optimize directories");
            entities.optimize().expect("optimize entities");
            files.optimize().expect("optimize files");
        }
    });
    let reader = {
        let storage = Arc::clone(&storage);
        std::thread::spawn(move || {
            for _ in 0..100 {
                storage
                    .search_fts("native gate", 10, None)
                    .expect("query during optimize");
                storage.list_files().expect("list during optimize");
            }
        })
    };
    let writer = {
        let storage = Arc::clone(&storage);
        std::thread::spawn(move || {
            for index in 0..20 {
                let (file, entry) = fixture(
                    Some(&storage),
                    &format!("native-gate-write-{index}"),
                    "native gate write",
                    vec![0.0, 1.0, 0.0],
                );
                storage
                    .replace_fixture_file(&file, std::slice::from_ref(&entry))
                    .expect("write during optimize");
            }
        })
    };

    optimizer.join().expect("optimizer");
    reader.join().expect("reader");
    writer.join().expect("writer");

    storage.finalize_writes().expect("finalize after gate");
    assert!(
        !storage
            .search_fts("native gate", 10, None)
            .expect("query after gate")
            .is_empty()
    );
    storage.close().expect("close");

    let storage = open(directory.path(), false);
    assert!(
        !storage
            .search_fts("native gate", 10, None)
            .expect("query after reopen")
            .is_empty()
    );
    storage.close().expect("close after reopen");
}

#[test]
fn read_write_session_opens_entity_and_fragment_collections_lazily() {
    let _guard = m3_test_guard();
    let directory = tempfile::tempdir().expect("fixture directory");
    {
        let storage = open(directory.path(), false);
        let (file, entry) = fixture(Some(&storage), "lazy-write", "alpha", vec![1.0, 0.0, 0.0]);
        storage
            .replace_fixture_file(&file, std::slice::from_ref(&entry))
            .expect("write file");
        assert_eq!(
            storage.opened_collections_for_test(),
            (true, true),
            "a write opens both retrieval collections"
        );
        assert!(storage.wrote_anything_for_test());
        storage.finalize_writes().expect("finalize");
        storage.close().expect("close");
    }

    // Reopened for a read-only diff: the native retrieval collections stay closed.
    let storage = open(directory.path(), false);
    let files = storage.list_files().expect("list files");
    assert_eq!(files.len(), 1, "stored file row is readable");
    assert_eq!(
        storage.opened_collections_for_test(),
        (false, false),
        "listing files must not open entity or fragment collections"
    );
    assert!(!storage.wrote_anything_for_test());
    storage.close().expect("close");
}

/// Qualification-only helper: compare stored vectors between two real indexes.
/// Run with `E2_VECTOR_INDEXES=a,b[,c]` and `--ignored`.
#[test]
#[ignore = "manual real-index vector equivalence"]
#[expect(
    clippy::too_many_lines,
    reason = "one self-contained qualification harness"
)]
#[expect(
    clippy::cast_precision_loss,
    reason = "diagnostic-only mean of a bounded vector count"
)]
fn e2_real_index_vector_equivalence() {
    use std::collections::BTreeMap;

    fn load_index(root: &Path) -> BTreeMap<String, (String, Vec<f32>)> {
        let storage = open(root, true);
        let reconciliation = root.join("reconciliation");
        let mut by_model: BTreeMap<(u32, String), Vec<String>> = BTreeMap::new();
        let mut entries = Vec::new();
        for item in fs::read_dir(&reconciliation).expect("reconciliation directory") {
            let item = item.expect("sidecar entry");
            let name = item.file_name().to_string_lossy().into_owned();
            let Some(hex) = name
                .strip_prefix("file-")
                .and_then(|name| name.strip_suffix(".json"))
            else {
                continue;
            };
            let Ok(id) = u32::from_str_radix(hex, 16) else {
                continue;
            };
            let Some(manifest) = storage
                .load_embedding_manifest(FileId::new(id))
                .expect("load sidecar")
            else {
                continue;
            };
            for entry in manifest.fragments() {
                by_model
                    .entry((id, entry.model.clone()))
                    .or_default()
                    .push(entry.fragment_id.clone());
                entries.push((entry.fragment_id.clone(), entry.model.clone()));
            }
        }
        let mut vectors = BTreeMap::new();
        for ((file_id, model), ids) in by_model {
            let loaded = storage
                .load_reusable_vectors(FileId::new(file_id), &model, &ids)
                .expect("load vectors");
            for (id, vector) in loaded {
                vectors.insert(id, vector);
            }
        }
        storage.close().expect("close storage");
        entries
            .into_iter()
            .filter_map(|(id, model)| vectors.remove(&id).map(|vector| (id, (model, vector))))
            .collect()
    }

    let roots = std::env::var("E2_VECTOR_INDEXES").expect("E2_VECTOR_INDEXES=a,b[,c]");
    let roots = roots.split(',').map(Path::new).collect::<Vec<_>>();
    assert!(roots.len() >= 2, "need at least reused and fresh indexes");
    let indexes = roots
        .iter()
        .map(|root| load_index(root))
        .collect::<Vec<_>>();
    let reused = &indexes[0];
    let fresh = &indexes[1];
    let fresh2 = indexes.get(2);

    let mut common = 0_usize;
    let mut exact_fp = 0_usize;
    let mut cosine = Vec::new();
    let mut max_abs = Vec::new();
    let mut norm_drift = Vec::new();
    for (id, (model, reused_vector)) in reused {
        let Some((fresh_model, fresh_vector)) = fresh.get(id) else {
            continue;
        };
        if model != fresh_model || reused_vector.len() != fresh_vector.len() {
            continue;
        }
        common += 1;
        let dot = reused_vector
            .iter()
            .zip(fresh_vector)
            .map(|(left, right)| left * right)
            .sum::<f32>();
        let left_norm = reused_vector.iter().map(|v| v * v).sum::<f32>().sqrt();
        let right_norm = fresh_vector.iter().map(|v| v * v).sum::<f32>().sqrt();
        cosine.push(dot / (left_norm * right_norm));
        max_abs.push(
            reused_vector
                .iter()
                .zip(fresh_vector)
                .map(|(left, right)| (left - right).abs())
                .fold(0.0_f32, f32::max),
        );
        norm_drift.push((left_norm - right_norm).abs());
        if crate::storage::manifest::vector_fingerprint(reused_vector)
            == crate::storage::manifest::vector_fingerprint(fresh_vector)
        {
            exact_fp += 1;
        }
    }

    let mut baseline = Vec::new();
    if let Some(fresh2) = fresh2 {
        for (id, (model, first)) in fresh {
            let Some((second_model, second)) = fresh2.get(id) else {
                continue;
            };
            if model != second_model || first.len() != second.len() {
                continue;
            }
            let dot = first
                .iter()
                .zip(second)
                .map(|(left, right)| left * right)
                .sum::<f32>();
            let left_norm = first.iter().map(|v| v * v).sum::<f32>().sqrt();
            let right_norm = second.iter().map(|v| v * v).sum::<f32>().sqrt();
            baseline.push(dot / (left_norm * right_norm));
        }
    }

    let summary = serde_json::json!({
        "reused_entries": reused.len(),
        "fresh_entries": fresh.len(),
        "common": common,
        "exact_vector_fingerprint": exact_fp,
        "cosine_min": cosine.iter().copied().fold(f32::INFINITY, f32::min),
        "cosine_mean": cosine.iter().sum::<f32>() / cosine.len().max(1) as f32,
        "max_abs_max": max_abs.iter().copied().fold(0.0_f32, f32::max),
        "norm_drift_max": norm_drift.iter().copied().fold(0.0_f32, f32::max),
        "fresh_fresh_cosine_min": baseline.iter().copied().fold(f32::INFINITY, f32::min),
        "fresh_fresh_cosine_mean": baseline.iter().sum::<f32>() / baseline.len().max(1) as f32,
        "fresh_fresh_pairs": baseline.len(),
    });
    println!("{summary}");
}

#[test]
fn gc_policy_uses_persisted_config_or_native_legacy_cap() {
    let _guard = m3_test_guard();
    let defaults = crate::domain::MaintenanceConfig::default_for_new_index();
    assert_eq!(
        gc_policy(Some(&defaults), 65_536),
        GcPolicy {
            min_garbage: 0.40,
            min_efficiency: 0.50,
            budget_docs: 65_536,
        }
    );
    let custom = crate::domain::MaintenanceConfig::new(32_768, 0.55, 0.70, 10_000)
        .expect("valid custom config");
    assert_eq!(
        gc_policy(Some(&custom), 32_768),
        GcPolicy {
            min_garbage: 0.55,
            min_efficiency: 0.70,
            budget_docs: 10_000,
        }
    );
    assert_eq!(
        gc_policy(None, 20_000),
        GcPolicy {
            min_garbage: 0.40,
            min_efficiency: 0.50,
            budget_docs: 20_000,
        }
    );
    assert!(crate::domain::MaintenanceConfig::new(999, 0.4, 0.5, 999).is_err());
    assert!(crate::domain::MaintenanceConfig::new(65_536, f64::NAN, 0.5, 65_536).is_err());
}

#[test]
fn configured_segment_cap_is_applied_to_every_new_native_collection() {
    let _guard = m3_test_guard();
    let directory = tempfile::tempdir().expect("workspace");
    let cap = 16_384;
    let config = crate::domain::MaintenanceConfig::new(cap, 0.4, 0.5, 8_192)
        .expect("valid maintenance config");
    let store = IndexStore::open_with_maintenance(
        WorkspaceIndexStorageOptions::ReadWrite {
            storage_path: directory.path().to_owned(),
            embeddings: vec![schema()],
        },
        Some(config),
    )
    .expect("create configured index");
    let caps = store
        .read(|state| {
            let (_, files) = state.files.maintenance_plan()?;
            let (_, directories) = state.directories.maintenance_plan()?;
            let (_, entities) = state.entities.maintenance_plan()?;
            let fragments = state
                .fragments
                .plans()?
                .into_iter()
                .map(|(_, _, cap)| cap)
                .collect::<Vec<_>>();
            Ok((files, directories, entities, fragments))
        })
        .expect("read native caps");
    assert_eq!(caps.0, cap);
    assert_eq!(caps.1, cap);
    assert_eq!(caps.2, cap);
    assert!(!caps.3.is_empty());
    assert!(caps.3.iter().all(|fragment_cap| *fragment_cap == cap));
    store.close().expect("close index");
}

#[test]
fn legacy_native_segment_caps_survive_open_without_manifest_config() {
    let _guard = m3_test_guard();
    let directory = tempfile::tempdir().expect("workspace");
    let cap = 10_000_000;
    let options = || WorkspaceIndexStorageOptions::ReadWrite {
        storage_path: directory.path().to_owned(),
        embeddings: vec![schema()],
    };
    let config = crate::domain::MaintenanceConfig::new(cap, 0.4, 0.5, cap)
        .expect("legacy native cap config");
    let store = IndexStore::open_with_maintenance(options(), Some(config))
        .expect("create legacy-cap collections");
    store.close().expect("close initial store");

    let reopened = IndexStore::open(options()).expect("open without persisted maintenance config");
    let caps = reopened
        .read(|state| {
            let (_, files) = state.files.maintenance_plan()?;
            let (_, directories) = state.directories.maintenance_plan()?;
            let (_, entities) = state.entities.maintenance_plan()?;
            let fragments = state
                .fragments
                .plans()?
                .into_iter()
                .map(|(_, _, cap)| cap)
                .collect::<Vec<_>>();
            Ok((files, directories, entities, fragments))
        })
        .expect("read persisted native caps");
    assert_eq!((caps.0, caps.1, caps.2), (cap, cap, cap));
    assert!(!caps.3.is_empty());
    assert!(caps.3.iter().all(|fragment_cap| *fragment_cap == cap));
    reopened.close().expect("close reopened store");
}

fn gc_test_plan(
    writing_docs: u64,
    segments: &[(u64, u64, u64, bool)],
) -> zg_zvec_fp16::MaintenancePlan {
    zg_zvec_fp16::MaintenancePlan {
        writing_docs,
        segments: segments
            .iter()
            .map(|&(id, physical_docs, live_docs, vector_index_ready)| {
                zg_zvec_fp16::MaintenanceSegment {
                    id: i32::try_from(id).expect("segment id"),
                    physical_docs,
                    live_docs,
                    vector_index_ready,
                }
            })
            .collect(),
    }
}

fn gc_test_policy(cap: u64) -> GcPolicy {
    GcPolicy {
        min_garbage: 0.40,
        min_efficiency: 0.50,
        budget_docs: cap,
    }
}

#[test]
fn gc_action_selection_covers_seal_build_evacuate_consolidate_and_drop() {
    // SEAL: the writing segment reached the cap.
    assert!(matches!(
        decide_maintenance_with_policy(&gc_test_plan(1_000, &[]), 1_000, gc_test_policy(1_000)),
        Some(MaintenanceAction::Seal)
    ));

    // BUILD_INDEXES: a persisted segment is missing its vector index.
    assert!(matches!(
        decide_maintenance_with_policy(
            &gc_test_plan(0, &[(1, 100, 100, false)]),
            1_000,
            gc_test_policy(1_000),
        ),
        Some(MaintenanceAction::BuildIndexes)
    ));

    // EVACUATE: a segment with 90% garbage and acceptable efficiency.
    assert!(matches!(
        decide_maintenance_with_policy(
            &gc_test_plan(0, &[(7, 100, 10, true)]),
            1_000,
            gc_test_policy(1_000),
        ),
        Some(MaintenanceAction::Evacuate(ids)) if ids == vec![7]
    ));

    // DROP is the all-dead case of EVACUATE; native retires the input segment.
    assert!(matches!(
        decide_maintenance_with_policy(
            &gc_test_plan(0, &[(9, 100, 0, true)]),
            1_000,
            gc_test_policy(1_000),
        ),
        Some(MaintenanceAction::Evacuate(ids)) if ids == vec![9]
    ));

    // CONSOLIDATE: five clean small segments exceed the dynamic target.
    let many = (1..=5).map(|id| (id, 10, 10, true)).collect::<Vec<_>>();
    assert!(matches!(
        decide_maintenance_with_policy(&gc_test_plan(0, &many), 100, gc_test_policy(100)),
        Some(MaintenanceAction::Consolidate(ids)) if ids.len() >= 2
    ));

    // No action for a single clean segment below the target.
    assert!(
        decide_maintenance_with_policy(
            &gc_test_plan(0, &[(1, 10, 10, true)]),
            100,
            gc_test_policy(100),
        )
        .is_none()
    );

    // A segment larger than the input budget is not rewritten.
    assert!(
        decide_maintenance_with_policy(
            &gc_test_plan(0, &[(1, 2_000, 200, true)]),
            1_000,
            gc_test_policy(1_000),
        )
        .is_none()
    );
}

#[test]
fn gc_cursor_visits_every_dirty_collection_without_starvation() {
    let mut cursor = 0_u8;
    let order = [
        DIRTY_FRAGMENTS,
        DIRTY_ENTITIES,
        DIRTY_FILES,
        DIRTY_DIRECTORIES,
    ];
    for expected in order {
        assert_eq!(next_gc_target(DIRTY_ALL, &mut cursor), expected);
    }
    // A partial dirty set skips clean collections and still advances.
    assert_eq!(next_gc_target(DIRTY_FILES, &mut cursor), DIRTY_FILES);
    assert_eq!(next_gc_target(DIRTY_FILES, &mut cursor), DIRTY_FILES);
    assert_eq!(next_gc_target(DIRTY_ALL, &mut cursor), DIRTY_DIRECTORIES);
    assert_eq!(next_gc_target(0, &mut cursor), 0);
}

#[test]
fn maintenance_lease_is_exclusive_and_released() {
    let _guard = m3_test_guard();
    set_maintenance_lease_test_force(true);
    let first = MaintenanceLease::try_acquire().expect("first lease");
    assert!(
        MaintenanceLease::try_acquire().is_none(),
        "a second maintenance owner must not enter"
    );
    drop(first);
    let second = MaintenanceLease::try_acquire().expect("lease after release");
    drop(second);
    set_maintenance_lease_test_force(false);
}

#[test]
fn gc_seal_and_evacuate_preserve_queries_and_drop_dead_segments() {
    let _guard = m3_test_guard();
    let _cap = SegmentCapGuard::new();

    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = open(directory.path(), false);
    let (alpha, alpha_entry) = fixture(
        Some(&storage),
        "alpha",
        "alpha orchard first",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&alpha, std::slice::from_ref(&alpha_entry))
        .expect("write alpha");
    storage.finalize_writes().expect("seal alpha");
    let (beta, beta_entry) = fixture(
        Some(&storage),
        "beta",
        "beta orchard second",
        vec![0.0, 1.0, 0.0],
    );
    storage
        .replace_fixture_file(&beta, std::slice::from_ref(&beta_entry))
        .expect("write beta");
    storage.finalize_writes().expect("seal beta");

    assert_eq!(
        storage
            .search_fts("orchard", 10, None)
            .expect("query before evacuation")
            .len(),
        2
    );
    assert_eq!(
        storage
            .search_vector("fixture/fixture-model", &[1.0, 0.0, 0.0], 10, None)
            .expect("vector query before evacuation")
            .len(),
        2
    );

    storage.delete_file(alpha.id()).expect("delete alpha");
    // The delete opens a tombstone segment; the first finalize seals it, the
    // next one is free to evacuate/drop the all-dead segment.
    storage.finalize_writes().expect("seal deletion tombstone");
    storage
        .finalize_writes()
        .expect("evacuate/drop the all-dead segment");

    let hits = storage
        .search_fts("orchard", 10, None)
        .expect("query after evacuation");
    assert_eq!(hits.len(), 1, "only the live row remains searchable");
    let vector_hits = storage
        .search_vector("fixture/fixture-model", &[1.0, 0.0, 0.0], 10, None)
        .expect("vector query after evacuation");
    assert_eq!(vector_hits.len(), 1, "the vector index still serves rows");
    let fragments = storage
        .read(|state| Ok(Arc::clone(&state.fragments)))
        .expect("fragment handle");
    let plans = fragments.plans().expect("plans after evacuation");
    let (name, plan, _) = plans.first().expect("fragment collection");
    let segments = plan.segments.len();
    if segments > 1 {
        // Exercise the native EVACUATE/DROP primitive directly: the plan
        // stats can lag a just-committed delete, but the action must retire it.
        let ids = plan
            .segments
            .iter()
            .map(|segment| segment.id as u64)
            .collect::<Vec<_>>();
        fragments
            .optimize_segments(name, &ids, 10)
            .expect("evacuate/drop native segments");
    }
    let after = fragments
        .plans()
        .expect("plans after native evacuation")
        .first()
        .expect("fragment collection")
        .1
        .segments
        .len();
    assert!(
        after <= 1,
        "the dropped segment must not remain in the plan: {after}"
    );
    storage.close().expect("close");
}

#[test]
fn gc_native_consolidation_merges_small_segments() {
    let _guard = m3_test_guard();
    let _cap = SegmentCapGuard::new();

    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = open(directory.path(), false);
    for index in 0..3 {
        let (file, entry) = fixture(
            Some(&storage),
            &format!("consolidate-{index}"),
            &format!("consolidate orchard {index}"),
            vec![1.0, 0.0, 0.0],
        );
        storage
            .replace_fixture_file(&file, std::slice::from_ref(&entry))
            .expect("write consolidation fixture");
        storage
            .finalize_writes()
            .expect("seal consolidation fixture");
    }
    let fragments = storage
        .read(|state| Ok(Arc::clone(&state.fragments)))
        .expect("fragment handle");
    let plans = fragments.plans().expect("plans before consolidation");
    let (name, plan, _) = plans.first().expect("fragment collection");
    assert!(
        plan.segments.len() >= 2,
        "need at least two segments to consolidate"
    );
    let before = plan.segments.len();
    let ids = plan
        .segments
        .iter()
        .map(|segment| segment.id as u64)
        .collect::<Vec<_>>();
    fragments
        .optimize_segments(name, &ids, 10)
        .expect("consolidate native segments");
    let after = fragments
        .plans()
        .expect("plans after consolidation")
        .first()
        .expect("fragment collection")
        .1
        .segments
        .len();
    assert!(
        after < before,
        "consolidation must merge segments: {before} -> {after}"
    );
    assert_eq!(
        storage
            .search_fts("consolidate orchard", 10, None)
            .expect("query after consolidation")
            .len(),
        3
    );
    storage.close().expect("close");
}

#[test]
fn gc_pending_marker_reopens_and_settles_without_losing_rows() {
    let _guard = m3_test_guard();
    let directory = tempfile::tempdir().expect("fixture directory");
    let storage = open(directory.path(), false);
    let (file, entry) = fixture(
        Some(&storage),
        "pending-gc",
        "pending gc orchard",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("write pending fixture");
    storage.finalize_writes().expect("initial finalize");
    let marker = directory.path().join("optimize.pending");
    fs::write(&marker, b"").expect("simulate interrupted maintenance");
    drop(storage);

    let reopened = open(directory.path(), false);
    reopened.finalize_writes().expect("settle recovered debt");
    assert!(!marker.exists(), "recovery must clear the debt marker");
    assert_eq!(
        reopened
            .search_fts("pending gc", 10, None)
            .expect("query after recovery")
            .len(),
        1
    );
    reopened.close().expect("close");
}

const GC_CRASH_CHILD: &str = "storage::store::tests::gc_kill_during_maintenance_child";
const GC_LEASE_CHILD: &str = "storage::store::tests::gc_lease_child_holds_the_file_lock";

#[test]
fn gc_kill_during_maintenance_child() {
    let Some(root) = std::env::var_os("ZG_TEST_GC_CRASH_ROOT") else {
        return;
    };
    let root = PathBuf::from(root);
    set_segment_cap_for_test(1);
    let storage = open(&root.join("storage"), false);
    let (file, entry) = fixture(
        Some(&storage),
        "crash-child",
        "crash child orchard",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("child write");
    set_dirty_optimize_test_hook(30_000, false);
    storage.finalize_writes().expect("child maintenance starts");
    loop {
        std::thread::park();
    }
}

#[test]
fn gc_kill_during_maintenance_reopens_and_settles() {
    let _guard = m3_test_guard();
    let directory = tempfile::tempdir().expect("fixture directory");
    let root = directory.path().to_path_buf();
    // Wait for the durable marker: it is written before maintenance work
    // starts, so its presence proves the kill lands inside the maintenance
    // window instead of racing the write that precedes the marker.
    let storage_path = root.join("storage");
    let marker = storage_path.join("optimize.pending");
    let log = root.join("gc-child.log");
    let log_file = fs::File::create(&log).expect("child log");
    let mut child = std::process::Command::new(std::env::current_exe().expect("test executable"))
        .args(["--exact", GC_CRASH_CHILD, "--nocapture", "--test-threads=1"])
        .env("ZG_TEST_GC_CRASH_ROOT", &root)
        .stdin(std::process::Stdio::null())
        .stdout(log_file.try_clone().expect("stdout log"))
        .stderr(log_file)
        .spawn()
        .expect("spawn GC child");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !marker.exists() {
        assert!(
            child.try_wait().expect("child status").is_none() && Instant::now() < deadline,
            "GC child did not reach maintenance: {}",
            fs::read_to_string(&log).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    child.kill().expect("kill GC child");
    assert!(!child.wait().expect("reap GC child").success());
    assert!(
        marker.exists(),
        "a killed maintenance pass must leave durable debt"
    );

    let reopened = open(&storage_path, false);
    reopened
        .finalize_writes()
        .expect("recovered maintenance settles");
    assert!(
        !storage_path.join("optimize.pending").exists(),
        "recovery must clear the debt"
    );
    assert_eq!(
        reopened
            .search_fts("crash child", 10, None)
            .expect("query after crash recovery")
            .len(),
        1
    );
    reopened.close().expect("close");
}

#[test]
fn gc_lease_child_holds_the_file_lock() {
    let Some(root) = std::env::var_os("ZG_TEST_GC_LEASE_ROOT") else {
        return;
    };
    let root = PathBuf::from(root);
    set_maintenance_lease_test_force(true);
    let _lease = MaintenanceLease::try_acquire().expect("child lease");
    fs::write(root.join("lease-ready"), b"ready").expect("signal lease ready");
    loop {
        std::thread::park();
    }
}

#[test]
fn gc_lease_is_exclusive_across_processes() {
    let _guard = m3_test_guard();
    let _cap = SegmentCapGuard::new();
    let directory = tempfile::tempdir().expect("fixture directory");
    let root = directory.path().to_path_buf();

    // Two pending but empty workspaces have no native action and must settle
    // while another process holds the machine-wide lease.
    let first_path = root.join("no-action-a");
    let second_path = root.join("no-action-b");
    let first = open(&first_path, false);
    let second = open(&second_path, false);
    for (storage, path) in [(&first, &first_path), (&second, &second_path)] {
        storage
            .write(|state| {
                state.needs_optimize = true;
                state.dirty = DIRTY_ALL;
                write_record(&state.optimize_marker, b"")
            })
            .expect("seed no-action debt");
        assert!(path.join("optimize.pending").exists());
    }

    // This workspace has a pending seal action that must be explicitly
    // deferred (not silently reported complete) while the child owns the lock.
    let action_path = root.join("action");
    let action = open(&action_path, false);
    let (first_file, first_entry) = fixture(
        Some(&action),
        "lease-cross-process-first",
        "lease cross process first",
        vec![1.0, 0.0, 0.0],
    );
    action
        .replace_fixture_file(&first_file, std::slice::from_ref(&first_entry))
        .expect("initial action write");
    action.finalize_writes().expect("initial action finalize");
    action.finalize_writes().expect("settle initial action");
    let (second_file, second_entry) = fixture(
        Some(&action),
        "lease-cross-process-second",
        "lease cross process second",
        vec![0.0, 1.0, 0.0],
    );
    action
        .replace_fixture_file(&second_file, std::slice::from_ref(&second_entry))
        .expect("write needing action");

    let ready = root.join("lease-ready");
    let mut child = ChildProcessGuard(
        std::process::Command::new(std::env::current_exe().expect("test executable"))
            .args(["--exact", GC_LEASE_CHILD, "--nocapture", "--test-threads=1"])
            .env("ZG_TEST_GC_LEASE_ROOT", &root)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn lease child"),
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    while !ready.exists() {
        assert!(
            child.0.try_wait().expect("child status").is_none() && Instant::now() < deadline,
            "lease child did not acquire the lock"
        );
        std::thread::sleep(Duration::from_millis(10));
    }

    let _force = MaintenanceLeaseForceGuard::new();
    assert!(
        MaintenanceLease::try_acquire().is_none(),
        "a second process must not acquire the maintenance lease"
    );
    first
        .finalize_writes()
        .expect("first no-action workspace settles");
    second
        .finalize_writes()
        .expect("second no-action workspace settles");
    assert!(!first_path.join("optimize.pending").exists());
    assert!(!second_path.join("optimize.pending").exists());

    let error = action
        .finalize_writes()
        .expect_err("action owner must report retryable deferral");
    assert_eq!(error.code(), EngineError::RESOURCE_BUSY);
    assert!(error.is_retryable());
    assert!(action_path.join("optimize.pending").exists());
    let (dirty, pending) = action
        .read(|state| Ok((state.dirty, state.needs_optimize)))
        .expect("deferred action state");
    assert_ne!(dirty & DIRTY_FRAGMENTS, 0);
    assert!(pending);

    child.0.kill().expect("kill lease child");
    assert!(!child.0.wait().expect("reap lease child").success());
    let after = MaintenanceLease::try_acquire().expect("lease after child exit");
    drop(after);
    action
        .finalize_writes()
        .expect("retry deferred action after lease release");
    assert!(!action_path.join("optimize.pending").exists());

    first.close().expect("close first");
    second.close().expect("close second");
    action.close().expect("close action workspace");
}

#[test]
fn no_action_passes_settle_without_machine_lease() {
    let _guard = m3_test_guard();
    let first_dir = tempfile::tempdir().expect("first workspace");
    let second_dir = tempfile::tempdir().expect("second workspace");
    let first_marker = first_dir.path().join("optimize.pending");
    let second_marker = second_dir.path().join("optimize.pending");
    // Simulate durable retry markers whose plans now contain no eligible action.
    let first = open(first_dir.path(), false);
    let second = open(second_dir.path(), false);
    for storage in [&first, &second] {
        storage
            .write(|state| {
                state.needs_optimize = true;
                state.dirty = DIRTY_ALL;
                write_record(&state.optimize_marker, b"")
            })
            .expect("seed settled maintenance debt");
    }
    let _busy = MaintenanceLeaseBusyGuard::new();
    first
        .finalize_writes()
        .expect("no-action first workspace should settle while lease is busy");
    second
        .finalize_writes()
        .expect("no-action second workspace should settle while lease is busy");
    assert!(!first_marker.exists(), "first marker should be settled");
    assert!(!second_marker.exists(), "second marker should be settled");
    assert_eq!(first.read(|state| Ok(state.dirty)).expect("first state"), 0);
    assert_eq!(
        second.read(|state| Ok(state.dirty)).expect("second state"),
        0
    );
    drop(_busy);
    first.close().expect("close first");
    second.close().expect("close second");
}

#[test]
fn busy_action_flushes_and_retains_retryable_debt() {
    let _guard = m3_test_guard();
    let _cap = SegmentCapGuard::new();
    let directory = tempfile::tempdir().expect("workspace");
    let storage = open(directory.path(), false);
    let (first, first_entry) = fixture(
        Some(&storage),
        "lease-action-first",
        "lease action first",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&first, std::slice::from_ref(&first_entry))
        .expect("initial write");
    storage.finalize_writes().expect("initial finalize");
    storage.finalize_writes().expect("settle initial action");

    let (second, second_entry) = fixture(
        Some(&storage),
        "lease-action-second",
        "lease action second",
        vec![0.0, 1.0, 0.0],
    );
    storage
        .replace_fixture_file(&second, std::slice::from_ref(&second_entry))
        .expect("second write");
    let marker = directory.path().join("optimize.pending");
    {
        let _busy = MaintenanceLeaseBusyGuard::new();
        let error = storage
            .finalize_writes()
            .expect_err("selected action should defer while lease is busy");
        assert_eq!(error.code(), EngineError::RESOURCE_BUSY);
        assert!(error.is_retryable());
        assert!(marker.exists(), "deferred action must retain its marker");
        assert_eq!(storage.list_files().expect("flushed file rows").len(), 2);
        let (dirty, needs_optimize, optimizing) = storage
            .read(|state| Ok((state.dirty, state.needs_optimize, state.optimizing)))
            .expect("deferred state");
        assert_ne!(dirty & DIRTY_FRAGMENTS, 0, "acted collection stays dirty");
        assert!(needs_optimize, "retry intent remains set");
        assert!(!optimizing, "deferred finalization releases its local gate");
    }
    storage
        .finalize_writes()
        .expect("retry after lease becomes available");
    assert!(!marker.exists(), "successful retry clears the marker");
    let hits = storage
        .search_fts("lease action second", 10, None)
        .expect("query after retry");
    assert!(
        hits.iter().any(|hit| hit.file_id == second.id()),
        "the retried action must leave the second file searchable"
    );
    storage.close().expect("close");
}

#[test]
fn forced_fresh_index_maintenance_bypasses_machine_lease() {
    let _guard = m3_test_guard();
    let directory = tempfile::tempdir().expect("workspace");
    let storage = open(directory.path(), false);
    storage
        .force_maintenance()
        .expect("force initial maintenance");
    let (file, entry) = fixture(
        Some(&storage),
        "lease-forced-fresh",
        "lease forced fresh vector",
        vec![1.0, 0.0, 0.0],
    );
    storage
        .replace_fixture_file(&file, std::slice::from_ref(&entry))
        .expect("write fresh index");
    let marker = directory.path().join("optimize.pending");
    let _busy = MaintenanceLeaseBusyGuard::new();
    storage
        .finalize_writes()
        .expect("forced fresh-index maintenance must bypass the global lease");
    assert!(
        !marker.exists(),
        "fresh index should not leave a debt marker"
    );
    assert_eq!(
        storage
            .search_vector("fixture/fixture-model", &[1.0, 0.0, 0.0], 10, None)
            .expect("query fresh vector index")
            .len(),
        1
    );
}
