use std::time::Instant;

use super::*;
use crate::domain::model::EmbeddingMetric;
use crate::domain::{
    ByteRange, CodeMetadata, Content, EntityFragment, EntityId, EntityMetadata, FileSnapshot,
    FragmentId, Range, SourcePath, SymbolType, TextRange,
};
use crate::storage::{
    path::encode_path,
    types::StoragePathFilter,
    zvec::{doc_key, fetch_map, native, string_field, write_docs},
};
use zvec_rust::{Doc, SearchQuery};

#[test]
fn fresh_staging_marker_blocks_open_until_forced_finalize() {
    let interrupted = tempfile::tempdir().expect("interrupted staging root");
    let interrupted_path = interrupted.path().to_path_buf();
    let store = IndexStore::open_with(
        WorkspaceIndexStorageOptions::ReadWrite {
            storage_path: interrupted_path.clone(),
            embeddings: vec![model()],
        },
        StoreMode::BulkIngestion,
        None,
    )
    .expect("open fresh stage");
    let marker = interrupted_path.join(FRESH_STAGING_MARKER);
    assert!(marker.is_file());
    drop(store);
    assert!(
        IndexStore::open(WorkspaceIndexStorageOptions::ReadOnly {
            storage_path: interrupted_path,
        })
        .is_err()
    );

    let published = tempfile::tempdir().expect("publish staging root");
    let published_path = published.path().to_path_buf();
    let store = IndexStore::open_with(
        WorkspaceIndexStorageOptions::ReadWrite {
            storage_path: published_path.clone(),
            embeddings: vec![model()],
        },
        StoreMode::BulkIngestion,
        None,
    )
    .expect("open fresh stage");
    store.force_maintenance().expect("force all staging work");
    store.finalize_writes().expect("finish staged indexes");
    assert!(!published_path.join(FRESH_STAGING_MARKER).exists());
    drop(store);
    let reader = IndexStore::open(WorkspaceIndexStorageOptions::ReadOnly {
        storage_path: published_path,
    })
    .expect("open finalized generation");
    drop(reader);
}

fn model() -> EmbeddingModelInfo {
    EmbeddingModelInfo::new(
        crate::domain::model::ModelInfo::new(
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

fn assert_no_wal_files(root: &Path) {
    for entry in std::fs::read_dir(root).expect("read storage directory") {
        let path = entry.expect("read storage entry").path();
        if path.is_dir() {
            assert_no_wal_files(&path);
        } else {
            assert_ne!(
                path.extension().and_then(|extension| extension.to_str()),
                Some("wal"),
                "fresh staged collection unexpectedly created a WAL: {}",
                path.display()
            );
        }
    }
}

fn metadata_store(path: &Path) -> IndexStore {
    IndexStore::open(WorkspaceIndexStorageOptions::ReadWrite {
        storage_path: path.to_owned(),
        embeddings: vec![model()],
    })
    .expect("metadata storage")
}

impl IndexStore {
    fn apply_fixture_records(
        &self,
        file: &FileRecord,
        entities: &[Entity],
        entries: &[IndexedFragment],
    ) -> EngineResult<()> {
        assert_eq!(
            self.resolve_file_ids(&[file.relative_path().to_path_buf()])?,
            [file.id()]
        );
        let shared = self.shared()?;
        validate_batch(file, entities, entries, &shared.schema)?;
        self.write(|state| {
            super::replace_file(state, file, entities, entries, &FileGraphResult::default())
        })
    }
}

fn entity_document(store: &IndexStore, id: &str) -> Doc {
    store
        .read(|state| {
            Ok(fetch_map(state.entities.collection(), &[id.to_owned()])?
                .remove(id)
                .expect("stored entity"))
        })
        .expect("fetch entity")
}

fn fragment_document(store: &IndexStore, model: &str, id: &str) -> Doc {
    store
        .read(|state| {
            Ok(
                fetch_map(state.fragments.collection(model)?, &[id.to_owned()])?
                    .remove(id)
                    .expect("stored fragment"),
            )
        })
        .expect("fetch fragment")
}

fn file(id: u32, path: impl Into<PathBuf>) -> FileRecord {
    FileRecord::new(
        FileId::new(id),
        crate::domain::SourcePath::new(path).expect("source path"),
        FileSnapshot {
            size_bytes: 100,
            modified_epoch_ms: None,
            content_hash: Some(crate::utils::sha256(b"fixture-hash")),
        },
        FileIndexStatus::Indexed {
            indexed_epoch_ms: 1,
            entity_count: 1,
        },
    )
    .expect("file record")
}

fn metadata_fragments(
    file_id: u32,
    label: &str,
) -> (FileRecord, Vec<Entity>, Vec<IndexedFragment>) {
    let source = file(file_id, "harvest.rs");
    let mut text = "Harvest outline".to_owned();
    text.push_str(&" ".repeat(20 - text.len()));
    text.push_str("orchard fruit");
    text.push_str(&" ".repeat(40 - text.len()));
    text.push_str(label);
    text.push_str(&" ".repeat(100 - text.len()));
    let content = Content::Text(text);
    let source_range =
        Range::Text(TextRange::from_coordinates(0, 100, 1, 1, 0, 100).expect("owner range"));
    let id = EntityId::new(source.id(), &content, source_range).expect("entity id");
    let owner = Entity::new(
        id.clone(),
        source.id(),
        source_range,
        content,
        Some(EntityMetadata::Code(CodeMetadata {
            symbol_type: Some(SymbolType::Function),
            symbol_name: Some("harvest 春'\\crop".into()),
            scope: Some("Garden".into()),
            signature: Some("pub async fn harvest() -> Crop".into()),
            visibility: None,
            language: None,
            documentation: Some("Produces the seasonal crop.".into()),
        })),
        vec![
            EntityFragment {
                id: FragmentId::new(&id, 0),
                range: Range::Byte(ByteRange::new(0, 15).expect("ordered byte offsets")),
            },
            EntityFragment {
                id: FragmentId::new(&id, 1),
                range: Range::Byte(ByteRange::new(20, 40).expect("ordered byte offsets")),
            },
        ],
    )
    .expect("valid entity");
    let entries = owner
        .fragments()
        .iter()
        .zip([vec![0.0, 1.0, 0.0], vec![1.0, 0.0, 0.0]])
        .map(|(fragment, vector)| IndexedFragment {
            model: "fixture/fixture".into(),
            entity_id: owner.id().clone(),
            fragment_id: fragment.id.clone(),
            input_fingerprint: crate::utils::sha256_hex(fragment.id.as_str().as_bytes()),
            vector,
            vector_reused: false,
        })
        .collect();
    (source, vec![owner], entries)
}

#[test]
fn compact_search_rank_data_matches_full_load_across_fetch_batches() {
    const ENTITY_COUNT: usize = 65;
    let home = tempfile::tempdir().expect("storage");
    let store = metadata_store(home.path());
    let source = file(0, "src/batched-rank.rs");
    let mut entities = Vec::with_capacity(ENTITY_COUNT);
    let mut entries = Vec::with_capacity(ENTITY_COUNT);
    for index in 0..ENTITY_COUNT {
        let content = Content::Text(format!("orchard entity_{index} harvest"));
        let id = EntityId::new(source.id(), &content, Range::Full).expect("entity id");
        let fragment = EntityFragment {
            id: FragmentId::new(&id, 0),
            range: Range::Full,
        };
        entities.push(
            Entity::new(
                id.clone(),
                source.id(),
                Range::Full,
                content,
                None,
                vec![fragment.clone()],
            )
            .expect("entity"),
        );
        entries.push(IndexedFragment {
            model: "fixture/fixture".to_owned(),
            entity_id: id,
            fragment_id: fragment.id.clone(),
            input_fingerprint: crate::utils::sha256_hex(fragment.id.as_str().as_bytes()),
            vector: vec![0.0, 1.0, 0.0],
            vector_reused: false,
        });
    }
    store
        .apply_fixture_records(&source, &entities, &entries)
        .expect("write multi-batch fixture");
    let hits = store
        .search_fts("orchard", ENTITY_COUNT, None)
        .expect("search fixture");
    assert_eq!(hits.len(), ENTITY_COUNT);

    let full = store.load_search_hits(&hits).expect("full result load");
    let compact = store
        .load_search_rank_data(&hits)
        .expect("bounded rank data load");
    assert_eq!(compact.entities.len(), full.entities.len());
    assert_eq!(compact.fragment_owners.len(), full.fragment_index.len());
    for (id, stored) in &full.entities {
        let view = compact.entities.get(id).expect("compact entity");
        assert_eq!(view.file.snapshot(), stored.file.snapshot());
        assert_eq!(view.source_range, stored.entity.source_range());
        assert_eq!(view.metadata, stored.entity.metadata().cloned());
    }
    let expected_owners = full
        .fragment_index
        .iter()
        .map(|(fragment_id, (owner, _))| (fragment_id.clone(), owner.clone()))
        .collect::<std::collections::HashMap<_, _>>();
    assert_eq!(compact.fragment_owners, expected_owners);
}

#[cfg(target_os = "linux")]
fn proc_memory_field<'a>(contents: &'a str, name: &str) -> &'a str {
    contents
        .lines()
        .find_map(|line| line.strip_prefix(name).map(str::trim))
        .unwrap_or("unavailable")
}

#[cfg(target_os = "linux")]
fn process_memory_snapshot() -> String {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let rollup = std::fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default();
    format!(
        "rss_kib={} pss_kib={} swap_kib={}",
        proc_memory_field(&status, "VmRSS:"),
        proc_memory_field(&rollup, "Pss:"),
        proc_memory_field(&status, "VmSwap:"),
    )
}

#[cfg(not(target_os = "linux"))]
fn process_memory_snapshot() -> String {
    "rss_kib=unavailable pss_kib=unavailable swap_kib=unavailable".into()
}

#[test]
#[ignore = "controlled native bulk-writer batch-size probe; run explicitly with resource receipts"]
fn probe_bulk_writer_batch_sizes() {
    const FILES: usize = 128;
    const FRAGMENTS_PER_FILE: usize = 16;
    const SOURCE_BYTES: usize = 2_048;
    let cases = [
        (8, 1_024),
        (16, 1_024),
        (32, 1_024),
        (64, 1_024),
        (64, 512),
        (64, 2_048),
    ];
    let mut manifest = Vec::new();
    for file_index in 0..FILES {
        let prefix = format!("probe file {file_index:05} ");
        manifest.extend_from_slice(prefix.as_bytes());
        manifest.extend(std::iter::repeat_n(b'x', SOURCE_BYTES - prefix.len()));
    }
    let corpus_hash = crate::utils::sha256_hex(&manifest);
    eprintln!(
        "BULK_PROBE dataset=v1 sha256={corpus_hash} files={FILES} fragments_per_file={FRAGMENTS_PER_FILE} source_bytes={SOURCE_BYTES} cases={cases:?}"
    );

    for (file_limit, document_limit) in cases {
        let memory_before = process_memory_snapshot();
        let temporary = tempfile::tempdir().expect("probe storage root");
        let store = IndexStore::open_with(
            WorkspaceIndexStorageOptions::ReadWrite {
                storage_path: temporary.path().to_path_buf(),
                embeddings: vec![model()],
            },
            StoreMode::BulkIngestion,
            None,
        )
        .expect("probe store");
        let paths = (0..FILES)
            .map(|index| PathBuf::from(format!("probe/file-{index:05}.txt")))
            .collect::<Vec<_>>();
        let ids = store
            .resolve_file_ids(&paths)
            .expect("allocate probe file IDs");
        let records = ids
            .into_iter()
            .zip(paths)
            .enumerate()
            .map(|(index, (id, path))| {
                let prefix = format!("probe file {index:05} ");
                let text = format!("{prefix}{}", "x".repeat(SOURCE_BYTES - prefix.len()));
                let content_hash = crate::utils::sha256(text.as_bytes());
                let content = Content::Text(text);
                let entity_id = EntityId::new(id, &content, Range::Full).expect("probe entity ID");
                let fragments = (0..FRAGMENTS_PER_FILE)
                    .map(|ordinal| EntityFragment {
                        id: FragmentId::new(
                            &entity_id,
                            u32::try_from(ordinal).expect("probe fragment ordinal"),
                        ),
                        range: Range::Byte(
                            ByteRange::new(
                                u64::try_from(ordinal * SOURCE_BYTES / FRAGMENTS_PER_FILE)
                                    .expect("probe range start"),
                                u64::try_from((ordinal + 1) * SOURCE_BYTES / FRAGMENTS_PER_FILE)
                                    .expect("probe range end"),
                            )
                            .expect("probe fragment range"),
                        ),
                    })
                    .collect::<Vec<_>>();
                let entity = Entity::new(
                    entity_id.clone(),
                    id,
                    Range::Full,
                    content,
                    None,
                    fragments.clone(),
                )
                .expect("probe entity");
                let entries = fragments
                    .into_iter()
                    .enumerate()
                    .map(|(_ordinal, fragment)| IndexedFragment {
                        entity_id: entity_id.clone(),
                        fragment_id: fragment.id,
                        model: "fixture/fixture".into(),
                        input_fingerprint: String::new(),
                        vector: vec![0.0, 1.0, 0.0],
                        vector_reused: false,
                    })
                    .collect::<Vec<_>>();
                let file = FileRecord::new(
                    id,
                    SourcePath::new(path).expect("probe source path"),
                    FileSnapshot {
                        size_bytes: SOURCE_BYTES as u64,
                        modified_epoch_ms: None,
                        content_hash: Some(content_hash),
                    },
                    FileIndexStatus::Indexed {
                        indexed_epoch_ms: 1,
                        entity_count: 1,
                    },
                )
                .expect("probe file");
                (file, vec![entity], entries)
            })
            .collect::<Vec<_>>();
        let graph = FileGraphResult::default();
        let mut ingest_micros = Vec::new();
        let mut batch_files = Vec::new();
        let mut batch_documents = Vec::new();
        let ingest_started = Instant::now();
        let mut start = 0;
        while start < records.len() {
            let mut end = start;
            let mut documents = 0;
            while end < records.len() {
                let row = &records[end];
                documents += 1 + row.1.len() + row.2.len();
                end += 1;
                if end - start >= file_limit || documents >= document_limit {
                    break;
                }
            }
            let inputs = records[start..end]
                .iter()
                .map(|(file, entities, entries)| BulkIngestFile {
                    file,
                    entities,
                    entries,
                    graph: &graph,
                })
                .collect::<Vec<_>>();
            let batch_started = Instant::now();
            let results = store.bulk_ingest_files(&inputs).expect("bulk batch");
            assert!(results.into_iter().all(|result| result.is_ok()));
            ingest_micros.push(
                u64::try_from(batch_started.elapsed().as_micros())
                    .expect("short probe batch duration fits u64 microseconds"),
            );
            batch_files.push(end - start);
            batch_documents.push(documents);
            start = end;
        }
        let ingest_elapsed = ingest_started.elapsed();
        let finalize_started = Instant::now();
        store
            .force_maintenance()
            .expect("force fresh-build maintenance");
        store
            .finalize_writes_detailed()
            .expect("finalize probe index");
        let finalize_elapsed = finalize_started.elapsed();
        let close_started = Instant::now();
        store.close().expect("close probe index");
        let close_elapsed = close_started.elapsed();
        let memory_after = process_memory_snapshot();
        ingest_micros.sort_unstable();
        let percentile = |percent: usize| ingest_micros[(ingest_micros.len() - 1) * percent / 100];
        eprintln!(
            "BULK_PROBE_RESULT files_limit={file_limit} documents_limit={document_limit} batches={} batch_files_min={} batch_files_max={} batch_documents_min={} batch_documents_max={} ingest_ms={} batch_p50_us={} batch_p95_us={} finalize_ms={} close_ms={} memory_before=[{memory_before}] memory_after=[{memory_after}]",
            ingest_micros.len(),
            batch_files.iter().min().unwrap_or(&0),
            batch_files.iter().max().unwrap_or(&0),
            batch_documents.iter().min().unwrap_or(&0),
            batch_documents.iter().max().unwrap_or(&0),
            ingest_elapsed.as_millis(),
            percentile(50),
            percentile(95),
            finalize_elapsed.as_millis(),
            close_elapsed.as_millis(),
        );
    }
}

#[test]
fn fresh_build_bulk_ingestion_streams_a_single_file_larger_than_the_native_row_limit() {
    let temporary = tempfile::tempdir().expect("temporary storage");
    let store = IndexStore::open_with(
        WorkspaceIndexStorageOptions::ReadWrite {
            storage_path: temporary.path().to_path_buf(),
            embeddings: vec![model()],
        },
        StoreMode::BulkIngestion,
        None,
    )
    .expect("fresh-build store");
    let file_id = store
        .resolve_file_ids(&[PathBuf::from("large.rs")])
        .expect("allocate file ID")[0];
    let mut source = file(file_id.get(), "large.rs");
    source
        .set_index_status(FileIndexStatus::NotIndexed)
        .expect("fresh file starts unindexed");
    let row_count = BULK_INGEST_NATIVE_ROW_LIMIT + 17;
    let mut entities = Vec::with_capacity(row_count);
    let mut entries = Vec::with_capacity(row_count);
    for ordinal in 0..row_count {
        let content = Content::Text(format!("boundedmarker {ordinal}"));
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
            entity_id,
            fragment_id: fragment.id,
            model: "fixture/fixture".into(),
            input_fingerprint: String::new(),
            vector: vec![0.0, 1.0, 0.0],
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

    let result = store
        .bulk_ingest_files(&[input])
        .expect("large file is ingested in bounded native-doc slices");

    assert_eq!(result.len(), 1);
    assert!(result[0].is_ok());
    assert!(matches!(
        store.list_files().expect("stored file")[0].index_status(),
        FileIndexStatus::Indexed { entity_count, .. } if *entity_count == row_count as u64
    ));
    // Fresh builds force-seal before querying (production contract).
    store.force_maintenance().expect("force seal");
    store.finalize_writes().expect("seal writing segment");
    assert_eq!(
        store
            .search_fts("boundedmarker", row_count + 1, None)
            .expect("search indexed rows")
            .len(),
        row_count
    );
    store.close().expect("close build store");
}

#[test]
#[ignore = "controlled F3 probe: one term occurring 2500x in each of 8000 fragments crosses the native 16 MiB bulk-merge batch mid-term (positions alone exceed the cap); run explicitly with --ignored"]
fn f3_bulk_fts_midterm_flush_preserves_common_term_postings() {
    let temporary = tempfile::tempdir().expect("temporary storage");
    let store = IndexStore::open_with(
        WorkspaceIndexStorageOptions::ReadWrite {
            storage_path: temporary.path().to_path_buf(),
            embeddings: vec![model()],
        },
        StoreMode::BulkIngestion,
        None,
    )
    .expect("fresh-build store");
    let file_id = store
        .resolve_file_ids(&[PathBuf::from("common.rs")])
        .expect("allocate file ID")[0];
    let mut source = file(file_id.get(), "common.rs");
    source
        .set_index_status(FileIndexStatus::NotIndexed)
        .expect("fresh file starts unindexed");
    const DOCS: usize = 8_000;
    const COMMON_REPEATS: usize = 2_500;
    // Every fragment contributes ~2.5 KB of packed positions for the same
    // term, so the bulk merge crosses its 16 MiB write-batch cap in the
    // middle of this term's posting list (8,000 x ~2,574 B > 16 MiB even
    // at the 1-byte-per-position delta-varint lower bound).
    let common = "commonterm ".repeat(COMMON_REPEATS);
    let mut entities = Vec::with_capacity(DOCS);
    let mut entries = Vec::with_capacity(DOCS);
    for ordinal in 0..DOCS {
        let content = Content::Text(format!("{common}uniqmarker{ordinal}"));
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
            entity_id,
            fragment_id: fragment.id,
            model: "fixture/fixture".into(),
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
    let result = store
        .bulk_ingest_files(&[input])
        .expect("ingest common-term fragments");
    assert!(result[0].is_ok(), "bulk ingest: {:?}", result[0]);
    // Fresh builds force-seal before querying (production contract); the
    // seal runs the bulk merge this test targets.
    store.force_maintenance().expect("force seal");
    store.finalize_writes().expect("seal writing segment");
    assert_eq!(
        store
            .search_fts("commonterm", DOCS + 1, None)
            .expect("search common term after seal")
            .len(),
        DOCS,
        "mid-term batch flush must not lose or duplicate postings"
    );
    assert_eq!(
        store
            .search_fts("uniqmarker4242", 10, None)
            .expect("search unique term after seal")
            .len(),
        1,
        "unique term postings survive the same merge"
    );
    // A phrase query reads the positions column family, unlike the term
    // searches above: positions flushed mid-term must be complete, or
    // adjacent occurrences stop matching.
    let phrase_hits = store
        .read(|state| {
            let collection = state.fragments.collection("fixture/fixture")?;
            let mut fts = native(zvec_rust::Fts::new(), "create phrase request")?;
            native(
                fts.set_query_string("\"commonterm commonterm\""),
                "set phrase query",
            )?;
            let query = native(
                SearchQuery::fts("text", &fts, DOCS as i32 + 1),
                "create phrase query",
            )?;
            Ok(collection
                .query(&query)
                .map_err(|error| EngineError::storage_failure(format!("phrase search: {error}")))?)
        })
        .expect("phrase search after seal");
    assert_eq!(
        phrase_hits.len(),
        DOCS,
        "positions written by the mid-term flush must survive the merge"
    );
    store.close().expect("close build store");
    // Reopen: the sealed marker must be present and the segment openable.
    let reopened = metadata_store(temporary.path());
    assert_eq!(
        reopened
            .search_fts("commonterm", DOCS + 1, None)
            .expect("search common term after reopen")
            .len(),
        DOCS
    );
}

#[test]
fn fresh_build_bulk_ingestion_writes_multiple_files_without_replacement() {
    let temporary = tempfile::tempdir().expect("temporary storage");
    let store = IndexStore::open_with(
        WorkspaceIndexStorageOptions::ReadWrite {
            storage_path: temporary.path().to_path_buf(),
            embeddings: vec![model()],
        },
        StoreMode::BulkIngestion,
        None,
    )
    .expect("fresh-build store");
    let paths = [
        PathBuf::from("a.txt"),
        PathBuf::from("b.txt"),
        PathBuf::from("c.txt"),
    ];
    let file_ids = store.resolve_file_ids(&paths).expect("allocate file IDs");
    let mut rows = Vec::new();
    for (position, (id, path)) in file_ids
        .into_iter()
        .zip(["a.txt", "b.txt", "c.txt"])
        .enumerate()
    {
        let mut source = file(id.get(), path);
        source
            .set_index_status(FileIndexStatus::NotIndexed)
            .expect("fresh source starts unindexed");
        let content = Content::Text(format!("bulk source {id}"));
        let entity_id = EntityId::new(source.id(), &content, Range::Full).expect("entity ID");
        let fragment = EntityFragment {
            id: FragmentId::new(&entity_id, 0),
            range: Range::Full,
        };
        let entity = Entity::new(
            entity_id.clone(),
            source.id(),
            Range::Full,
            content,
            None,
            vec![fragment.clone()],
        )
        .expect("entity");
        let entry = IndexedFragment {
            entity_id,
            fragment_id: fragment.id,
            model: "fixture/fixture".into(),
            input_fingerprint: String::new(),
            vector: if position == 1 {
                vec![1.0]
            } else {
                vec![1.0, 0.0, 0.0]
            },
            vector_reused: false,
        };
        rows.push((source, vec![entity], vec![entry]));
    }
    let empty_graph = FileGraphResult::default();
    let inputs = rows
        .iter()
        .map(|(file, entities, entries)| BulkIngestFile {
            file,
            entities,
            entries,
            graph: &empty_graph,
        })
        .collect::<Vec<_>>();

    let result = store.bulk_ingest_files(&inputs).expect("bulk write");

    assert_no_wal_files(temporary.path());
    store.force_maintenance().expect("force seal");
    store.finalize_writes().expect("flush WAL-free staged rows");
    assert_no_wal_files(temporary.path());
    assert_eq!(result.len(), 3);
    assert!(result[0].is_ok());
    assert!(result[1].is_err(), "invalid vector is isolated to its file");
    assert!(result[2].is_ok());
    let stored_files = store.list_files().expect("stored files");
    assert_eq!(stored_files.len(), 2);
    assert!(stored_files.iter().all(|file| matches!(
        file.index_status(),
        FileIndexStatus::Indexed {
            entity_count: 1,
            ..
        }
    )));
    assert_eq!(
        store
            .search_fts("bulk", 10, None)
            .expect("bulk search")
            .len(),
        2
    );
    store.close().expect("close build store");
}

#[test]
fn fresh_build_retry_replaces_a_previously_failed_file_status() {
    let temporary = tempfile::tempdir().expect("temporary storage");
    let store = IndexStore::open_with(
        WorkspaceIndexStorageOptions::ReadWrite {
            storage_path: temporary.path().to_path_buf(),
            embeddings: vec![model()],
        },
        StoreMode::BulkIngestion,
        None,
    )
    .expect("fresh-build store");
    let file_id = store
        .resolve_file_ids(&[PathBuf::from("unreadable.xml")])
        .expect("allocate file ID")[0];
    let mut source = file(file_id.get(), "unreadable.xml");
    source
        .set_index_status(FileIndexStatus::NotIndexed)
        .expect("fresh file starts unindexed");

    let first_error = "prepare: permission denied";
    store
        .mark_file_failed(&source, first_error)
        .expect("persist first failed attempt");
    let mut retry = source;
    retry
        .set_index_status(FileIndexStatus::Failed {
            error: first_error.to_owned(),
        })
        .expect("retry keeps prior failure status");
    let retry_error = "prepare: permission denied on retry";
    store
        .mark_file_failed(&retry, retry_error)
        .expect("replace prior failed status in the private generation");

    let stored = store.list_files().expect("list staged file records");
    assert_eq!(stored.len(), 1);
    assert_eq!(
        stored[0].index_status(),
        &FileIndexStatus::Failed {
            error: retry_error.to_owned(),
        }
    );
    store.close().expect("close fresh-build store");
}

#[test]
fn bulk_rollover_builds_first_segment_and_lazy_loads_on_search() {
    let temporary = tempfile::tempdir().expect("temporary storage");
    let store = IndexStore::open_with(
        WorkspaceIndexStorageOptions::ReadWrite {
            storage_path: temporary.path().to_path_buf(),
            embeddings: vec![model()],
        },
        StoreMode::BulkIngestion,
        None,
    )
    .expect("fresh-build store");
    let file_id = store
        .resolve_file_ids(&[PathBuf::from("large.rs")])
        .expect("allocate file ID")[0];
    let mut source = file(file_id.get(), "large.rs");
    source
        .set_index_status(FileIndexStatus::NotIndexed)
        .expect("fresh file starts unindexed");
    // Exceeds the native per-segment cap (65,536): rows below the cap land
    // in the first segment, which rollover builds and unloads; rows above
    // it stay in the writing segment with distinguishable vectors.
    let row_count = 70_000usize;
    let mut entities = Vec::with_capacity(row_count);
    let mut entries = Vec::with_capacity(row_count);
    for ordinal in 0..row_count {
        let content = Content::Text(format!("rollovermarker {ordinal}"));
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
            entity_id,
            fragment_id: fragment.id,
            model: "fixture/fixture".into(),
            input_fingerprint: String::new(),
            vector: if ordinal < 65_536 {
                vec![1.0, 0.0, 0.0]
            } else {
                vec![0.0, 1.0, 0.0]
            },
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
    let result = store
        .bulk_ingest_files(&[input])
        .expect("bulk ingest across segment rollover");
    assert!(result[0].is_ok(), "rollover bulk ingest: {:?}", result[0]);
    // Same store handle, no close/reopen and no finalize: hits for the
    // first segment's vector can only come from its rolled, built and
    // unloaded indexers, lazily reloaded from disk by the search path.
    let hits = store
        .search_vector("fixture/fixture", &[1.0, 0.0, 0.0], 5, None)
        .expect("vector search after rollover");
    assert!(
        !hits.is_empty(),
        "rolled segment results visible without reopening the store"
    );
    store.close().expect("close build store");
}

fn assert_projection(store: &IndexStore, entities: &[Entity], entry: &IndexedFragment) {
    let id = entry.fragment_id.as_str();
    let doc = fragment_document(store, "fixture/fixture", id);
    let owner = entities
        .iter()
        .find(|entity| entity.id() == &entry.entity_id)
        .expect("owning entity");
    let fragment = owner
        .fragments()
        .iter()
        .find(|fragment| fragment.id == entry.fragment_id)
        .expect("owning fragment");
    assert_eq!(
        string_field(&doc, "text").expect("prepared searchable text"),
        crate::storage::fragments::fragment_lexical_text(owner, fragment)
            .expect("lexical text")
            .replace('\0', " "),
    );
    assert!(
        !doc.has_field("payload"),
        "search tables contain only projections"
    );
    {
        assert!(!doc.has_field("metadata"));
        assert_eq!(
            string_field(&doc, "symbol_name").expect("indexed owner name"),
            crate::utils::sha256_hex_parts([
                b"symbol".as_slice(),
                b"\0",
                "harvest 春'\\crop".as_bytes()
            ])
        );
        assert_eq!(
            string_field(&doc, "symbol_type").expect("indexed owner type"),
            "function"
        );
    }
}

#[test]
fn stores_shared_metadata_once_and_filters_windows_by_owner_fields() {
    let temporary = tempfile::tempdir().expect("temporary storage");
    let store = metadata_store(temporary.path());
    let (source, entities, entries) = metadata_fragments(0, "owner");
    store
        .apply_fixture_records(&source, &entities, &entries)
        .expect("write file");
    store
        .write(|state| super::flush(state))
        .expect("flush storage");
    let owner = &entities[0];
    let entity_doc = entity_document(&store, owner.id().as_str());
    assert_eq!(
        Some(
            serde_json::from_str::<EntityMetadata>(
                &string_field(&entity_doc, "metadata").expect("metadata field")
            )
            .expect("metadata JSON")
        ),
        owner.metadata().cloned()
    );
    assert_eq!(
        store
            .read(|state| fetch_map(
                state.entities.collection(),
                &[entities[0].fragments()[1].id.as_str().to_owned()]
            ))
            .expect("window entity lookup")
            .len(),
        0
    );
    for entry in &entries {
        assert_projection(&store, &entities, entry);
    }

    let filter = StorageSearchFilter {
        symbol_names: Some(vec!["harvest 春'\\crop".into()]),
        symbol_types: Some(vec![SymbolType::Function]),
        ..StorageSearchFilter::default()
    };
    let hits = store
        .search_fts("orchard", 10, Some(&filter))
        .expect("filtered FTS");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].document_id, entities[0].fragments()[1].id.as_str());
    let vectors = store
        .search_vector("fixture/fixture", &entries[1].vector, 10, Some(&filter))
        .expect("filtered vector retrieval");
    assert_eq!(vectors.len(), 2);
    assert!(
        vectors
            .iter()
            .any(|hit| hit.document_id == entities[0].fragments()[1].id.as_str())
    );
    let loaded = store
        .load_search_hits(&hits)
        .expect("selected window details");
    assert_eq!(loaded.entities.len(), 1);
    assert_eq!(loaded.entities[owner.id()].entity, *owner);
    assert_eq!(*loaded.entities[owner.id()].file, source);
    assert_eq!(
        loaded.fragment(entities[0].fragments()[1].id.as_str()),
        Some(&entities[0].fragments()[1])
    );

    for rejected in [
        StorageSearchFilter {
            symbol_names: Some(vec!["harvest".into()]),
            ..filter.clone()
        },
        StorageSearchFilter {
            symbol_types: Some(vec![SymbolType::Class]),
            ..filter
        },
    ] {
        assert!(
            store
                .search_fts("orchard", 10, Some(&rejected))
                .expect("filtered FTS")
                .is_empty()
        );
        assert!(
            store
                .search_vector("fixture/fixture", &entries[1].vector, 10, Some(&rejected))
                .expect("filtered vector retrieval")
                .is_empty()
        );
    }
}

#[test]
fn retrieval_defers_corrupt_metadata_until_selected_details_are_loaded() {
    let temporary = tempfile::tempdir().expect("temporary storage");
    let store = metadata_store(temporary.path());
    let (source, entities, entries) = metadata_fragments(0, "owner");
    store
        .apply_fixture_records(&source, &entities, &entries)
        .expect("write file");
    let mut doc = entity_document(&store, entities[0].id().as_str());
    doc.add_string("metadata", "invalid metadata JSON")
        .expect("corrupt metadata");
    store
        .write(|state| state.entities.write(vec![doc]))
        .expect("write corrupt metadata");
    store
        .write(|state| super::flush(state))
        .expect("flush storage");

    for hits in [
        store
            .search_fts("orchard", 10, None)
            .expect("lightweight FTS"),
        store
            .search_vector("fixture/fixture", &entries[1].vector, 10, None)
            .expect("lightweight vectors"),
    ] {
        let window = hits
            .iter()
            .find(|hit| hit.document_id == entities[0].fragments()[1].id.as_str())
            .expect("window recalled without decoding metadata");
        assert_eq!(window.entity_id, *entities[0].id());
        let error = store
            .load_search_hits(std::slice::from_ref(window))
            .err()
            .expect("selected corrupt details must fail");
        assert!(error.message().contains("invalid entity metadata"));
    }
}

#[test]
fn native_search_and_loading_preserve_compact_ids_without_reencoding() {
    let temporary = tempfile::tempdir().expect("temporary storage");
    let store = metadata_store(temporary.path());
    let (source, entities, entries) = metadata_fragments(0, "owner");
    let entity_id = entities[0].id();
    let window_id = entities[0].fragments()[1].id.as_str();
    assert_eq!(entity_id.as_str().len(), 32);
    assert_eq!(window_id.len(), 40);
    assert!(entity_id.as_str().starts_with("00000000"));
    assert_eq!(window_id, format!("{}00000001", entity_id.as_str()));
    store
        .apply_fixture_records(&source, &entities, &entries)
        .expect("write compact IDs");
    store
        .write(|state| super::flush(state))
        .expect("flush storage");
    let filter = StorageSearchFilter {
        entity_ids: Some(vec![entity_id.clone()]),
        ..StorageSearchFilter::default()
    };
    for hits in [
        store
            .search_fts("orchard", 10, Some(&filter))
            .expect("ID-filtered FTS"),
        store
            .search_vector("fixture/fixture", &entries[1].vector, 10, Some(&filter))
            .expect("ID-filtered vectors"),
    ] {
        assert!(hits.iter().all(|hit| &hit.entity_id == entity_id));
        let window = hits
            .iter()
            .find(|hit| hit.document_id == window_id)
            .expect("window ID preserved");
        let loaded = store
            .load_search_hits(std::slice::from_ref(window))
            .expect("load compact IDs");
        let owner = &entities[0];
        assert_eq!(loaded.entities[owner.id()].entity, *owner);
        assert_eq!(loaded.fragment(window_id), Some(&owner.fragments()[1]));
    }
    let entity_doc = entity_document(&store, entity_id.as_str());
    assert_eq!(
        doc_key(&entity_doc).expect("entity primary key"),
        entity_id.as_str()
    );
    assert_eq!(
        string_field(&entity_doc, "entity_id").expect("stored owner ID"),
        entity_id.as_str()
    );
    let doc = fragment_document(&store, "fixture/fixture", window_id);
    assert_eq!(doc_key(&doc).expect("fragment primary key"), window_id);
    assert_eq!(
        string_field(&doc, "entity_id").expect("stored owner ID"),
        entity_id.as_str()
    );
    assert_eq!(
        string_field(&doc, "document_id").expect("stored window ID"),
        window_id
    );
}

#[test]
fn entity_content_is_canonical_and_fragments_have_one_model() {
    let home = tempfile::tempdir().expect("storage");
    let text = EmbeddingModelInfo::new(
        crate::domain::model::ModelInfo::new(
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
    .expect("valid embedding metadata");
    let mut other = text.clone();
    {
        let mut metadata = serde_json::to_value(&other).expect("model metadata");
        metadata["model"]["name"] = serde_json::json!("other");
        other = serde_json::from_value(metadata).expect("valid model metadata");
    }
    let store = IndexStore::open(WorkspaceIndexStorageOptions::ReadWrite {
        storage_path: home.path().to_owned(),
        embeddings: vec![text, other],
    })
    .expect("two models");
    let (source, entities, mut entries) = metadata_fragments(0, "owner");
    entries[1].model = "fixture/other".into();
    assert!(
        fragments::validate_projections(&entities, &entries).is_err(),
        "one entity cannot span model tables"
    );
    assert!(store.list_files().expect("unmodified").is_empty());
    entries[1].model = "fixture/fixture".into();
    store
        .apply_fixture_records(&source, &entities, &entries)
        .expect("one model owns entire entity");
    let hits = store.search_fts("orchard", 10, None).expect("window match");
    assert_eq!(hits.len(), 1);
    let loaded = store.load_search_hits(&hits).expect("canonical bundle");
    assert_eq!(
        loaded.fragment_index.len(),
        2,
        "one owner read loads all its fragments"
    );
    assert_eq!(
        loaded.fragment(entities[0].fragments()[0].id.as_str()),
        Some(&entities[0].fragments()[0])
    );
    assert_eq!(
        loaded.fragment(entities[0].fragments()[1].id.as_str()),
        Some(&entities[0].fragments()[1])
    );
    store
        .read(|state| {
            for model in ["fixture/fixture", "fixture/other"] {
                let schema = state.fragments.collection(model)?.schema().expect("schema");
                assert!(schema.has_index("text"));
                assert!(schema.has_index("embedding"));
                assert!(!schema.has_field("payload"));
            }
            Ok(())
        })
        .expect("search schemas");
    // Removing a derived projection does not remove or redefine the canonical fragment.
    store
        .write(|state| state.fragments.delete_file(source.id()))
        .expect("remove projection");
    assert_eq!(
        store
            .load_search_hits(&hits)
            .expect("canonical data survives")
            .fragment_index,
        loaded.fragment_index
    );
}

#[test]
fn fragment_ids_cannot_be_reused_by_another_file_in_a_different_model_table() {
    let home = tempfile::tempdir().expect("storage");
    let first = EmbeddingModelInfo::new(
        crate::domain::model::ModelInfo::new(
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
    .expect("valid embedding metadata");
    let mut second = first.clone();
    {
        let mut metadata = serde_json::to_value(&second).expect("model metadata");
        metadata["model"]["name"] = serde_json::json!("other");
        second = serde_json::from_value(metadata).expect("valid model metadata");
    }
    let store = IndexStore::open(WorkspaceIndexStorageOptions::ReadWrite {
        storage_path: home.path().to_owned(),
        embeddings: vec![first, second],
    })
    .expect("two models");
    let (source, entities, entries) = metadata_fragments(0, "owner");
    store
        .apply_fixture_records(&source, &entities, &entries)
        .expect("original owner");
    let foreign_source = FileRecord::new(
        FileId::new(1),
        SourcePath::new("other.rs").expect("path"),
        source.snapshot().clone(),
        source.index_status().clone(),
    )
    .expect("file record");
    let owner = &entities[0];
    let foreign_id = EntityId::new(foreign_source.id(), owner.content(), owner.source_range())
        .expect("entity id");
    let foreign_entities = vec![
        Entity::new(
            foreign_id,
            foreign_source.id(),
            owner.source_range(),
            owner.content().clone(),
            owner.metadata().cloned(),
            owner.fragments().to_vec(),
        )
        .expect("valid entity with foreign fragments"),
    ];
    let mut foreign = entries.clone();
    for entry in &mut foreign {
        entry.model = "fixture/other".into();
        entry.entity_id = foreign_entities[0].id().clone();
    }
    assert!(
        store
            .apply_fixture_records(&foreign_source, &foreign_entities, &foreign)
            .is_err()
    );
    assert_eq!(store.list_files().expect("original file").len(), 1);
    assert_eq!(
        store
            .search_fts("orchard", 10, None)
            .expect("original fragments")
            .len(),
        1
    );
    assert!(
        store
            .search_vector("fixture/other", &[1.0, 0.0, 0.0], 10, None)
            .expect("no foreign fragments")
            .is_empty()
    );
}

#[test]
fn interrupted_replacements_remain_readable_and_retry_removes_stale_fragments() {
    let home = tempfile::tempdir().expect("storage");
    let store = metadata_store(home.path());
    let (source, entities, entries) = metadata_fragments(0, "old-owner");
    let source = FileRecord::new(
        source.id(),
        SourcePath::new("src/nested/harvest.rs").expect("path"),
        source.snapshot().clone(),
        source.index_status().clone(),
    )
    .expect("file record");
    store
        .apply_fixture_records(&source, &entities, &entries)
        .expect("initial file");
    let old_hits = store.search_fts("orchard", 10, None).expect("old hits");

    // Simulate interruption after the retry marker but before replacing old rows.
    let mut unfinished = source.clone();
    unfinished
        .set_index_status(FileIndexStatus::NotIndexed)
        .expect("file status");
    store
        .write(|state| {
            let directories = state.directories.ensure(unfinished.relative_path())?;
            state.files.put(&unfinished, &directories)
        })
        .expect("retry state");
    store
        .write(|state| super::flush(state))
        .expect("persist interrupted state");
    drop(store);

    let store = metadata_store(home.path());
    assert_eq!(
        store.list_files().expect("unchanged retry state"),
        [unfinished]
    );
    assert_eq!(
        store
            .load_search_hits(&old_hits)
            .expect("partial data remains readable")
            .entities[entities[0].id()]
        .entity,
        entities[0],
    );
    let (_, mut replacement, mut projections) = metadata_fragments(0, "new-owner");
    replacement[0] = Entity::new(
        replacement[0].id().clone(),
        replacement[0].file_id(),
        replacement[0].source_range(),
        replacement[0].content().clone(),
        replacement[0].metadata().cloned(),
        replacement[0].fragments()[..1].to_vec(),
    )
    .expect("valid replacement");
    projections.truncate(1);
    store
        .apply_fixture_records(&source, &replacement, &projections)
        .expect("retry replacement");
    store
        .apply_fixture_records(&source, &replacement, &projections)
        .expect("idempotent retry");
    assert_eq!(store.list_files().expect("completed file"), [source]);
    assert!(
        store
            .search_fts("orchard", 10, None)
            .expect("stale text removed")
            .is_empty()
    );
    assert!(
        store
            .load_search_hits(&old_hits)
            .expect("missing old owners are skipped")
            .entities
            .is_empty()
    );
    assert!(
        store
            .load_search_rank_data(&old_hits)
            .expect("compact load skips missing old owners")
            .entities
            .is_empty()
    );
    let new_hits = store.search_fts("Harvest", 10, None).expect("new results");
    assert_eq!(new_hits.len(), 1);
    assert_eq!(new_hits[0].entity_id, *replacement[0].id());
}

#[test]
fn delta_write_set_skips_only_verified_identical_fragment_projections() {
    let home = tempfile::tempdir().expect("storage");
    let store = metadata_store(home.path());
    let (source, entities, entries) = metadata_fragments(0, "owner");
    store
        .apply_fixture_records(&source, &entities, &entries)
        .expect("initial file");

    let inspect_write_set =
        |entities: &[Entity], entries: &[super::super::types::IndexedFragment]| {
            store
                .write(|state| {
                    let directories = state.directories.ensure(source.relative_path())?;
                    let mut projections =
                        super::Fragments::prepare(&source, entities, entries, &directories)?;
                    let reusable = entries.iter().filter(|entry| entry.vector_reused).fold(
                    std::collections::BTreeMap::<String, std::collections::HashSet<String>>::new(),
                    |mut by_model, entry| {
                        by_model
                            .entry(entry.model.clone())
                            .or_default()
                            .insert(entry.fragment_id.as_str().to_owned());
                        by_model
                    },
                );
                    state
                        .fragments
                        .retain_unchanged(&mut projections, &reusable)?;
                    Ok(projections.values().map(Vec::len).sum::<usize>())
                })
                .expect("plan fragment delta")
        };

    let mut reused = entries.clone();
    for entry in &mut reused {
        entry.vector_reused = true;
    }
    assert_eq!(inspect_write_set(&entities, &reused), 0);

    // Same identities, changed content inside fragment 0's byte range: the
    // derived lexical text changes, so the verified-reused row is rewritten.
    let changed_owner = &entities[0];
    let Content::Text(text) = changed_owner.content() else {
        panic!("text fixture");
    };
    let mut changed_text = text.clone();
    changed_text.replace_range(0..15, "Changed outline");
    let changed_entities = vec![
        Entity::new(
            changed_owner.id().clone(),
            changed_owner.file_id(),
            changed_owner.source_range(),
            Content::Text(changed_text),
            changed_owner.metadata().cloned(),
            changed_owner.fragments().to_vec(),
        )
        .expect("changed entity"),
    ];
    assert_eq!(inspect_write_set(&changed_entities, &reused), 1);

    reused[0].vector_reused = false;
    assert_eq!(inspect_write_set(&entities, &reused), 1);
}

#[test]
fn interrupted_deletions_keep_identity_until_retry_finishes() {
    let home = tempfile::tempdir().expect("storage");
    let store = metadata_store(home.path());
    let (source, entities, entries) = metadata_fragments(0, "owner");
    store
        .apply_fixture_records(&source, &entities, &entries)
        .expect("initial file");
    let mut deleting = source.clone();
    deleting
        .set_index_status(FileIndexStatus::Deleting)
        .expect("file status");
    store
        .write(|state| state.files.mark_deleting(source.id()))
        .expect("delete intent");
    // One collection can be cleared while another still contains old results.
    store
        .write(|state| state.entities.delete_file(source.id()))
        .expect("delete entities");
    store
        .write(|state| super::flush(state))
        .expect("persist interruption");
    drop(store);

    let store = metadata_store(home.path());
    assert_eq!(
        store.list_files().expect("deletion still pending"),
        [deleting]
    );
    let hits = store.search_fts("orchard", 10, None).expect("stale hit");
    assert_eq!(hits.len(), 1);
    assert!(
        store
            .load_search_hits(&hits)
            .expect("missing entities are skipped")
            .entities
            .is_empty()
    );
    assert!(
        store
            .load_search_rank_data(&hits)
            .expect("compact load skips missing entities")
            .entities
            .is_empty()
    );
    store.delete_file(source.id()).expect("finish deleting");
    store.delete_file(source.id()).expect("repeat deletion");
    assert!(store.list_files().expect("no files").is_empty());
    assert!(
        store
            .search_fts("orchard", 10, None)
            .expect("no stale hits")
            .is_empty()
    );
}

#[test]
fn result_loading_skips_missing_files_and_canonical_fragments() {
    let home = tempfile::tempdir().expect("storage");
    let store = metadata_store(home.path());
    let (source, mut entities, entries) = metadata_fragments(0, "owner");
    store
        .apply_fixture_records(&source, &entities, &entries)
        .expect("initial file");
    let hits = store.search_fts("orchard", 10, None).expect("window hit");
    entities[0] = Entity::new(
        entities[0].id().clone(),
        entities[0].file_id(),
        entities[0].source_range(),
        entities[0].content().clone(),
        entities[0].metadata().cloned(),
        entities[0].fragments()[..1].to_vec(),
    )
    .expect("valid entity with one remaining fragment");
    store
        .write(|state| state.entities.write(Entities::prepare(&entities)?))
        .expect("partial replacement");
    let loaded = store
        .load_search_hits(&hits)
        .expect("missing canonical fragment is skipped");
    assert!(!loaded.fragment_index.contains_key(&hits[0].document_id));
    let compact = store
        .load_search_rank_data(&hits)
        .expect("compact load skips a missing canonical fragment");
    assert!(!compact.fragment_owners.contains_key(&hits[0].document_id));

    store
        .write(|state| state.files.delete(source.id()))
        .expect("missing file");
    let loaded = store
        .load_search_hits(&hits)
        .expect("missing owner file is skipped");
    assert!(loaded.entities.is_empty());
    assert!(loaded.fragment_index.is_empty());
    let compact = store
        .load_search_rank_data(&hits)
        .expect("compact load skips a missing owner file");
    assert!(compact.entities.is_empty());
    assert!(compact.fragment_owners.is_empty());
}

#[test]
fn maximum_u32_directory_id_survives_reopen_and_filters_both_retrieval_collections() {
    let temporary = tempfile::tempdir().expect("storage");
    metadata_store(temporary.path())
        .close()
        .expect("create tables");
    let directory_table = Directories::open(temporary.path(), false).expect("directory table");
    let mut doc = Doc::new().expect("directory doc");
    doc.set_pk(&format!("d{}", u32::MAX));
    doc.add_u32("directory_id", u32::MAX).expect("directory ID");
    doc.add_string(
        "path",
        &encode_path(&SourcePath::new("edge").expect("path")).expect("path record"),
    )
    .expect("directory path");
    write_docs(
        &directory_table.collection(),
        vec![doc],
        "seed maximum directory ID",
    )
    .expect("stored directory");
    directory_table.flush().expect("persist directory");
    drop(directory_table);

    let store = metadata_store(temporary.path());
    let (source, entities, entries) = metadata_fragments(0, "owner");
    let source = FileRecord::new(
        source.id(),
        SourcePath::new("edge/harvest.rs").expect("path"),
        source.snapshot().clone(),
        source.index_status().clone(),
    )
    .expect("file record");
    store
        .apply_fixture_records(&source, &entities, &entries)
        .expect("maximum membership");
    store
        .write(|state| {
            native(state.files.collection().optimize(), "optimize files")?;
            native(
                state.directories.collection().optimize(),
                "optimize directories",
            )?;
            native(
                state.fragments.collection("fixture/fixture")?.optimize(),
                "optimize membership",
            )
        })
        .expect("optimize tables");
    store.close().expect("close writer");
    let reader = IndexStore::open(WorkspaceIndexStorageOptions::ReadOnly {
        storage_path: temporary.path().to_owned(),
    })
    .expect("reopen");
    let filter = StorageSearchFilter {
        path: Some(StoragePathFilter::Directory(
            SourcePath::new("edge").expect("path"),
        )),
        ..StorageSearchFilter::default()
    };
    assert_eq!(
        reader
            .search_fts("orchard", 10, Some(&filter))
            .expect("FTS membership")
            .len(),
        1
    );
    assert_eq!(
        reader
            .search_vector("fixture/fixture", &[1.0, 0.0, 0.0], 10, Some(&filter))
            .expect("vector membership")
            .len(),
        2
    );
    let docs = reader
        .read(|state| {
            native(
                state
                    .files
                    .collection()
                    .query(&SearchQuery::scalar(1).expect("query")),
                "read source records",
            )
        })
        .expect("source records");
    assert_eq!(
        docs[0].get_u32("file_id").expect("u32 file ID"),
        Some(source.id().get())
    );
    assert_eq!(
        docs[0]
            .get_array_u32("ancestor_directory_ids")
            .expect("u32 ancestors"),
        Some(vec![u32::MAX])
    );
}

/// A session whose only mutation is ID allocation must not drop the storage
/// trust record: allocation touches a sequence file, not the index data, so it
/// cannot make existing rows stale.
#[test]
fn resolving_file_ids_keeps_the_storage_trust_record() {
    let directory = tempfile::tempdir().expect("tempdir");
    let store = metadata_store(directory.path());
    let record = directory.path().join(crate::storage::health::FILE_NAME);
    std::fs::write(&record, b"{}").expect("trust record");
    assert!(record.exists());

    let ids = store
        .resolve_file_ids(&[PathBuf::from("allocated.txt")])
        .expect("resolve ids");
    assert_eq!(ids.len(), 1);
    assert!(
        record.exists(),
        "allocating IDs must not invalidate the trust record"
    );

    // A data write still invalidates it before the first row is touched.
    let file = FileRecord::new(
        ids[0],
        SourcePath::new("allocated.txt").expect("path"),
        FileSnapshot {
            size_bytes: 1,
            modified_epoch_ms: None,
            content_hash: None,
        },
        FileIndexStatus::NotIndexed,
    )
    .expect("file record");
    store
        .apply_fixture_records(&file, &[], &[])
        .expect("apply records");
    assert!(
        !record.exists(),
        "a data write must invalidate the trust record"
    );
    store.close().expect("close");
}
