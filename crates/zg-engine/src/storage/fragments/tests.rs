use super::*;
use crate::domain::{
    ByteRange, CodeMetadata, Content, FileFormat, FileIndexStatus, FileSnapshot, Language,
    MarkdownMetadata, Range, SymbolType, TextRange,
};
use std::path::PathBuf;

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

fn metadata_store(path: &Path) -> Fragments {
    super::super::zvec::initialize().expect("initialize zvec");
    Fragments::open(path, &[model()], false).expect("fragment storage")
}

const DIRECTORY_LOOKUP: fn(&SourcePath) -> EngineResult<Option<DirectoryId>> =
    |path| Ok((path.as_path() == Path::new("src")).then(|| DirectoryId::new(u32::MAX)));

fn write_fixture(
    store: &Fragments,
    file: &FileRecord,
    entities: &[Entity],
    entries: &[IndexedFragment],
) {
    let directories = if file.relative_path().as_path().starts_with("src") {
        vec![DirectoryId::new(u32::MAX)]
    } else {
        Vec::new()
    };
    let docs =
        Fragments::prepare(file, entities, entries, &directories).expect("prepare fragments");
    store.write(docs).expect("write fragments");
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

fn fragment_document(collection: &Collection, id: &str) -> Doc {
    let key = id.to_owned();
    fetch_map(collection, std::slice::from_ref(&key))
        .expect("stored documents")
        .remove(&key)
        .expect("stored fragment")
}

#[test]
fn native_canonical_fingerprint_matrix_survives_flush_reopen() {
    let temporary = tempfile::tempdir().expect("temporary storage");
    let dimensions = [256_usize, 384, 512, 768, 1_024, 2_560];
    let metrics = [
        ("cosine", MetricType::Cosine),
        ("ip", MetricType::Ip),
        ("l2", MetricType::L2),
    ];

    for dimension in dimensions {
        for (metric_name, metric) in metrics {
            let (file, entities, mut entries) =
                metadata_fragments(41, &format!("roundtrip-{metric_name}-{dimension}"));
            for (vector_index, entry) in entries.iter_mut().enumerate() {
                entry.vector = (0..dimension)
                    .map(|component| {
                        let value = ((component * 17 + vector_index * 13) % 101) as i32 - 50;
                        value as f32 / 37.0
                    })
                    .collect();
                if vector_index == 1 {
                    let norm = entry.vector.iter().map(|v| v * v).sum::<f32>().sqrt();
                    for value in &mut entry.vector {
                        *value /= norm;
                    }
                }
                entry.input_fingerprint =
                    crate::utils::sha256_hex(entry.fragment_id.as_str().as_bytes());
            }
            let projections =
                Fragments::prepare(&file, &entities, &entries, &[]).expect("prepare fragment rows");
            let docs = projections
                .get("fixture/fixture")
                .expect("fixture model rows");
            let path = temporary
                .path()
                .join(format!("roundtrip-{metric_name}-{dimension}"));
            let collection = super::super::zvec::create_collection(
                &path,
                fragments_schema(dimension as u32, metric).expect("fragment schema"),
                false,
                1_000,
            )
            .expect("create isolated native collection");
            let doc_refs = docs.iter().collect::<Vec<_>>();
            let result = collection.upsert(&doc_refs).expect("upsert rows");
            assert_eq!(
                result.error_count, 0,
                "{metric_name}, dimension {dimension}"
            );
            collection.flush().expect("flush rows");
            collection.try_close().expect("close before reopen");

            let reopened = super::super::zvec::open_fragment_collection(&path, false)
                .expect("reopen collection");
            let keys = docs
                .iter()
                .map(|doc| doc_key(doc).expect("key"))
                .collect::<Vec<_>>();
            let metadata = reopened
                .fetch_with_options(
                    &keys,
                    Some(&[
                        "file_id",
                        "document_id",
                        "input_vector_fingerprint",
                        "canonical_vector_fingerprint",
                        "fingerprint_version",
                    ]),
                    false,
                )
                .expect("fetch metadata without vector payload");
            assert_eq!(metadata.len(), entries.len());
            for doc in metadata {
                assert_eq!(u32_field(&doc, "file_id").expect("owner"), 41);
                assert_eq!(
                    doc.get_binary("input_vector_fingerprint")
                        .expect("input fp")
                        .expect("input fingerprint present")
                        .len(),
                    32,
                );
                assert_eq!(
                    doc.get_binary("canonical_vector_fingerprint")
                        .expect("canonical fp")
                        .expect("canonical fingerprint present")
                        .len(),
                    32,
                );
                assert_eq!(
                    doc.get_u32("fingerprint_version").expect("version"),
                    Some(1)
                );
            }
            // Native fetch compares the row fingerprint to the raw prepared
            // streamer bytes before any cosine revert/de-normalization.
            let fetched = reopened
                .fetch(&keys)
                .expect("native canonical verification");
            assert_eq!(fetched.len(), entries.len());
            for doc in fetched {
                assert!(
                    zg_zvec_fp16::decode_embedding(&doc, "embedding")
                        .expect("decode stored vector")
                        .is_some()
                );
            }
            reopened.try_close().expect("close reopened collection");
        }
    }
}

#[test]
fn native_row_fingerprints_are_atomic_and_checked_against_canonical_bytes() {
    let temporary = tempfile::tempdir().expect("temporary storage");
    let (file, entities, mut entries) = metadata_fragments(41, "canonical-row-fingerprint");
    for entry in &mut entries {
        entry.input_fingerprint = crate::utils::sha256_hex(entry.fragment_id.as_str().as_bytes());
    }
    let mut projections = Fragments::prepare(&file, &entities, &entries, &[])
        .expect("prepare rows with input fingerprints");
    let docs = projections.get_mut("fixture/fixture").expect("model rows");
    let path = temporary.path().join("canonical-fingerprint-rows");
    let collection = super::super::zvec::create_collection(
        &path,
        fragments_schema(3, MetricType::Cosine).expect("fragment schema"),
        false,
        1_000,
    )
    .expect("create native collection");
    let doc_refs = docs.iter().collect::<Vec<_>>();
    let result = collection.upsert(&doc_refs).expect("upsert rows");
    assert_eq!(result.error_count, 0);
    assert_eq!(result.success_count, docs.len() as u64);
    collection.flush().expect("flush rows");
    collection.try_close().expect("close before reopen");

    let reopened =
        super::super::zvec::open_fragment_collection(&path, false).expect("reopen collection");
    let keys = docs
        .iter()
        .map(|doc| doc_key(doc).expect("key").to_owned())
        .collect::<Vec<_>>();
    let key_refs = keys.iter().map(String::as_str).collect::<Vec<_>>();
    let fields = [
        "file_id",
        "document_id",
        "input_vector_fingerprint",
        "canonical_vector_fingerprint",
        "fingerprint_version",
    ];
    let metadata = reopened
        .fetch_with_options(&key_refs, Some(&fields), false)
        .expect("fetch metadata");
    assert_eq!(metadata.len(), entries.len());
    for doc in metadata {
        let key = doc_key(&doc).expect("fragment key");
        let input = entries
            .iter()
            .find(|entry| entry.fragment_id.as_str() == key)
            .expect("source entry");
        assert_eq!(u32_field(&doc, "file_id").expect("owner"), 41);
        assert_eq!(
            doc.get_binary("input_vector_fingerprint")
                .expect("input fp")
                .as_deref(),
            Some(
                hex::decode(&input.input_fingerprint)
                    .expect("input digest")
                    .as_slice()
            ),
        );
        assert_eq!(
            doc.get_binary("canonical_vector_fingerprint")
                .expect("canonical fp")
                .expect("canonical fingerprint exists")
                .len(),
            32
        );
        assert_eq!(
            doc.get_u32("fingerprint_version").expect("version"),
            Some(1)
        );
        assert!(
            zg_zvec_fp16::decode_embedding(&doc, "embedding")
                .expect("metadata fetch excludes vector")
                .is_none()
        );
    }
    // This fetch validates the stored fingerprint against native prepared
    // streamer bytes, not against the denormalized vector returned to Rust.
    let fetched = reopened
        .fetch(&key_refs)
        .expect("verify canonical representation");
    assert_eq!(fetched.len(), entries.len());

    // A caller-supplied stale canonical fingerprint is rejected before WAL or
    // forward-row mutation; it cannot authorize a later reuse.
    docs[0]
        .add_binary("canonical_vector_fingerprint", &[0xff; 32])
        .expect("inject invalid canonical fingerprint");
    let rejected = reopened
        .upsert(&[&docs[0]])
        .expect("receive row validation result");
    assert_eq!(rejected.error_count, 1);
    assert_eq!(rejected.success_count, 0);
    reopened
        .fetch(&key_refs)
        .expect("original rows remain verifiable");
    reopened.try_close().expect("close reopened collection");
}

#[test]
fn metadata_projection_skips_missing_and_null_fields_but_keeps_empty_strings() {
    for json in [
        serde_json::json!({}),
        serde_json::json!({"symbol_name": null, "symbol_type": null}),
    ] {
        assert!(
            encode_metadata_fields(&json)
                .expect("empty projection")
                .is_empty()
        );
    }

    assert_eq!(
        encode_metadata_fields(&serde_json::json!({
            "symbol_name": null,
            "symbol_type": "function",
        }))
        .expect("present field"),
        vec![(CodeMetadata::SYMBOL_TYPE, "function".into())]
    );
    assert_eq!(
        encode_metadata_fields(&serde_json::json!({"symbol_name": ""}))
            .expect("empty string is a value"),
        vec![(CodeMetadata::SYMBOL_NAME, primary_key("symbol", ""))]
    );
}

#[test]
fn new_fragment_collections_default_to_flat_vector_index() {
    let schema = fragments_schema(3, MetricType::Cosine).expect("fragment schema");
    let field = schema
        .field("embedding")
        .expect("field lookup")
        .expect("embedding field");
    assert_eq!(field.index_type(), zvec_rust::IndexType::Flat);
}

#[test]
fn metadata_projection_rejects_values_that_do_not_match_the_declared_type() {
    for field in EntityMetadata::index_schema() {
        for value in [
            serde_json::json!(false),
            serde_json::json!(2),
            serde_json::json!(["function"]),
            serde_json::json!({"value": "function"}),
        ] {
            let mut json = serde_json::json!({});
            json[field.name()] = value;
            assert!(
                encode_metadata_fields(&json).is_err(),
                "accepted a non-string value for {}: {json}",
                field.name()
            );
        }
    }
}

#[test]
fn metadata_fields_are_indexed_and_allow_entities_without_filter_values() {
    let temporary = tempfile::tempdir().expect("temporary storage");
    let store = metadata_store(temporary.path());
    {
        let collection = &store.indexes()["fixture/fixture"];
        let schema = collection.schema().expect("retrieval schema");
        for IndexField::String(name) in EntityMetadata::index_schema() {
            assert!(schema.has_field(name), "missing metadata field: {name}");
            assert!(schema.has_index(name), "missing metadata index: {name}");
        }
        for name in ["scope", "signature", "documentation", "heading", "level"] {
            assert!(!schema.has_field(name), "JSON-only metadata field: {name}");
        }
    }

    for metadata in [
        None,
        Some(EntityMetadata::Markdown(MarkdownMetadata {
            heading: Some("Seasonal harvest".into()),
            level: Some(2),
            scope: Some("Garden".into()),
        })),
    ] {
        let (source, mut entities, entries) = metadata_fragments(0, "owner");
        entities[0] = Entity::new(
            entities[0].id().clone(),
            entities[0].file_id(),
            entities[0].source_range(),
            entities[0].content().clone(),
            metadata,
            entities[0].fragments().to_vec(),
        )
        .expect("valid entity with replacement metadata");
        store
            .delete_file(source.id())
            .expect("remove prior projection");
        write_fixture(&store, &source, &entities, &entries);
        store.flush().expect("flush fragments");
        {
            let collection = &store.indexes()["fixture/fixture"];
            for entry in &entries {
                let doc = fragment_document(collection, entry.fragment_id.as_str());
                for IndexField::String(name) in EntityMetadata::index_schema() {
                    assert!(
                        doc.is_field_null(name),
                        "unexpected metadata filter value: {name}"
                    );
                }
            }
        }
    }
}

#[test]
fn symbol_filters_distinguish_classes_enums_and_unclassified_entities() {
    let temporary = tempfile::tempdir().expect("temporary storage");
    let store = metadata_store(temporary.path());
    let (mut source, mut entities, mut entries) = metadata_fragments(0, "class");
    for id in ["enum", "unclassified"] {
        let (_, added_entities, added_entries) = metadata_fragments(0, id);
        entities.extend(added_entities);
        entries.extend(added_entries);
    }
    for (owner, symbol_type) in
        entities
            .iter_mut()
            .zip([Some(SymbolType::Class), Some(SymbolType::Enum), None])
    {
        let Some(EntityMetadata::Code(mut metadata)) = owner.metadata().cloned() else {
            panic!("code metadata");
        };
        metadata.symbol_type = symbol_type;
        *owner = Entity::new(
            owner.id().clone(),
            owner.file_id(),
            owner.source_range(),
            owner.content().clone(),
            Some(EntityMetadata::Code(metadata)),
            owner.fragments().to_vec(),
        )
        .expect("valid entity with replacement symbol type");
    }
    source
        .set_index_status(FileIndexStatus::Indexed {
            indexed_epoch_ms: 1,
            entity_count: 3,
        })
        .expect("file status");
    write_fixture(&store, &source, &entities, &entries);
    store.flush().expect("flush storage");

    for (index, symbol_type) in [SymbolType::Class, SymbolType::Enum]
        .into_iter()
        .enumerate()
    {
        let filter = StorageSearchFilter {
            symbol_types: Some(vec![symbol_type]),
            ..StorageSearchFilter::default()
        };
        let filter = build_filter(Some(&filter), &DIRECTORY_LOOKUP).expect("symbol filter");
        for (hits, count) in [
            (store.search_fts("orchard", 10, filter.as_deref()), 1),
            (
                store.search_vector("fixture/fixture", &entries[1].vector, 10, filter.as_deref()),
                2,
            ),
        ] {
            let hits = hits.expect("filtered results");
            assert_eq!(hits.len(), count);
            assert!(
                hits.iter()
                    .all(|hit| &hit.entity_id == entities[index].id())
            );
        }
    }

    let classified = StorageSearchFilter {
        symbol_types: Some(vec![
            SymbolType::Alias,
            SymbolType::Class,
            SymbolType::Enum,
            SymbolType::Function,
            SymbolType::Interface,
            SymbolType::Module,
            SymbolType::Value,
        ]),
        ..StorageSearchFilter::default()
    };
    let classified = build_filter(Some(&classified), &DIRECTORY_LOOKUP).expect("classified filter");
    for (all, filtered) in [
        (
            store.search_fts("orchard", 10, None),
            store.search_fts("orchard", 10, classified.as_deref()),
        ),
        (
            store.search_vector("fixture/fixture", &entries[1].vector, 10, None),
            store.search_vector(
                "fixture/fixture",
                &entries[1].vector,
                10,
                classified.as_deref(),
            ),
        ),
    ] {
        let all = all.expect("unfiltered results");
        assert!(
            all.iter().any(|hit| hit.entity_id == *entities[2].id()),
            "unclassified entity remains searchable"
        );
        assert!(
            filtered
                .expect("classified results")
                .iter()
                .all(|hit| { hit.entity_id != *entities[2].id() })
        );
    }
}

#[test]
fn filename_like_uses_single_wildcards_and_literal_escaping() {
    for (filter, expected) in [
        (
            StoragePathFilter::FileNamePrefix("main".into()),
            "file_name LIKE 'main%'",
        ),
        (
            StoragePathFilter::FileNameSuffix(".rs".into()),
            "file_name LIKE '%.rs'",
        ),
        (
            StoragePathFilter::FileNamePrefix("under_".into()),
            r"file_name LIKE 'under\_%'",
        ),
        (
            StoragePathFilter::FileNameSuffix("%.rs".into()),
            r"file_name LIKE '%\%.rs'",
        ),
        (
            StoragePathFilter::FileNamePrefix(r"back\".into()),
            r"file_name LIKE 'back\\%'",
        ),
        (
            StoragePathFilter::FileNamePrefix("quote'".into()),
            r"file_name LIKE 'quote\'%'",
        ),
        (
            StoragePathFilter::FileNamePrefix("果园".into()),
            "file_name LIKE '果园%'",
        ),
    ] {
        assert_eq!(
            path_filter(&DIRECTORY_LOOKUP, &filter, false).expect("SQL"),
            expected
        );
        let negative = StoragePathFilter::Not(Box::new(filter));
        assert_eq!(
            path_filter(&DIRECTORY_LOOKUP, &negative, false).expect("negative SQL"),
            expected.replace(" LIKE ", " NOT LIKE ")
        );
        assert_eq!(
            path_filter(
                &DIRECTORY_LOOKUP,
                &StoragePathFilter::Not(Box::new(negative)),
                false
            )
            .expect("double negation"),
            expected
        );
    }
}

#[test]
fn filename_like_negation_propagates_native_query_errors() {
    let temporary = tempfile::tempdir().expect("storage");
    let store = metadata_store(temporary.path());
    let (source, entities, entries) = metadata_fragments(0, "owner");
    write_fixture(&store, &source, &entities, &entries);
    for (positive, sql) in [
        (
            StoragePathFilter::FileNamePrefix("main".into()),
            "file_name NOT LIKE 'main%'",
        ),
        (
            StoragePathFilter::FileNameSuffix(".rs".into()),
            "file_name NOT LIKE '%.rs'",
        ),
    ] {
        let mut query = SearchQuery::scalar(10).expect("native query");
        query.set_filter(sql).expect("native filter");
        let native_error = store.indexes()["fixture/fixture"]
            .query(&query)
            .err()
            .expect("the pinned zvec release does not parse NOT LIKE");
        let filter = StorageSearchFilter {
            path: Some(StoragePathFilter::Not(Box::new(positive))),
            ..StorageSearchFilter::default()
        };
        let filter = build_filter(Some(&filter), &DIRECTORY_LOOKUP).expect("negated filter");
        for (operation, result) in [
            (
                "search full-text index",
                store.search_fts("orchard", 10, filter.as_deref()),
            ),
            (
                "search vector index",
                store.search_vector("fixture/fixture", &[1.0, 0.0, 0.0], 10, filter.as_deref()),
            ),
        ] {
            let error = result.expect_err("native rejection reaches the caller");
            assert_eq!(error.code(), EngineError::STORAGE_FAILURE);
            assert_eq!(error.message(), format!("zvec {operation}: {native_error}"));
        }
    }
    let nested = StoragePathFilter::Not(Box::new(StoragePathFilter::Or(vec![
        StoragePathFilter::FileNamePrefix("main".into()),
        StoragePathFilter::Not(Box::new(StoragePathFilter::FileNameSuffix(".rs".into()))),
    ])));
    assert_eq!(
        path_filter(&DIRECTORY_LOOKUP, &nested, false).expect("nested negation"),
        "(file_name NOT LIKE 'main%' AND file_name LIKE '%.rs')"
    );
}

fn index_named_filter_sources(store: &Fragments, paths: &[&str]) {
    for (index, path) in paths.iter().enumerate() {
        let id = u32::try_from(index + 1).expect("file ID");
        let (source, entities, entries) = metadata_fragments(id, &format!("owner-{id}"));
        let source = FileRecord::new(
            source.id(),
            SourcePath::new(*path).expect("source path"),
            source.snapshot().clone(),
            source.index_status().clone(),
        )
        .expect("file record");
        write_fixture(store, &source, &entities, &entries);
    }
}

fn assert_filter_file_ids(store: &Fragments, path: &StoragePathFilter, expected: &[u32]) {
    let filter = StorageSearchFilter {
        path: Some(path.clone()),
        ..StorageSearchFilter::default()
    };
    let filter = build_filter(Some(&filter), &DIRECTORY_LOOKUP).expect("path filter");
    for (label, result, fragments_per_file) in [
        (
            "FTS",
            store.search_fts("orchard", 100, filter.as_deref()),
            1,
        ),
        (
            "vector",
            store.search_vector("fixture/fixture", &[1.0, 0.0, 0.0], 100, filter.as_deref()),
            2,
        ),
    ] {
        let mut actual = result
            .expect("native filtered search")
            .into_iter()
            .map(|hit| hit.file_id.get())
            .collect::<Vec<_>>();
        actual.sort_unstable();
        let mut expected = expected
            .iter()
            .flat_map(|id| std::iter::repeat_n(*id, fragments_per_file))
            .collect::<Vec<_>>();
        expected.sort_unstable();
        assert_eq!(actual, expected, "{label}: {path:?}");
    }
}

fn reopen_filter_store(path: &Path) -> Fragments {
    Fragments::open(path, &[model()], true).expect("reopen fragments")
}

#[test]
fn filename_like_matches_literals_and_case_before_and_after_reopen() {
    let temporary = tempfile::tempdir().expect("storage");
    let store = metadata_store(temporary.path());
    let mut names = vec![
        "main.rs",
        "Main.rs",
        "main.RS",
        "under_.rs",
        "underX.rs",
        "literal%.rs",
        "literalX.rs",
        "quote'.rs",
        "quoteX.rs",
        "果园.rs",
        "果园.txt",
        "unrelated.txt",
    ];
    let mut suffix_matches = vec![1, 2, 4, 5, 6, 7, 8, 9, 10];
    let mut cases = vec![
        (StoragePathFilter::FileNamePrefix("main".into()), vec![1, 3]),
        (StoragePathFilter::FileNamePrefix("Main".into()), vec![2]),
        (StoragePathFilter::FileNameSuffix(".RS".into()), vec![3]),
        (StoragePathFilter::FileNamePrefix("under_".into()), vec![4]),
        (StoragePathFilter::FileNameSuffix("_.rs".into()), vec![4]),
        (
            StoragePathFilter::FileNamePrefix("literal%".into()),
            vec![6],
        ),
        (StoragePathFilter::FileNameSuffix("%.rs".into()), vec![6]),
        (StoragePathFilter::FileNamePrefix("quote'".into()), vec![8]),
        (StoragePathFilter::FileNameSuffix("'.rs".into()), vec![8]),
        (
            StoragePathFilter::FileNamePrefix("果园".into()),
            vec![10, 11],
        ),
        (StoragePathFilter::FileNameSuffix("园.rs".into()), vec![10]),
        (StoragePathFilter::FileNameSuffix(".missing".into()), vec![]),
    ];
    if cfg!(unix) {
        names.extend([r"back\.rs", "backX.rs"]);
        suffix_matches.extend([13, 14]);
        cases.extend([
            (StoragePathFilter::FileNamePrefix(r"back\".into()), vec![13]),
            (StoragePathFilter::FileNameSuffix(r"\.rs".into()), vec![13]),
        ]);
    }
    cases.push((
        StoragePathFilter::FileNameSuffix(".rs".into()),
        suffix_matches,
    ));
    index_named_filter_sources(&store, &names);
    let verify = |store: &Fragments| {
        for (path, expected) in &cases {
            assert_filter_file_ids(store, path, expected);
        }
    };
    verify(&store);
    store.flush().expect("flush filter storage");
    verify(&store);
    drop(store);
    verify(&reopen_filter_store(temporary.path()));
}

#[test]
fn negated_directory_contains_empty_root_arrays_before_and_after_reopen() {
    let temporary = tempfile::tempdir().expect("storage");
    let store = metadata_store(temporary.path());
    index_named_filter_sources(
        &store,
        &[
            "root.rs",
            "src/main.rs",
            "src/nested/deep.rs",
            "other/main.rs",
        ],
    );
    let directory = StoragePathFilter::Directory(SourcePath::new("src").expect("directory"));
    let complement = StoragePathFilter::Not(Box::new(directory.clone()));
    let id = DirectoryId::new(u32::MAX);
    assert_eq!(
        path_filter(&DIRECTORY_LOOKUP, &complement, false).expect("native complement"),
        format!("ancestor_directory_ids NOT CONTAIN_ANY ({id})")
    );
    let cases = [
        (directory, vec![2, 3]),
        (complement, vec![1, 4]),
        (
            StoragePathFilter::Not(Box::new(StoragePathFilter::Directory(
                SourcePath::new("absent").expect("directory"),
            ))),
            vec![1, 2, 3, 4],
        ),
        (
            StoragePathFilter::Not(Box::new(StoragePathFilter::Or(vec![
                StoragePathFilter::Directory(SourcePath::new("src").expect("directory")),
                StoragePathFilter::FileNameExact("main.rs".into()),
            ]))),
            vec![1],
        ),
    ];
    let verify = |store: &Fragments| {
        for (path, expected) in &cases {
            assert_filter_file_ids(store, path, expected);
        }
    };
    verify(&store);
    store.flush().expect("flush empty-array storage");
    verify(&store);
    drop(store);
    verify(&reopen_filter_store(temporary.path()));
}

#[test]
fn projection_validation_keeps_one_model_and_one_row_per_fragment() {
    let (_, entities, entries) = metadata_fragments(0, "owner");
    validate_projections(&entities, &entries).expect("complete projections");
    assert!(validate_projections(&entities, &entries[..1]).is_err());
    let mut duplicate = entries.clone();
    duplicate.push(entries[0].clone());
    assert!(validate_projections(&entities, &duplicate).is_err());
    let mut mixed = entries;
    mixed[1].model = "fixture/other".into();
    assert!(validate_projections(&entities, &mixed).is_err());
}

#[test]
fn fragment_ownership_is_checked_across_model_collections() {
    super::super::zvec::initialize().expect("initialize zvec");
    let home = tempfile::tempdir().expect("storage");
    let mut other = model();
    {
        let mut metadata = serde_json::to_value(&other).expect("model metadata");
        metadata["model"]["name"] = serde_json::json!("other");
        other = serde_json::from_value(metadata).expect("valid model metadata");
    }
    let store = Fragments::open(home.path(), &[model(), other], false).expect("two models");
    let (source, entities, entries) = metadata_fragments(u32::MAX, "owner");
    write_fixture(&store, &source, &entities, &entries);
    store
        .validate_ownership(&entries, source.id())
        .expect("same file");
    let mut foreign = entries.clone();
    for entry in &mut foreign {
        entry.model = "fixture/other".into();
    }
    assert!(store.validate_ownership(&foreign, FileId::new(0)).is_err());
    let hits = store.search_fts("orchard", 10, None).expect("search");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].file_id, source.id());
    assert_eq!(hits[0].document_id, entries[1].fragment_id.as_str());
    assert_eq!(hits[0].entity_id, *entities[0].id());
    store.delete_file(source.id()).expect("delete projections");
    store.delete_file(source.id()).expect("idempotent delete");
    assert!(
        store
            .search_fts("orchard", 10, None)
            .expect("search deleted")
            .is_empty()
    );
}

#[test]
fn embeddings_round_trip_as_fp16_and_remain_searchable() {
    let home = tempfile::tempdir().expect("storage");
    let store = metadata_store(home.path());
    let (source, entities, entries) = metadata_fragments(1, "fp16");
    let mut entries = entries;
    entries[1].vector = vec![0.1, -0.2, 1.25];
    write_fixture(&store, &source, &entities, &entries);
    store.flush().expect("flush storage");

    let collection = store
        .collection("fixture/fixture")
        .expect("model collection");
    let stored = collection
        .fetch(&[entries[1].fragment_id.as_str()])
        .expect("fetch fragment");
    assert_eq!(stored.len(), 1);
    let decoded = zg_zvec_fp16::decode_embedding(&stored[0], "embedding")
        .expect("decode embedding")
        .expect("stored vector");
    assert_eq!(decoded.len(), entries[1].vector.len());
    for (decoded, original) in decoded.iter().zip(&entries[1].vector) {
        assert_eq!(
            decoded.to_bits(),
            half::f16::from_f32(*original).to_f32().to_bits()
        );
    }
    assert_ne!(decoded[0].to_bits(), entries[1].vector[0].to_bits());

    let hits = store
        .search_vector("fixture/fixture", &entries[1].vector, 1, None)
        .expect("vector search");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].document_id, entries[1].fragment_id.as_str());
    assert_eq!(hits[0].path, StorageSearchPath::Vector);
}

#[test]
fn empty_selection_lists_compile_to_false_without_native_in_syntax() {
    for filter in [
        StorageSearchFilter {
            file_ids: Some(Vec::new()),
            ..Default::default()
        },
        StorageSearchFilter {
            entity_ids: Some(Vec::new()),
            ..Default::default()
        },
        StorageSearchFilter {
            symbol_names: Some(Vec::new()),
            ..Default::default()
        },
        StorageSearchFilter {
            symbol_types: Some(Vec::new()),
            ..Default::default()
        },
    ] {
        assert_eq!(
            build_filter(Some(&filter), &DIRECTORY_LOOKUP).expect("empty filter"),
            Some("file_id IS NULL".into())
        );
    }
}

/// The store derives lexical text from (owner content slice + metadata) at
/// commit-prepare time. Expected values below are the literal outputs of
/// the former pipeline-owned `lexical_text` (moved verbatim to
/// `crate::extraction`), covering: code metadata present/absent, the
/// CSharp scope suppression, markdown heading/scope, a byte-range
/// fragment, image content, and the trailing-newline behavior.
#[test]
fn store_lexical_text_matches_former_pipeline_output() {
    fn entity(
        file_id: u32,
        content: Content,
        metadata: Option<crate::domain::EntityMetadata>,
        fragment_range: Range,
    ) -> Entity {
        let id = EntityId::new(FileId::new(file_id), &content, Range::Full).expect("entity id");
        Entity::new(
            id.clone(),
            FileId::new(file_id),
            Range::Full,
            content,
            metadata,
            vec![EntityFragment {
                id: FragmentId::new(&id, 0),
                range: fragment_range,
            }],
        )
        .expect("entity")
    }
    fn code(
        scope: Option<&str>,
        language: Option<Language>,
    ) -> Option<crate::domain::EntityMetadata> {
        Some(crate::domain::EntityMetadata::Code(CodeMetadata {
            symbol_type: Some(SymbolType::Function),
            symbol_name: Some("harvest".into()),
            scope: scope.map(str::to_owned),
            signature: Some("pub fn harvest()".into()),
            visibility: None,
            language,
            documentation: Some("Seasonal crop.".into()),
        }))
    }

    let cases: Vec<(Entity, &str)> = vec![
        // Code metadata present: symbol_name, scope, signature, doc lines.
        (
            entity(
                1,
                Content::Code("body text".into()),
                code(Some("Garden"), None),
                Range::Full,
            ),
            "harvest\nGarden\npub fn harvest()\nSeasonal crop.\nbody text\n",
        ),
        // CSharp: the scope line is suppressed, everything else kept.
        (
            entity(
                2,
                Content::Code("body text".into()),
                code(Some("Garden"), Some(Language::CSharp)),
                Range::Full,
            ),
            "harvest\npub fn harvest()\nSeasonal crop.\nbody text\n",
        ),
        // No metadata: content plus the trailing newline only.
        (
            entity(3, Content::Text("plain".into()), None, Range::Full),
            "plain\n",
        ),
        // Markdown: heading then scope, verbatim.
        (
            entity(
                4,
                Content::Text("section body".into()),
                Some(crate::domain::EntityMetadata::Markdown(MarkdownMetadata {
                    heading: Some("Heading".into()),
                    level: Some(2),
                    scope: Some("Parent".into()),
                })),
                Range::Full,
            ),
            "Heading\nParent\nsection body\n",
        ),
        // Byte-range fragment: only the sliced content, prefix unchanged.
        (
            entity(
                5,
                Content::Text("0123456789".into()),
                code(Some("Garden"), None),
                Range::Byte(ByteRange::new(2, 5).expect("range")),
            ),
            "harvest\nGarden\npub fn harvest()\nSeasonal crop.\n234\n",
        ),
        // Image: "[image:<fmt>]" in place of a text body.
        (
            entity(
                6,
                Content::Image(
                    crate::domain::ImageContent::new(vec![1, 2, 3], FileFormat::Png)
                        .expect("image"),
                ),
                code(Some("Garden"), None),
                Range::Full,
            ),
            "harvest\nGarden\npub fn harvest()\nSeasonal crop.\n[image:png]\n",
        ),
        // Content already ending in a newline still gains the separator.
        (
            entity(7, Content::Text("line\n".into()), None, Range::Full),
            "line\n\n",
        ),
    ];

    for (owner, expected) in &cases {
        let fragment = &owner.fragments()[0];
        let derived = fragment_lexical_text(owner, fragment).expect("derived lexical text");
        assert_eq!(derived, *expected);
        let borrowed_parts = crate::extraction::lexical_fragment_text_parts(owner, fragment)
            .expect("borrowed range parts");
        assert!(borrowed_parts.as_slice().len() <= 12);
        if matches!(owner.content(), Content::Image(_))
            && matches!(
                owner.metadata(),
                Some(crate::domain::EntityMetadata::Code(_))
            )
        {
            assert_eq!(borrowed_parts.as_slice().len(), 12);
        }
        assert_eq!(borrowed_parts.as_slice().concat(), derived);
        assert_eq!(
            crate::extraction::lexical_fragment_text_len(owner, fragment)
                .expect("fragment lexical length"),
            expected.len()
        );
        if let (Range::Byte(range), Content::Text(text) | Content::Code(text)) =
            (fragment.range, owner.content())
        {
            let parts = borrowed_parts.as_slice();
            let fragment_text = parts[parts.len() - 2];
            assert_eq!(
                fragment_text.as_ptr(),
                text[range.start_offset() as usize..range.end_offset() as usize].as_ptr()
            );
        }
        let content = crate::extraction::slice_fragment_content(owner, fragment)
            .expect("owned-compatible slice");
        assert_eq!(
            crate::extraction::lexical_text_parts(&content, owner.metadata())
                .as_slice()
                .concat(),
            derived
        );
        // The length estimator used for bulk write windows agrees exactly.
        assert_eq!(
            crate::extraction::lexical_text_len(&content, owner.metadata()),
            expected.len()
        );
    }
}

#[test]
fn query_limits_and_nul_text_preserve_native_boundaries() {
    assert!(top_k(MAX_TOP_K).is_ok());
    assert!(top_k(MAX_TOP_K + 1).is_err());
    assert_eq!(index_text("before\0after"), "before after");
    assert!(matches!(index_text("plain"), Cow::Borrowed(_)));
}

#[test]
fn reusable_vectors_are_loaded_by_fragment_identity_and_model() {
    let home = tempfile::tempdir().expect("storage");
    let store = metadata_store(home.path());
    let (source, entities, entries) = metadata_fragments(1, "reuse");
    let mut entries = entries;
    entries[1].vector = vec![0.25, -0.5, 1.0];
    for entry in &mut entries {
        entry.input_fingerprint = crate::utils::sha256_hex(entry.fragment_id.as_str().as_bytes());
    }
    write_fixture(&store, &source, &entities, &entries);
    store.flush().expect("flush storage");

    let ids = entries
        .iter()
        .map(|entry| entry.fragment_id.as_str().to_owned())
        .collect::<Vec<_>>();
    let vectors = store
        .load_vectors("fixture/fixture", &ids, None)
        .expect("load reusable vectors");
    assert_eq!(vectors.len(), entries.len());
    let decoded = &vectors[entries[1].fragment_id.as_str()];
    assert_eq!(decoded.vector.len(), entries[1].vector.len());
    for (decoded, original) in decoded.vector.iter().zip(&entries[1].vector) {
        assert_eq!(
            decoded.to_bits(),
            half::f16::from_f32(*original).to_f32().to_bits()
        );
    }
    assert_eq!(
        store
            .load_vectors("fixture/other", &ids, None)
            .expect_err("unknown model")
            .code(),
        crate::EngineError::INVALID_ARGUMENT
    );
}

#[test]
fn fts_expression_quotes_terms_and_rejects_empty_queries() {
    assert_eq!(
        fts_query_expression("access control"),
        Some("\"access\" OR \"control\"".to_owned())
    );
    assert_eq!(
        fts_query_expression("C++ \"quoted\" back\\slash"),
        Some("\"C++\" OR \"quoted\" OR \"back\" OR \"slash\"".to_owned())
    );
    assert_eq!(fts_query_expression("   ---   "), None);
    assert_eq!(fts_query_expression(""), None);
    let long = (0..80)
        .map(|index| format!("term{index}"))
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(
        fts_query_expression(&long)
            .expect("terms")
            .split(" OR ")
            .count(),
        64
    );
}

fn model_named(name: &str) -> EmbeddingModelInfo {
    EmbeddingModelInfo::new(
        crate::domain::model::ModelInfo::new(
            "fixture",
            name,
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

fn fts_scores(store: &Fragments, query: &str) -> Vec<(String, f64)> {
    let mut hits = store
        .search_fts(query, 20, None)
        .expect("fts search")
        .into_iter()
        .map(|hit| (hit.document_id, hit.score))
        .collect::<Vec<_>>();
    hits.sort_by(|a, b| a.0.cmp(&b.0));
    hits
}

fn e5_projection(dir: &Path, model_name: &str, vectors: [Vec<f32>; 2]) -> Fragments {
    super::super::zvec::initialize().expect("initialize zvec");
    let embedding = model_named(model_name);
    let store = Fragments::open(dir, &[embedding], false).expect("fragment storage");
    let (source, entities, mut entries) = metadata_fragments(1, "harvest");
    for (entry, vector) in entries.iter_mut().zip(vectors) {
        entry.model = format!("fixture/{model_name}");
        entry.vector = vector;
    }
    write_fixture(&store, &source, &entities, &entries);
    store.flush().expect("flush");
    store
}

#[test]
fn e5_fts_is_independent_of_embedding_values() {
    let a_dir = tempfile::tempdir().expect("store a");
    let b_dir = tempfile::tempdir().expect("store b");
    let a = e5_projection(
        a_dir.path(),
        "fixture-a",
        [vec![0.0, 1.0, 0.0], vec![1.0, 0.0, 0.0]],
    );
    let b = e5_projection(
        b_dir.path(),
        "fixture-b",
        [vec![0.7, -0.2, 0.5], vec![-0.3, 0.9, 0.1]],
    );
    let before_a = fts_scores(&a, "harvest");
    let before_b = fts_scores(&b, "harvest");
    eprintln!("before optimize: a={before_a:?} b={before_b:?}");
    assert_eq!(
        before_a, before_b,
        "FTS changed with embedding values before optimize"
    );
    a.optimize().expect("optimize a");
    b.optimize().expect("optimize b");
    let after_a = fts_scores(&a, "harvest");
    let after_b = fts_scores(&b, "harvest");
    eprintln!("after optimize: a={after_a:?} b={after_b:?}");
    assert_eq!(
        after_a, after_b,
        "FTS changed with embedding values after optimize"
    );
}
