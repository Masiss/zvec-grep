use crate::domain::{
    EntityId, FileGraphResult, FileId, FileIndexStatus, FileSnapshot, FragmentId, Range,
};
use crate::extraction::{ExtractionProfile, TextSource, extract_for_indexing};
use crate::storage::types::IndexedFragment;
use crate::utils::sha256;

use super::super::storage::FileStatusMark;

use super::super::budget;
use crate::storage::types::ReusableVector;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use futures_util::FutureExt;
use tempfile::tempdir;
use tokio::time::sleep;
use zg_host_native::NativeScanner;

use crate::{
    EngineResult,
    api::index::progress::IndexProgressPhase,
    domain::{
        Content, IndexDescriptor,
        model::{EmbeddingMetric, EmbeddingModelInfo},
    },
};

use super::super::embedding_control::{EMBEDDING_TRANSIENT_MAX_RETRIES, resolve_embedding_policy};
use super::super::entry::get_workspace_index_status;
use super::super::scan::MIN_DEFAULT_FILE_SIZE_BYTES;
use super::super::storage::{PlanRead, scope_contains};
use super::*;
use crate::{
    api::index::progress::IndexProgressReporter,
    domain::{Entity, EntityFragment, EntityMetadata, FileFormat},
};
use std::path::Path;
use std::sync::Mutex;
use tokio::sync::Notify;
use zg_host_native::{DiscoveredFile, HostError, SourceFile as HostSource};

#[test]
fn lexical_text_reserves_the_trailing_separator_with_large_fragments() {
    for text in ["a".repeat(1024), "dữ liệu 🦀\n".repeat(128)] {
        for content in [Content::Text(text.clone()), Content::Code(text.clone())] {
            let output = crate::extraction::lexical_text(&content, None);
            assert_eq!(output, format!("{text}\n"));
            assert!(
                output.capacity() <= output.len() + output.len() / 8 + 16,
                "the final newline must not double the fragment buffer: len={}, capacity={}",
                output.len(),
                output.capacity()
            );
        }
    }
}

#[test]
fn lexical_append_preserves_existing_prefix_and_content_separators() {
    let mut output = "heading\n".to_owned();
    crate::extraction::append_contents(
        &mut output,
        &[
            Content::Text("alpha\n".to_owned()),
            Content::Code("β\0".to_owned()),
            Content::Text(String::new()),
        ],
    );
    assert_eq!(output, "heading\nalpha\n\nβ\0\n\n");
}

#[test]
fn declaration_documentation_reaches_lexical_and_embedding_inputs() {
    let fixtures = [
        (
            FileFormat::Rust,
            "docs.rs",
            "#[doc = \"recallneedle\"]\n#[diagnostic::on_unimplemented(note = \"diagnostic_only\")]\npub trait Documented {}",
        ),
        (
            FileFormat::JavaScript,
            "docs.js",
            "/** recallneedle */\nexport const read = () => {};",
        ),
        (
            FileFormat::TypeScript,
            "docs.ts",
            "/** recallneedle */\nexport declare function read(): void;",
        ),
        (
            FileFormat::Go,
            "docs.go",
            "package demo\n// recallneedle\ntype Service struct {}",
        ),
    ];
    for (format, path, text) in fixtures {
        let source = TextSource {
            relative_path: SourcePath::new(path).expect("source path"),
            formats: vec![format],
            text: std::borrow::Cow::Borrowed(text),
        };
        let options = crate::extraction::ChunkOptions::default();
        let extracted = extract_for_indexing(&source, options, &mut ExtractionProfile::default())
            .expect("extract code");
        let entities = bind_entities(FileId::new(42), extracted.fragments).expect("bind entities");
        assert_eq!(entities.len(), 1, "{format:?}");
        let entity = &entities[0];
        let Some(EntityMetadata::Code(metadata)) = entity.metadata() else {
            panic!("code metadata expected");
        };
        assert!(
            !metadata
                .signature
                .as_deref()
                .expect("signature")
                .contains("recallneedle")
        );
        let Content::Code(content) = entity.content() else {
            panic!("code content expected");
        };
        assert!(!content.contains("recallneedle"));
        let models = vec![Arc::from("fixture/model"); entities.len()];
        let prepared = prepare_fragments(&entities, &models).expect("index inputs");
        assert!(!prepared.is_empty());
        for item in prepared {
            let entity = &entities[item.entity_index as usize];
            let entity_fragment = &entity.fragments()[item.fragment_ordinal as usize];
            let content = slice_fragment_content(entity, entity_fragment).expect("slice");
            let fts_text = crate::extraction::lexical_text(&content, entity.metadata());
            assert!(fts_text.contains("recallneedle"), "{format:?}");
            let contents = embedding_contents_for(entity, entity_fragment, options.max_chunk_chars)
                .expect("embedding inputs");
            let [Content::Code(embedding_text)] = contents.as_slice() else {
                panic!("code embedding expected");
            };
            assert!(embedding_text.contains("recallneedle"), "{format:?}");
            assert!(!fts_text.contains("diagnostic_only"));
            assert!(!embedding_text.contains("diagnostic_only"));
        }
    }
}

#[test]
fn binding_preserves_complete_entities_and_independent_fragment_ids() {
    let source = TextSource {
        relative_path: SourcePath::new("README.md").expect("source path"),
        formats: vec![FileFormat::Markdown],
        text: std::borrow::Cow::Owned(format!(
            "preamble\n\n# Heading\n\n{}",
            "source contents ".repeat(80)
        )),
    };
    let options = crate::extraction::ChunkOptions {
        max_chunk_chars: Some(64),
        chunk_overlap_chars: Some(0),
    };
    let extracted = extract_for_indexing(&source, options, &mut ExtractionProfile::default())
        .expect("extract markdown");
    let file_id = FileId::new(42);
    let entities = bind_entities(file_id, extracted.fragments.clone()).expect("bind entities");
    let mut reordered = extracted.fragments;
    reordered.reverse();
    for (index, entity) in reordered.iter_mut().enumerate() {
        entity.index = index + 100;
    }
    let mut rebound = bind_entities(file_id, reordered).expect("bind reordered entities");
    rebound.reverse();
    assert_eq!(entities, rebound);
    let mut ids = HashSet::new();
    for entity in &entities {
        assert!(ids.insert(entity.id().as_str()));
        for (ordinal, fragment) in entity.fragments().iter().enumerate() {
            assert!(ids.insert(fragment.id.as_str()));
            assert_eq!(
                fragment.id.as_str(),
                format!("{}{:08x}", entity.id().as_str(), ordinal)
            );
        }
        if let crate::domain::Range::Text(range) = entity.source_range() {
            assert_eq!(
                entity.content(),
                &Content::Text(
                    crate::utils::slice_text(
                        &source.text,
                        range.start_byte_offset(),
                        range.end_byte_offset()
                    )
                    .expect("source range")
                    .into()
                )
            );
        }
    }
    let models = vec![Arc::from("fixture/model"); entities.len()];
    let prepared = prepare_fragments(&entities, &models).expect("embedding inputs");
    assert_eq!(
        prepared.len(),
        entities
            .iter()
            .map(|entity| entity.fragments().len())
            .sum::<usize>()
    );
    let section = entities
        .iter()
        .find(|entity| entity.fragments().len() > 1)
        .expect("long section");
    for item in prepared
        .iter()
        .filter(|item| entities[item.entity_index as usize].id() == section.id())
    {
        let entity = &entities[item.entity_index as usize];
        let entity_fragment = &entity.fragments()[item.fragment_ordinal as usize];
        let contents = embedding_contents_for(entity, entity_fragment, options.max_chunk_chars)
            .expect("embedding inputs");
        let [Content::Text(text)] = contents.as_slice() else {
            panic!("text embedding")
        };
        assert!(text.starts_with("heading: "));
        assert!(crate::utils::utf16_len(text) <= 64);
    }
}

#[test]
fn embedding_fingerprint_binds_function_identity_and_input() {
    let info = EmbeddingModelInfo::new(
        crate::domain::model::ModelInfo::new(
            "local".to_owned(),
            "fixture".to_owned(),
            [crate::domain::ContentKind::Text],
            4,
        )
        .expect("model info"),
        2,
        EmbeddingMetric::Cosine,
        Some(64),
        None,
    )
    .expect("embedding info");
    let input = vec![Content::Text("same bytes".to_owned())];
    let baseline = embedding_input_fingerprint(&info, "artifact-a", &input).expect("fingerprint");
    assert_eq!(
        baseline,
        embedding_input_fingerprint(&info, "artifact-a", &input).expect("stable"),
    );
    assert_ne!(
        baseline,
        embedding_input_fingerprint(&info, "artifact-b", &input).expect("other artifact"),
        "a different embedding function must not authorize reuse",
    );
    assert_ne!(
        baseline,
        embedding_input_fingerprint(
            &info,
            "artifact-a",
            &[Content::Text("other bytes".to_owned())],
        )
        .expect("other input"),
    );
    // A v1 sidecar (pre-E2) hashes only (version=1, model, input). The
    // version/identity change must make it a permanent cache miss rather
    // than silently authorizing reuse under the new function identity.
    let legacy = crate::utils::sha256_hex(
        &serde_json::to_vec(&(1_u32, &info, &input)).expect("legacy fingerprint"),
    );
    assert_ne!(baseline, legacy);

    // Artifact/config changes are represented in model metadata even when
    // the opaque backend identity string is unchanged.
    let changed_config = EmbeddingModelInfo::new(
        crate::domain::model::ModelInfo::new(
            "local".to_owned(),
            "fixture".to_owned(),
            [crate::domain::ContentKind::Text],
            4,
        )
        .expect("model info"),
        3,
        EmbeddingMetric::Cosine,
        Some(128),
        None,
    )
    .expect("changed embedding info");
    assert_ne!(
        baseline,
        embedding_input_fingerprint(&changed_config, "artifact-a", &input)
            .expect("changed config fingerprint"),
    );

    // Backend implementation/revision upgrades use the same opaque
    // identity contract as artifact/template changes.
    assert_ne!(
        embedding_input_fingerprint(&info, "backend-build-a", &input).expect("old backend"),
        embedding_input_fingerprint(&info, "backend-build-b", &input).expect("new backend"),
    );
}

#[test]
fn fragment_fingerprint_matches_materialized_embedding_input() {
    // The clone-free fingerprint (hashing borrowed fragment text) must
    // equal hashing the materialized embedding input exactly, across
    // metadata present/absent and Full/Byte fragment ranges: persisted
    // fingerprints authorize vector reuse, so any drift would silently
    // miss (or wrongly hit) the reuse cache.
    let prefix = [7u8; 32];
    let long_rust =
        "/// recallneedle docs\npub fn service() -> u32 { let mut total = 0; for value in 0..64 { total += value; } total }\n"
            .to_string();
    let fixtures: [(Vec<FileFormat>, &str, String, Option<usize>); 4] = [
        // Code metadata + Full range.
        (vec![FileFormat::Rust], "a.rs", long_rust.clone(), None),
        // Code metadata + Byte ranges (forced chunking).
        (vec![FileFormat::Rust], "a.rs", long_rust, Some(48)),
        // No metadata + Byte ranges (plain-text chunking).
        (
            vec![FileFormat::Text],
            "a.txt",
            "alpha beta gamma delta epsilon zeta eta theta ".repeat(8),
            Some(48),
        ),
        // No metadata + Full range, Unicode text.
        (
            vec![FileFormat::Text],
            "a.txt",
            "dữ liệu 🦀 recallneedle".to_owned(),
            None,
        ),
    ];
    for (formats, path, text, max_chunk_chars) in fixtures {
        let format = formats[0];
        let source = TextSource {
            relative_path: SourcePath::new(path).expect("source path"),
            formats,
            text: std::borrow::Cow::Borrowed(&text),
        };
        let options = crate::extraction::ChunkOptions {
            max_chunk_chars,
            chunk_overlap_chars: Some(0),
        };
        let extracted = extract_for_indexing(&source, options, &mut ExtractionProfile::default())
            .expect("extract");
        let entities = bind_entities(FileId::new(42), extracted.fragments).expect("bind");
        assert!(
            !entities.is_empty(),
            "{format:?} fixture produced no entities"
        );
        for entity in &entities {
            for fragment in entity.fragments() {
                for max in [max_chunk_chars, None] {
                    let contents = embedding_contents_for(entity, fragment, max).expect("contents");
                    let materialized = embedding_input_fingerprint_with_prefix(&prefix, &contents);
                    let borrowed =
                        embedding_fingerprint_for_fragment(&prefix, entity, fragment, max)
                            .expect("fragment fingerprint");
                    assert_eq!(borrowed, materialized, "{format:?} max={max:?}");
                }
            }
        }
    }
}

#[test]
fn dedup_shares_vectors_without_merging_canonical_identity_or_fts() {
    // Both files carry the same persisted fingerprint (helper default),
    // so their inputs embed once while entity identities stay distinct.
    let files = vec![
        prepared_test_file(&["alpha"], 0),
        prepared_test_file(&["beta"], 1),
    ];
    let plan = plan_embedding_batch(&files).expect("plan batch");
    assert_eq!(plan.requested, 2);
    assert_eq!(plan.contents.len(), 1, "identical inputs embed once");
    assert_eq!(plan.positions, vec![0, 0]);
    assert_ne!(files[0].entities[0].id(), files[1].entities[0].id());
    assert_ne!(
        files[0]
            .fragment_embedding_contents(&files[0].fragments[0])
            .expect("materialize"),
        files[1]
            .fragment_embedding_contents(&files[1].fragments[0])
            .expect("materialize")
    );
}

#[test]
fn dedup_without_persisted_identity_is_same_pass_only() {
    let mut files = vec![
        prepared_test_file(&["alpha"], 0),
        prepared_test_file(&["alpha"], 1),
        prepared_test_file(&["beta"], 2),
    ];
    for file in &mut files {
        file.fragments[0].embedding_fingerprint = String::new();
    }
    let plan = plan_embedding_batch(&files).expect("plan batch");
    assert_eq!(plan.requested, 3);
    assert_eq!(
        plan.contents.len(),
        2,
        "identical inputs share one same-pass inference"
    );
    assert_eq!(plan.positions, vec![0, 0, 1]);
    assert_eq!(plan.cross_file_duplicates, 1);
}

#[test]
fn fresh_batch_materializes_unique_inputs_without_retaining_copies() {
    let mut files = vec![
        prepared_test_file(&["same"], 0),
        prepared_test_file(&["same"], 1),
        prepared_test_file(&["reused"], 2),
    ];
    files[2].fragments[0].reusable_vector = Some(vec![1.0, 0.0]);
    let expected = vec![Content::Text("same".to_owned())];

    let plan = plan_embedding_batch(&files).expect("plan batch");
    assert_eq!(plan.requested, 2);
    assert_eq!(plan.contents, vec![expected.clone()]);
    assert_eq!(plan.positions, vec![0, 0]);
    // Inputs re-materialize identically from entities on demand (the
    // fallback path relies on this; nothing was moved out of fragments).
    assert_eq!(
        files[0]
            .fragment_embedding_contents(&files[0].fragments[0])
            .expect("materialize"),
        expected.clone()
    );
    assert_eq!(
        files[1]
            .fragment_embedding_contents(&files[1].fragments[0])
            .expect("materialize"),
        expected
    );
    assert_eq!(files[2].pending_embedding_count(), 0);
}

#[test]
fn prepared_content_and_fts_stay_with_their_fragment_vectors_at_commit() {
    use crate::domain::{ByteRange, MarkdownMetadata};

    let bodies = [" 中😀\0\r\n", "尾巴\n"];
    let file_id = FileId::new(42);
    let content = Content::Text(bodies.concat());
    let entity_id = EntityId::new(file_id, &content, Range::Full).expect("entity id");
    let entity = Entity::new(
        entity_id.clone(),
        file_id,
        Range::Full,
        content,
        Some(EntityMetadata::Markdown(MarkdownMetadata {
            heading: Some("Heading".into()),
            scope: Some("Parent".into()),
            level: Some(2),
        })),
        vec![
            EntityFragment {
                id: FragmentId::new(&entity_id, 0),
                range: Range::Byte(ByteRange::new(0, 11).expect("first range")),
            },
            EntityFragment {
                id: FragmentId::new(&entity_id, 1),
                range: Range::Byte(ByteRange::new(11, 18).expect("second range")),
            },
        ],
    )
    .expect("entity");
    let entities = vec![entity];
    let models = vec![Arc::from("fixture/model")];
    let fragments = prepare_fragments(&entities, &models).expect("prepare fragments");
    let storage = MemoryStorage::default();
    let graph = FileGraphResult {
        pending_refs: vec![crate::domain::PendingRef {
            owner_id: format!("f{}", file_id.get()),
            ref_name: "target".into(),
            receiver_name: None,
            ref_kind: crate::domain::GraphEdgeKind::Calls,
            arity: None,
            line: 1,
            column: 0,
            status: crate::domain::PendingRefStatus::Pending,
            metadata: std::collections::BTreeMap::new(),
        }],
        ..FileGraphResult::default()
    };
    let prepared = PreparedFile {
        file: FileRecord::new(
            file_id,
            SourcePath::new("file.md").expect("path"),
            FileSnapshot {
                size_bytes: 18,
                modified_epoch_ms: None,
                content_hash: Some(crate::utils::sha256(bodies.concat().as_bytes())),
            },
            FileIndexStatus::NotIndexed,
        )
        .expect("file record"),
        entities,
        fragments,
        graph: graph.clone(),
        reconcile: ReconcileStats::default(),
        prepared_payload_bytes: 0,
        embedding_max_chars: None,
    };
    // Both projections materialize identically from entity content.
    for (fragment, body) in prepared.fragments.iter().zip(bodies) {
        let entity = &prepared.entities[fragment.entity_index as usize];
        let entity_fragment = &entity.fragments()[fragment.fragment_ordinal as usize];
        let content = slice_fragment_content(entity, entity_fragment).expect("slice");
        assert_eq!(
            crate::extraction::lexical_text(&content, entity.metadata()),
            format!("Heading\nParent\n{body}\n")
        );
        let contents = prepared
            .fragment_embedding_contents(fragment)
            .expect("embedding inputs");
        let [Content::Text(embedding)] = contents.as_slice() else {
            panic!("text embedding");
        };
        assert!(embedding.starts_with("heading: Heading\n"));
        assert!(embedding.ends_with(body));
    }
    let vectors = vec![vec![1.0, 0.0], vec![0.0, 1.0]];
    // The store's incremental path: what `CommitSink` picks when the run is
    // not a fresh build. The streaming path has its own coverage in
    // `storage/store` and in `fresh_build_bulk_commits_multiple_files_together`.
    let commit = prepare_file_commit(prepared, vectors.clone()).expect("prepare commit");
    commit_incremental_file(&storage, &commit, &mut IndexWriteStats::default())
        .expect("commit prepared fragments");
    assert_eq!(
        storage.graphs.lock().expect("stored graph")[&file_id],
        graph
    );
    let entries = storage.entries.lock().expect("stored entries");
    for (((entry, _body), vector), ordinal) in entries[&file_id]
        .iter()
        .zip(bodies)
        .zip(vectors)
        .zip(0_u32..)
    {
        assert_eq!(entry.entity_id, entity_id);
        assert_eq!(entry.fragment_id, FragmentId::new(&entity_id, ordinal));
        assert_eq!(entry.model, "fixture/model");
        assert_eq!(entry.vector, vector);
        // Entries no longer carry lexical text; the entities retained by
        // the commit derive exactly this text (asserted above).
    }
}

#[derive(Default)]
struct MemoryStorage {
    files: Mutex<Vec<FileRecord>>,
    bulk_ingestion: AtomicBool,
    bulk_batches: Mutex<Vec<Vec<FileId>>>,
    graphs: Mutex<HashMap<FileId, FileGraphResult>>,
    entries: Mutex<HashMap<FileId, Vec<IndexedFragment>>>,
    identities: Mutex<HashMap<PathBuf, FileId>>,
    resolved_paths: Mutex<Vec<Vec<PathBuf>>>,
    finalized: AtomicUsize,
    failed_markers: AtomicUsize,
    fail_replacements_once: Mutex<HashSet<FileId>>,
    fail_snapshot_updates: AtomicBool,
    snapshot_update_failed: Notify,
    reusable_vectors: Mutex<HashMap<String, ReusableVector>>,
    fail_vector_fetch: AtomicBool,
}

impl MemoryStorage {
    fn bulk_ingest_files(
        &self,
        files: &[BulkIngestFile<'_>],
    ) -> EngineResult<Vec<Result<(), EngineError>>> {
        crate::utils::lock_mutex(&self.bulk_batches)
            .push(files.iter().map(|file| file.file.id()).collect());
        let mut results = Vec::with_capacity(files.len());
        for file in files {
            match self.replace_file(file.file, file.entities, file.entries, file.graph) {
                Ok(()) => results.push(Ok(())),
                Err(error) if error.code() == EngineError::INVALID_ARGUMENT => {
                    results.push(Err(error));
                }
                Err(error) => return Err(error),
            }
        }
        Ok(results)
    }

    fn resolve_file_ids(&self, paths: &[PathBuf]) -> EngineResult<Vec<FileId>> {
        self.resolved_paths
            .lock()
            .expect("record allocation")
            .push(paths.to_vec());
        let mut identities = crate::utils::lock_mutex(&self.identities);
        paths
            .iter()
            .map(|path| {
                if let Some(id) = identities.get(path) {
                    return Ok(*id);
                }
                let id = FileId::new(u32::try_from(identities.len()).expect("fixture ID"));
                identities.insert(path.clone(), id);
                Ok(id)
            })
            .collect()
    }

    fn list_files(&self) -> EngineResult<Vec<FileRecord>> {
        Ok(crate::utils::lock_mutex(&self.files).clone())
    }

    fn replace_file(
        &self,
        file: &FileRecord,
        entities: &[Entity],
        entries: &[IndexedFragment],
        graph: &FileGraphResult,
    ) -> EngineResult<()> {
        if self
            .fail_replacements_once
            .lock()
            .expect("failure injection")
            .remove(&file.id())
        {
            return Err(EngineError::storage_failure("injected replacement failure"));
        }
        self.graphs
            .lock()
            .expect("stored graphs")
            .insert(file.id(), graph.clone());
        let mut stored = file.clone();
        stored.set_index_status(FileIndexStatus::Indexed {
            indexed_epoch_ms: 1,
            entity_count: entities.len() as u64,
        })?;
        self.entries
            .lock()
            .expect("stored entries")
            .insert(file.id(), entries.to_vec());
        let mut vectors = self.reusable_vectors.lock().expect("reusable vectors");
        for entry in entries {
            let input_fingerprint = if entry.input_fingerprint.is_empty() {
                vec![0; 32]
            } else {
                hex::decode(&entry.input_fingerprint).unwrap_or_default()
            };
            vectors.insert(
                entry.fragment_id.as_str().to_owned(),
                ReusableVector {
                    vector: entry.vector.clone(),
                    input_fingerprint,
                    canonical_fingerprint: vec![1; 32],
                    fingerprint_version: 1,
                },
            );
        }
        drop(vectors);
        let mut files = crate::utils::lock_mutex(&self.files);
        if let Some(existing) = files
            .iter_mut()
            .find(|existing| existing.id() == stored.id())
        {
            *existing = stored;
        } else {
            files.push(stored);
        }
        Ok(())
    }

    fn update_file_snapshot(&self, file: &FileRecord) -> EngineResult<()> {
        if self.fail_snapshot_updates.load(Ordering::Acquire) {
            self.snapshot_update_failed.notify_one();
            return Err(EngineError::storage_failure(
                "injected snapshot update failure",
            ));
        }
        let mut files = self.files.lock().expect("files");
        let stored = files
            .iter_mut()
            .find(|stored| stored.id() == file.id())
            .expect("existing file");
        stored.set_snapshot(file.snapshot().clone())
    }

    fn mark_file_failed(&self, file: &FileRecord, error: &str) -> EngineResult<()> {
        self.failed_markers.fetch_add(1, Ordering::AcqRel);
        self.graphs
            .lock()
            .expect("stored graphs")
            .remove(&file.id());
        self.entries
            .lock()
            .expect("stored entries")
            .remove(&file.id());
        let mut stored = file.clone();
        stored.set_index_status(FileIndexStatus::Failed {
            error: error.to_owned(),
        })?;
        let mut files = crate::utils::lock_mutex(&self.files);
        if let Some(existing) = files
            .iter_mut()
            .find(|existing| existing.id() == stored.id())
        {
            *existing = stored;
        } else {
            files.push(stored);
        }
        Ok(())
    }

    fn mark_file_skipped(&self, file: &FileRecord, reason: &str) -> EngineResult<()> {
        self.graphs
            .lock()
            .expect("stored graphs")
            .remove(&file.id());
        self.entries
            .lock()
            .expect("stored entries")
            .remove(&file.id());
        let mut stored = file.clone();
        stored.set_index_status(FileIndexStatus::Skipped {
            reason: reason.to_owned(),
        })?;
        let mut files = crate::utils::lock_mutex(&self.files);
        if let Some(existing) = files
            .iter_mut()
            .find(|existing| existing.id() == stored.id())
        {
            *existing = stored;
        } else {
            files.push(stored);
        }
        Ok(())
    }

    fn delete_file(&self, file_id: FileId) -> EngineResult<()> {
        self.graphs.lock().expect("stored graphs").remove(&file_id);
        self.entries
            .lock()
            .expect("stored entries")
            .remove(&file_id);
        crate::utils::lock_mutex(&self.files).retain(|file| file.id() != file_id);
        Ok(())
    }

    fn finalize_writes(&self) -> EngineResult<()> {
        self.finalized.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }

    fn load_reusable_vectors(
        &self,
        file_id: FileId,
        _model: &str,
    ) -> EngineResult<HashMap<String, ReusableVector>> {
        if self
            .fail_vector_fetch
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return Err(EngineError::storage_failure(
                "injected vector readback failure",
            ));
        }
        let is_indexed = self.files.lock().expect("files").iter().any(|file| {
            file.id() == file_id && matches!(file.index_status(), FileIndexStatus::Indexed { .. })
        });
        if !is_indexed {
            return Ok(HashMap::new());
        }
        Ok(self
            .reusable_vectors
            .lock()
            .expect("reusable vectors")
            .clone())
    }
}

impl IndexStorage for MemoryStorage {
    fn plan_read(&self, scope: PlanScope<'_>) -> EngineResult<PlanRead> {
        let all = self.list_files()?;
        let max_indexed_epoch_ms = all
            .iter()
            .filter_map(|file| file.index_status().indexed_epoch_ms())
            .max();
        let (files, unfinished_paths) = match &scope {
            PlanScope::Full => (all, Vec::new()),
            PlanScope::Scoped { root, paths } => {
                let unfinished_paths: Vec<PathBuf> = all
                    .iter()
                    .filter(|file| {
                        matches!(
                            file.index_status(),
                            FileIndexStatus::NotIndexed | FileIndexStatus::Deleting
                        )
                    })
                    .map(|file| file.relative_path().as_path().to_path_buf())
                    .collect();
                let mut effective: Vec<PathBuf> = paths.to_vec();
                effective.extend(unfinished_paths.iter().map(|path| root.join(path)));
                let files = all
                    .into_iter()
                    .filter(|file| scope_contains(root, &effective, file.relative_path().as_path()))
                    .collect();
                (files, unfinished_paths)
            }
        };
        Ok(PlanRead {
            files,
            unfinished_paths,
            max_indexed_epoch_ms,
            read_only: false,
            fresh_build: self.bulk_ingestion.load(Ordering::Acquire),
        })
    }

    fn resolve_file_ids(&self, paths: &[PathBuf]) -> EngineResult<Vec<FileId>> {
        self.resolve_file_ids(paths)
    }

    fn commit(&self, commits: Vec<FileCommit<'_>>) -> EngineResult<Vec<Result<(), EngineError>>> {
        let mut outcomes = Vec::new();
        for commit in commits {
            match commit {
                FileCommit::Replace {
                    file,
                    entities,
                    entries,
                    graph,
                } => outcomes.push(self.replace_file(file, entities, entries, graph)),
                FileCommit::Bulk(files) => {
                    outcomes.extend(self.bulk_ingest_files(&files)?);
                }
                FileCommit::Snapshot { file } => {
                    outcomes.push(self.update_file_snapshot(file));
                }
                FileCommit::Delete { file_id } => {
                    outcomes.push(self.delete_file(file_id));
                }
            }
        }
        Ok(outcomes)
    }

    fn record_status(&self, file: &FileRecord, mark: FileStatusMark) -> EngineResult<()> {
        match mark {
            FileStatusMark::Failed(error) => self.mark_file_failed(file, &error),
            FileStatusMark::Skipped(reason) => self.mark_file_skipped(file, &reason),
        }
    }

    fn finalize(&self) -> EngineResult<Vec<(String, std::time::Duration)>> {
        self.finalize_writes()?;
        Ok(Vec::new())
    }

    fn load_reusable_vectors(
        &self,
        file_id: FileId,
        model: &str,
    ) -> EngineResult<HashMap<String, ReusableVector>> {
        self.load_reusable_vectors(file_id, model)
    }
}

struct RecordingScanner {
    inner: NativeScanner,
    requests: Mutex<Vec<ScanRequest>>,
    reads: AtomicUsize,
    cancel_reads: AtomicBool,
}

impl RecordingScanner {
    fn new() -> Self {
        Self {
            inner: NativeScanner::default(),
            requests: Mutex::new(Vec::new()),
            reads: AtomicUsize::new(0),
            cancel_reads: AtomicBool::new(false),
        }
    }
}

#[async_trait]
impl WorkspaceScannerPort for RecordingScanner {
    async fn discover(
        &self,
        request: &ScanRequest,
        control: &TaskControl,
    ) -> Result<ScanSnapshot, HostError> {
        crate::utils::lock_mutex(&self.requests).push(request.clone());
        self.inner.discover(request, control).await
    }

    async fn read_batch(
        &self,
        request: &ReadBatchRequest,
        control: &TaskControl,
    ) -> Result<Vec<HostSource>, HostError> {
        self.reads.fetch_add(1, Ordering::AcqRel);
        if self.cancel_reads.load(Ordering::Acquire) {
            return Err(HostError::cancelled("cancelled while reading source"));
        }
        self.inner.read_batch(request, control).await
    }
}

struct ConcurrentModel {
    info: EmbeddingModelInfo,
    prepare_calls: AtomicUsize,
    prepare_failures: AtomicUsize,
    calls: AtomicUsize,
    active: AtomicUsize,
    maximum_active: AtomicUsize,
    fail_embeddings: bool,
    fail_shared: bool,
    transient_failures: AtomicUsize,
    rejected_text: Option<&'static str>,
}

struct DrainingFailureModel {
    info: EmbeddingModelInfo,
    fail_first: bool,
    calls: AtomicUsize,
    active: AtomicUsize,
    calls_changed: Notify,
    failure_emitted: AtomicBool,
    failure_changed: Notify,
    released: AtomicBool,
    release_changed: Notify,
}

struct UnknownModifiedScanner(NativeScanner);

#[async_trait]
impl WorkspaceScannerPort for UnknownModifiedScanner {
    async fn discover(
        &self,
        request: &ScanRequest,
        control: &TaskControl,
    ) -> Result<ScanSnapshot, HostError> {
        let mut snapshot = self.0.discover(request, control).await?;
        for file in &mut snapshot.files {
            file.modified_epoch_ms = None;
            file.source_fingerprint = format!("unknown-mtime:{}", file.size_bytes);
        }
        Ok(snapshot)
    }

    async fn read_batch(
        &self,
        request: &ReadBatchRequest,
        control: &TaskControl,
    ) -> Result<Vec<HostSource>, HostError> {
        let mut sources = self.0.read_batch(request, control).await?;
        for file in &mut sources {
            file.source_fingerprint = format!("unknown-mtime:{}", file.bytes.len());
        }
        Ok(sources)
    }
}

impl ConcurrentModel {
    fn new() -> Self {
        Self {
            info: EmbeddingModelInfo::new(
                crate::domain::model::ModelInfo::new(
                    "local".to_owned(),
                    "test".to_owned(),
                    [
                        crate::domain::ContentKind::Text,
                        crate::domain::ContentKind::Code,
                        crate::domain::ContentKind::Image,
                    ],
                    1,
                )
                .expect("valid model metadata"),
                2,
                EmbeddingMetric::Cosine,
                Some(64),
                None,
            )
            .expect("valid embedding metadata"),
            prepare_calls: AtomicUsize::new(0),
            prepare_failures: AtomicUsize::new(0),
            calls: AtomicUsize::new(0),
            active: AtomicUsize::new(0),
            maximum_active: AtomicUsize::new(0),
            fail_embeddings: false,
            fail_shared: false,
            transient_failures: AtomicUsize::new(0),
            rejected_text: None,
        }
    }
}

impl DrainingFailureModel {
    fn new() -> Self {
        Self {
            fail_first: true,
            info: EmbeddingModelInfo::new(
                crate::domain::model::ModelInfo::new(
                    "local".to_owned(),
                    "test".to_owned(),
                    [
                        crate::domain::ContentKind::Text,
                        crate::domain::ContentKind::Code,
                        crate::domain::ContentKind::Image,
                    ],
                    1,
                )
                .expect("valid model metadata"),
                2,
                EmbeddingMetric::Cosine,
                Some(64),
                None,
            )
            .expect("valid embedding metadata"),
            calls: AtomicUsize::new(0),
            active: AtomicUsize::new(0),
            calls_changed: Notify::new(),
            failure_emitted: AtomicBool::new(false),
            failure_changed: Notify::new(),
            released: AtomicBool::new(false),
            release_changed: Notify::new(),
        }
    }

    async fn wait_for_both_calls(&self) {
        loop {
            let notified = self.calls_changed.notified();
            if self.calls.load(Ordering::Acquire) >= 2 {
                return;
            }
            notified.await;
        }
    }

    async fn wait_for_release(&self) {
        loop {
            let notified = self.release_changed.notified();
            if self.released.load(Ordering::Acquire) {
                return;
            }
            notified.await;
        }
    }

    fn release(&self) {
        self.released.store(true, Ordering::Release);
        self.release_changed.notify_waiters();
    }
}

#[async_trait]
impl IndexEmbeddingRuntime for ConcurrentModel {
    fn info(&self) -> &EmbeddingModelInfo {
        &self.info
    }

    fn concurrency_defaults(&self) -> EmbeddingConcurrencyDefaults {
        EmbeddingConcurrencyDefaults {
            initial: 2,
            maximum: 2,
        }
    }

    async fn prepare(
        &self,
        options: EmbeddingPrepareOptions,
        _progress: Option<IndexProgressReporter>,
    ) -> Result<(), ModelError> {
        self.prepare_calls.fetch_add(1, Ordering::AcqRel);
        if options
            .signal
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(ModelError::cancelled("fixture preparation was cancelled"));
        }
        if self
            .prepare_failures
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |remaining| {
                remaining.checked_sub(1)
            })
            .is_ok()
        {
            return Err(ModelError::storage_failure(
                "injected model preparation failure",
            ));
        }
        Ok(())
    }

    async fn embed(
        &self,
        contents: &[Vec<Content>],
        _options: EmbeddingOptions,
        _progress: Option<IndexProgressReporter>,
    ) -> Result<EmbeddingResult, ModelError> {
        self.calls.fetch_add(1, Ordering::AcqRel);
        if self
            .transient_failures
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |remaining| {
                remaining.checked_sub(1)
            })
            .is_ok()
        {
            return Err(ModelError::internal("injected transient embedding failure")
                .transient(Some(Duration::ZERO)));
        }
        if self.fail_shared {
            return Err(ModelError::storage_failure(
                "injected shared embedding failure",
            ));
        }
        if self.fail_embeddings {
            return Err(ModelError::internal("injected embedding failure"));
        }
        if self.rejected_text.is_some_and(|rejected| {
            contents
                .iter()
                .flatten()
                .any(|content| matches!(content, Content::Text(text) if text.contains(rejected)))
        }) {
            return Err(ModelError::invalid_argument(
                "injected request-specific embedding failure",
            ));
        }
        let active = self.active.fetch_add(1, Ordering::AcqRel) + 1;
        self.maximum_active.fetch_max(active, Ordering::AcqRel);
        sleep(Duration::from_millis(10)).await;
        self.active.fetch_sub(1, Ordering::AcqRel);
        Ok(EmbeddingResult {
            vectors: contents.iter().map(|_| vec![1.0, 0.0]).collect(),
            truncated: Vec::new(),
        })
    }
}

#[async_trait]
impl IndexEmbeddingRuntime for DrainingFailureModel {
    fn info(&self) -> &EmbeddingModelInfo {
        &self.info
    }

    fn concurrency_defaults(&self) -> EmbeddingConcurrencyDefaults {
        EmbeddingConcurrencyDefaults {
            initial: 2,
            maximum: 2,
        }
    }

    async fn prepare(
        &self,
        _options: EmbeddingPrepareOptions,
        _progress: Option<IndexProgressReporter>,
    ) -> Result<(), ModelError> {
        Ok(())
    }

    async fn embed(
        &self,
        contents: &[Vec<Content>],
        _options: EmbeddingOptions,
        _progress: Option<IndexProgressReporter>,
    ) -> Result<EmbeddingResult, ModelError> {
        let call = self.calls.fetch_add(1, Ordering::AcqRel);
        self.active.fetch_add(1, Ordering::AcqRel);
        self.calls_changed.notify_waiters();
        self.wait_for_both_calls().await;

        if call == 0 {
            self.active.fetch_sub(1, Ordering::AcqRel);
            if !self.fail_first {
                return Ok(EmbeddingResult {
                    vectors: contents.iter().map(|_| vec![1.0, 0.0]).collect(),
                    truncated: Vec::new(),
                });
            }
            self.failure_emitted.store(true, Ordering::Release);
            self.failure_changed.notify_waiters();
            return Err(ModelError::storage_failure(
                "injected terminal embedding failure",
            ));
        }

        // Intentionally ignore cancellation to model native work that has already
        // entered a blocking inference runtime and must be drained by its caller.
        self.wait_for_release().await;
        self.active.fetch_sub(1, Ordering::AcqRel);
        Ok(EmbeddingResult {
            vectors: contents.iter().map(|_| vec![1.0, 0.0]).collect(),
            truncated: Vec::new(),
        })
    }
}

fn prepared_test_file(texts: &[&str], ordinal: u32) -> PreparedFile {
    let file_id = FileId::new(100 + ordinal);
    let mut entities = Vec::with_capacity(texts.len());
    let mut fragments = Vec::with_capacity(texts.len());
    for (index, text) in texts.iter().enumerate() {
        let content = Content::Text((*text).to_owned());
        let entity_id = EntityId::new(file_id, &content, Range::Full).expect("fixture entity ID");
        entities.push(
            Entity::new(
                entity_id.clone(),
                file_id,
                Range::Full,
                content,
                None,
                vec![EntityFragment {
                    id: FragmentId::new(&entity_id, 0),
                    range: Range::Full,
                }],
            )
            .expect("entity"),
        );
        fragments.push(PreparedFragment {
            model: Arc::from("local/test"),
            entity_index: index as u32,
            fragment_ordinal: 0,
            embedding_fingerprint: "a".repeat(64),
            reusable_vector: None,
            reusable_same_identity: false,
        });
    }
    PreparedFile {
        file: FileRecord::new(
            file_id,
            SourcePath::new(format!("file-{ordinal}.txt")).expect("source path"),
            FileSnapshot {
                size_bytes: 0,
                modified_epoch_ms: None,
                content_hash: None,
            },
            FileIndexStatus::NotIndexed,
        )
        .expect("file record"),
        entities,
        fragments,
        graph: FileGraphResult::default(),
        reconcile: ReconcileStats::default(),
        prepared_payload_bytes: 0,
        embedding_max_chars: None,
    }
}

fn workspace(root: &Path) -> Workspace {
    Workspace::new(
        root,
        crate::domain::WorkspaceLayout::new(root.join(".zvec-grep")).expect("layout"),
        crate::domain::ScanRules::default(),
        Some(crate::workspace::CURRENT_INDEX_VERSION),
        Some(uuid::Uuid::new_v4().to_string()),
        1,
        1,
        crate::domain::IndexState::Enabled(Box::new(
            IndexDescriptor::new(
                EmbeddingModelInfo::new(
                    crate::domain::model::ModelInfo::new(
                        "local".to_owned(),
                        "test".to_owned(),
                        [
                            crate::domain::ContentKind::Text,
                            crate::domain::ContentKind::Code,
                            crate::domain::ContentKind::Image,
                        ],
                        32,
                    )
                    .expect("valid model metadata"),
                    2,
                    EmbeddingMetric::Cosine,
                    Some(64),
                    None,
                )
                .expect("valid embedding metadata"),
                std::collections::BTreeMap::new(),
                std::collections::BTreeMap::new(),
                crate::domain::FTS_CONFIG,
            )
            .expect("index descriptor"),
        )),
    )
    .expect("workspace")
}

fn with_scan_rules(
    workspace: &Workspace,
    update: &crate::api::index::options::ScanRulesUpdate,
) -> Workspace {
    Workspace::new(
        workspace.source_root(),
        workspace.layout().clone(),
        update.apply(workspace.scan()).expect("scan rules"),
        workspace.index_version(),
        workspace.storage_generation().map(str::to_owned),
        workspace.created_epoch_ms(),
        workspace.updated_epoch_ms(),
        workspace.index().clone(),
    )
    .expect("workspace")
}

#[tokio::test]
async fn replacement_errors_abort_without_file_retry_or_finalization() {
    // Zero-byte files are skipped by scanning; whitespace reaches the no-fragment commit.
    for (source, embedding_calls) in [("indexable text", 1), (" \n", 0)] {
        let directory = tempdir().expect("workspace");
        std::fs::write(directory.path().join("file.txt"), source).expect("source");
        let workspace = workspace(directory.path());
        let scanner = RecordingScanner::new();
        let storage = MemoryStorage::default();
        let file_id = storage
            .resolve_file_ids(&[PathBuf::from("file.txt")])
            .expect("file identity")[0];
        storage
            .fail_replacements_once
            .lock()
            .expect("failure injection")
            .insert(file_id);
        let model = Arc::new(ConcurrentModel::new());

        let error = index_workspace(&IndexingContext {
            workspace: &workspace,
            storage: &storage,
            commit_storage: None,
            scanner: &scanner,
            embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
            embedding_concurrency: None,
            on_progress: None,
            signal: None,
            changes: &[],
        })
        .await
        .expect_err("a storage failure must abort indexing");

        assert_eq!(error.code(), EngineError::STORAGE_FAILURE);
        assert!(error.to_string().contains("injected replacement failure"));
        assert_eq!(scanner.requests.lock().expect("scan requests").len(), 1);
        assert_eq!(
            model.prepare_calls.load(Ordering::Acquire),
            embedding_calls,
            "only a real embedding batch prepares the model"
        );
        assert_eq!(model.calls.load(Ordering::Acquire), embedding_calls);
        // These storage operations remain usable after the replacement fails,
        // so neither failed-file recovery nor finalization may hide the error.
        assert_eq!(storage.failed_markers.load(Ordering::Acquire), 0);
        assert_eq!(storage.finalized.load(Ordering::Acquire), 0);
        assert!(storage.list_files().expect("stored files").is_empty());
    }
}

#[tokio::test]
async fn embedding_errors_remain_file_failures_after_retry() {
    let directory = tempdir().expect("workspace");
    std::fs::write(directory.path().join("file.txt"), "indexable text").expect("source");
    let workspace = workspace(directory.path());
    let scanner = RecordingScanner::new();
    let storage = MemoryStorage::default();
    let mut model = ConcurrentModel::new();
    model.fail_embeddings = true;
    let model = Arc::new(model);

    let result = index_workspace(&IndexingContext {
        workspace: &workspace,
        storage: &storage,
        commit_storage: None,
        scanner: &scanner,
        embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
        embedding_concurrency: None,
        on_progress: None,
        signal: None,
        changes: &[],
    })
    .await
    .expect("embedding errors allow the index to finish");

    assert_eq!(result.files_failed, 1);
    assert_eq!(storage.failed_markers.load(Ordering::Acquire), 2);
    assert_eq!(storage.finalized.load(Ordering::Acquire), 1);
    let requests = scanner.requests.lock().expect("scan requests");
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests[1].scope_paths,
        vec![workspace.source_root().join("file.txt")]
    );
    let files = storage.list_files().expect("stored files");
    let FileIndexStatus::Failed { error } = files[0].index_status() else {
        panic!("embedding failure must remain attached to the file");
    };
    assert!(error.contains("injected embedding failure"));
    assert_eq!(model.prepare_calls.load(Ordering::Acquire), 1);
    assert_eq!(model.calls.load(Ordering::Acquire), 4);
}

#[tokio::test]
async fn preparation_failure_aborts_once_and_a_later_operation_can_retry() {
    let directory = tempdir().expect("workspace");
    std::fs::write(directory.path().join("file.txt"), "indexable text").expect("source");
    let workspace = workspace(directory.path());
    let scanner = RecordingScanner::new();
    let storage = MemoryStorage::default();
    let model = Arc::new(ConcurrentModel::new());
    model.prepare_failures.store(1, Ordering::Release);
    let context = IndexingContext {
        workspace: &workspace,
        storage: &storage,
        commit_storage: None,
        scanner: &scanner,
        embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
        embedding_concurrency: None,
        on_progress: None,
        signal: None,
        changes: &[],
    };

    let error = index_workspace(&context)
        .await
        .expect_err("shared preparation failure must abort indexing");
    assert_eq!(error.code(), EngineError::STORAGE_FAILURE);
    assert!(
        error
            .to_string()
            .contains("injected model preparation failure")
    );
    assert_eq!(model.prepare_calls.load(Ordering::Acquire), 1);
    assert_eq!(model.calls.load(Ordering::Acquire), 0);
    assert_eq!(scanner.requests.lock().expect("scan requests").len(), 1);
    assert_eq!(storage.failed_markers.load(Ordering::Acquire), 0);
    assert_eq!(storage.finalized.load(Ordering::Acquire), 0);

    let result = index_workspace(&context)
        .await
        .expect("a later indexing operation retries preparation");
    assert_eq!(result.files_failed, 0);
    assert_eq!(model.prepare_calls.load(Ordering::Acquire), 2);
    assert_eq!(model.calls.load(Ordering::Acquire), 1);
    assert_eq!(storage.finalized.load(Ordering::Acquire), 1);
}

#[tokio::test]
async fn shared_embedding_failure_aborts_without_file_or_pass_fallback() {
    let directory = tempdir().expect("workspace");
    std::fs::write(directory.path().join("file.txt"), "indexable text").expect("source");
    let workspace = workspace(directory.path());
    let scanner = RecordingScanner::new();
    let storage = MemoryStorage::default();
    let mut model = ConcurrentModel::new();
    model.fail_shared = true;
    let model = Arc::new(model);

    let error = index_workspace(&IndexingContext {
        workspace: &workspace,
        storage: &storage,
        commit_storage: None,
        scanner: &scanner,
        embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
        embedding_concurrency: None,
        on_progress: None,
        signal: None,
        changes: &[],
    })
    .await
    .expect_err("shared embedding failure must abort indexing");

    assert_eq!(error.code(), EngineError::STORAGE_FAILURE);
    assert!(
        error
            .to_string()
            .contains("injected shared embedding failure")
    );
    assert_eq!(model.prepare_calls.load(Ordering::Acquire), 1);
    assert_eq!(model.calls.load(Ordering::Acquire), 1);
    assert_eq!(scanner.requests.lock().expect("scan requests").len(), 1);
    assert_eq!(storage.failed_markers.load(Ordering::Acquire), 0);
    assert_eq!(storage.finalized.load(Ordering::Acquire), 0);
}

#[tokio::test]
async fn fail_fast_drains_other_index_batches_before_returning() {
    let directory = tempdir().expect("workspace");
    std::fs::write(directory.path().join("first.txt"), "first text").expect("first source");
    std::fs::write(directory.path().join("second.txt"), "second text").expect("second source");
    let workspace = workspace(directory.path());
    let scanner = RecordingScanner::new();
    let storage = MemoryStorage::default();
    let model = Arc::new(DrainingFailureModel::new());
    let context = IndexingContext {
        workspace: &workspace,
        storage: &storage,
        commit_storage: None,
        scanner: &scanner,
        embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
        embedding_concurrency: Some(2),
        on_progress: None,
        signal: None,
        changes: &[],
    };
    let operation = index_workspace(&context);
    tokio::pin!(operation);

    loop {
        let failure = model.failure_changed.notified();
        if model.failure_emitted.load(Ordering::Acquire) {
            break;
        }
        tokio::select! {
            result = operation.as_mut() => {
                panic!(
                    "indexing returned before the other embedding batch settled: result={result:?}, active={}",
                    model.active.load(Ordering::Acquire)
                );
            }
            () = failure => {}
        }
    }

    assert_eq!(model.calls.load(Ordering::Acquire), 2);
    assert_eq!(model.active.load(Ordering::Acquire), 1);
    assert!(operation.as_mut().now_or_never().is_none());

    model.release();
    let error = operation
        .await
        .expect_err("the original terminal failure must be returned");
    assert_eq!(error.code(), EngineError::STORAGE_FAILURE);
    assert_eq!(model.active.load(Ordering::Acquire), 0);
    assert_eq!(storage.finalized.load(Ordering::Acquire), 0);
}

#[tokio::test]
async fn snapshot_failure_drains_other_index_batches_before_returning() {
    let directory = tempdir().expect("workspace");
    for (name, text) in [
        ("first.txt", "first text"),
        ("second.txt", "second text"),
        ("third.txt", "unchanged text"),
    ] {
        std::fs::write(directory.path().join(name), text).expect("source");
    }
    let workspace = workspace(directory.path());
    let scanner = NativeScanner::default();
    let storage = MemoryStorage::default();
    let id = storage
        .resolve_file_ids(&[PathBuf::from("third.txt")])
        .expect("existing file ID")[0];
    storage.files.lock().expect("files").push(
        FileRecord::new(
            id,
            SourcePath::new("third.txt").expect("path"),
            FileSnapshot {
                size_bytes: 14,
                modified_epoch_ms: Some(1),
                content_hash: Some(crate::utils::sha256(b"unchanged text")),
            },
            FileIndexStatus::Indexed {
                indexed_epoch_ms: 1,
                entity_count: 0,
            },
        )
        .expect("existing file"),
    );
    storage.fail_snapshot_updates.store(true, Ordering::Release);
    let mut model = DrainingFailureModel::new();
    model.fail_first = false;
    let model = Arc::new(model);
    let context = IndexingContext {
        workspace: &workspace,
        storage: &storage,
        commit_storage: None,
        scanner: &scanner,
        embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
        embedding_concurrency: Some(2),
        on_progress: None,
        signal: None,
        changes: &[],
    };
    let operation = index_workspace(&context);
    tokio::pin!(operation);
    tokio::select! {
        result = operation.as_mut() => {
            panic!("indexing returned before the other embedding batch settled: {result:?}");
        }
        () = storage.snapshot_update_failed.notified() => {}
    }
    assert_eq!(model.calls.load(Ordering::Acquire), 2);
    assert_eq!(model.active.load(Ordering::Acquire), 1);
    assert!(operation.as_mut().now_or_never().is_none());

    model.release();
    let error = operation.await.expect_err("snapshot update failure");
    assert_eq!(error.code(), EngineError::STORAGE_FAILURE);
    assert!(error.message().contains("injected snapshot update failure"));
    assert_eq!(model.active.load(Ordering::Acquire), 0);
    assert_eq!(storage.finalized.load(Ordering::Acquire), 0);
}

#[tokio::test]
async fn fail_fast_drains_other_fragment_batches_before_returning() {
    let model = Arc::new(DrainingFailureModel::new());
    let scheduler = EmbeddingScheduler::new(
        resolve_embedding_policy(Some(2), model.concurrency_defaults())
            .expect("concurrency policy"),
    );
    let mut file = prepared_test_file(&["first fragment", "second fragment"], 0);
    // Distinct effective inputs: dedup must not merge them into one
    // batch, which this scheduler-drain test relies on.
    file.fragments[0].embedding_fingerprint = "a".repeat(64);
    file.fragments[1].embedding_fingerprint = "b".repeat(64);
    let operation = embed_file(&file, &model, &scheduler, None, None);
    tokio::pin!(operation);

    loop {
        let failure = model.failure_changed.notified();
        if model.failure_emitted.load(Ordering::Acquire) {
            break;
        }
        tokio::select! {
            result = operation.as_mut() => {
                let _ = result;
                panic!("file embedding returned before the other fragment batch settled");
            }
            () = failure => {}
        }
    }

    assert_eq!(model.calls.load(Ordering::Acquire), 2);
    assert_eq!(model.active.load(Ordering::Acquire), 1);
    assert!(operation.as_mut().now_or_never().is_none());

    model.release();
    let error = operation
        .await
        .expect_err("the original terminal failure must be returned");
    assert_eq!(error.code(), EngineError::STORAGE_FAILURE);
    assert_eq!(model.active.load(Ordering::Acquire), 0);
}

#[tokio::test]
async fn exhausted_transient_failure_aborts_after_one_bounded_retry_budget() {
    let directory = tempdir().expect("workspace");
    std::fs::write(directory.path().join("file.txt"), "indexable text").expect("source");
    let workspace = workspace(directory.path());
    let scanner = RecordingScanner::new();
    let storage = MemoryStorage::default();
    let model = Arc::new(ConcurrentModel::new());
    model
        .transient_failures
        .store(EMBEDDING_TRANSIENT_MAX_RETRIES + 1, Ordering::Release);

    index_workspace(&IndexingContext {
        workspace: &workspace,
        storage: &storage,
        commit_storage: None,
        scanner: &scanner,
        embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
        embedding_concurrency: None,
        on_progress: None,
        signal: None,
        changes: &[],
    })
    .await
    .expect_err("exhausted transient failures must abort indexing");

    assert_eq!(
        model.calls.load(Ordering::Acquire),
        EMBEDDING_TRANSIENT_MAX_RETRIES + 1
    );
    assert_eq!(scanner.requests.lock().expect("scan requests").len(), 1);
    assert_eq!(storage.failed_markers.load(Ordering::Acquire), 0);
    assert_eq!(storage.finalized.load(Ordering::Acquire), 0);
}

#[tokio::test]
async fn request_specific_failure_keeps_targeted_file_fallback() {
    let directory = tempdir().expect("workspace");
    std::fs::write(directory.path().join("good.txt"), "good content").expect("good source");
    std::fs::write(directory.path().join("bad.txt"), "bad content").expect("bad source");
    let workspace = workspace(directory.path());
    let scanner = RecordingScanner::new();
    let storage = MemoryStorage::default();
    let mut model = ConcurrentModel::new();
    {
        let mut metadata = serde_json::to_value(&model.info).expect("model metadata");
        metadata["model"]["maxBatchSize"] = serde_json::json!(32);
        model.info = serde_json::from_value(metadata).expect("valid model metadata");
    }
    model.rejected_text = Some("bad");
    let model = Arc::new(model);

    let result = index_workspace(&IndexingContext {
        workspace: &workspace,
        storage: &storage,
        commit_storage: None,
        scanner: &scanner,
        embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
        embedding_concurrency: None,
        on_progress: None,
        signal: None,
        changes: &[],
    })
    .await
    .expect("request-specific failures remain file failures");

    assert_eq!(result.files_failed, 1);
    assert_eq!(result.entities_created, 1);
    assert_eq!(model.prepare_calls.load(Ordering::Acquire), 1);
    assert_eq!(model.calls.load(Ordering::Acquire), 5);
    let files = storage.list_files().expect("stored files");
    assert_eq!(files.len(), 2);
    assert_eq!(
        files
            .iter()
            .filter(|file| file.index_status().is_indexed())
            .count(),
        1
    );
}

#[tokio::test]
async fn pre_cancelled_index_does_not_prepare_the_model() {
    let directory = tempdir().expect("workspace");
    std::fs::write(directory.path().join("file.txt"), "indexable text").expect("source");
    let workspace = workspace(directory.path());
    let scanner = RecordingScanner::new();
    let storage = MemoryStorage::default();
    let model = Arc::new(ConcurrentModel::new());
    let signal = CancellationToken::new();
    signal.cancel();

    let error = index_workspace(&IndexingContext {
        workspace: &workspace,
        storage: &storage,
        commit_storage: None,
        scanner: &scanner,
        embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
        embedding_concurrency: None,
        on_progress: None,
        signal: Some(signal),
        changes: &[],
    })
    .await
    .expect_err("pre-cancelled indexing must stop before preparation");

    assert_eq!(error.code(), EngineError::CANCELLED);
    assert_eq!(model.prepare_calls.load(Ordering::Acquire), 0);
    assert_eq!(model.calls.load(Ordering::Acquire), 0);
}

#[tokio::test]
async fn cancelled_source_preparation_preserves_previously_indexed_content() {
    let directory = tempdir().expect("workspace");
    let path = directory.path().join("file.txt");
    std::fs::write(&path, "original source").expect("source");
    let workspace = workspace(directory.path());
    let scanner = RecordingScanner::new();
    let storage = MemoryStorage::default();
    let model = Arc::new(ConcurrentModel::new());
    let context = IndexingContext {
        workspace: &workspace,
        storage: &storage,
        commit_storage: None,
        scanner: &scanner,
        embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
        embedding_concurrency: None,
        on_progress: None,
        signal: None,
        changes: &[],
    };
    index_workspace(&context).await.expect("initial index");
    let files = storage.list_files().expect("files");
    let entries = storage.entries.lock().expect("entries").clone();
    let model_calls = model.calls.load(Ordering::Acquire);
    std::fs::write(&path, "changed source with different size").expect("update");
    scanner.cancel_reads.store(true, Ordering::Release);

    let error = index_workspace(&context)
        .await
        .expect_err("read cancellation must stop indexing");

    assert_eq!(error.code(), EngineError::CANCELLED);
    assert_eq!(storage.list_files().expect("files"), files);
    assert_eq!(*storage.entries.lock().expect("entries"), entries);
    assert_eq!(storage.failed_markers.load(Ordering::Acquire), 0);
    assert_eq!(model.calls.load(Ordering::Acquire), model_calls);
}

#[tokio::test]
async fn unchanged_content_updates_snapshot_and_lightweight_status_skips_reads() {
    let directory = tempdir().expect("workspace");
    std::fs::write(directory.path().join("file.txt"), "unchanged source").expect("source");
    let workspace = workspace(directory.path());
    let scanner = RecordingScanner::new();
    let storage = MemoryStorage::default();
    let model = Arc::new(ConcurrentModel::new());
    let context = IndexingContext {
        workspace: &workspace,
        storage: &storage,
        commit_storage: None,
        scanner: &scanner,
        embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
        embedding_concurrency: None,
        on_progress: None,
        signal: None,
        changes: &[],
    };
    index_workspace(&context).await.expect("initial index");
    let original = storage.list_files().expect("files")[0].clone();
    let mut outdated = original.clone();
    outdated
        .set_snapshot(FileSnapshot {
            modified_epoch_ms: Some(1),
            ..original.snapshot().clone()
        })
        .expect("old snapshot");
    storage.update_file_snapshot(&outdated).expect("old mtime");
    let reads = scanner.reads.load(Ordering::Acquire);
    let model_calls = model.calls.load(Ordering::Acquire);

    let light = get_workspace_index_status(&workspace, &storage, &scanner, None, false)
        .await
        .expect("lightweight status");
    assert_eq!(light.files_modified, 1);
    assert_eq!(scanner.reads.load(Ordering::Acquire), reads);
    let detailed = get_workspace_index_status(&workspace, &storage, &scanner, None, true)
        .await
        .expect("detailed status");
    assert_eq!(detailed.files_modified, 0);
    assert_eq!(scanner.reads.load(Ordering::Acquire), reads + 1);

    let result = index_workspace(&context).await.expect("refresh snapshot");
    assert_eq!(result.files_unchanged, 1);
    assert_eq!(storage.list_files().expect("files"), [original]);
    assert_eq!(model.calls.load(Ordering::Acquire), model_calls);
    let reads = scanner.reads.load(Ordering::Acquire);
    index_workspace(&context).await.expect("unchanged index");
    assert_eq!(scanner.reads.load(Ordering::Acquire), reads);
}

#[tokio::test]
async fn unsupported_model_schemas_fail_before_embedding_or_storage_writes() {
    use std::collections::BTreeMap;
    let directory = tempdir().expect("workspace");
    std::fs::write(directory.path().join("note.txt"), "text").expect("source");
    let first = Arc::new(ConcurrentModel::new());
    let mut second = ConcurrentModel::new();
    {
        let mut metadata = serde_json::to_value(&second.info).expect("model metadata");
        metadata["model"]["name"] = serde_json::json!("image");
        second.info = serde_json::from_value(metadata).expect("valid model metadata");
    }
    {
        let mut metadata = serde_json::to_value(&second.info).expect("model metadata");
        metadata["maxImageBytes"] = serde_json::json!(1024);
        second.info = serde_json::from_value(metadata).expect("valid model metadata");
    }
    let second = Arc::new(second);
    let storage = MemoryStorage::default();
    let scanner = NativeScanner::default();
    for multiple in [true, false] {
        let mut workspace = workspace(directory.path());
        workspace = {
            let index = crate::domain::IndexState::Enabled(Box::new(
                IndexDescriptor::new(
                    first.info.clone(),
                    BTreeMap::from([(ContentKind::Image, second.info.clone())]),
                    std::collections::BTreeMap::new(),
                    crate::domain::FTS_CONFIG,
                )
                .expect("index descriptor"),
            ));
            crate::domain::Workspace::new(
                workspace.source_root(),
                workspace.layout().clone(),
                workspace.scan().clone(),
                if matches!(index, crate::domain::IndexState::Enabled(_)) {
                    workspace
                        .index_version()
                        .or(Some(crate::workspace::CURRENT_INDEX_VERSION))
                } else {
                    None
                },
                if matches!(index, crate::domain::IndexState::Enabled(_)) {
                    workspace.storage_generation().map(str::to_owned)
                } else {
                    None
                },
                workspace.created_epoch_ms(),
                workspace.updated_epoch_ms(),
                index,
            )
            .expect("workspace")
        };
        let models: Arc<[Arc<dyn IndexEmbeddingRuntime>]> = if multiple {
            Arc::from([
                Arc::clone(&first) as Arc<dyn IndexEmbeddingRuntime>,
                Arc::clone(&second) as Arc<dyn IndexEmbeddingRuntime>,
            ])
        } else {
            Arc::from([Arc::clone(&second) as Arc<dyn IndexEmbeddingRuntime>])
        };
        let context = IndexingContext {
            workspace: &workspace,
            storage: &storage,
            commit_storage: None,
            scanner: &scanner,
            embedding_models: Arc::clone(&models),
            embedding_concurrency: None,
            on_progress: None,
            signal: None,
            changes: &[],
        };
        index_workspace(&context)
            .await
            .expect_err("unsupported model schema");
        assert_eq!(first.calls.load(Ordering::Acquire), 0);
        assert_eq!(second.calls.load(Ordering::Acquire), 0);
        assert!(storage.entries.lock().expect("entries").is_empty());
        assert!(storage.list_files().expect("files").is_empty());
    }
}

#[tokio::test]
async fn unchanged_files_skip_allocation_and_updates_reuse_record_ids() {
    let directory = tempdir().expect("temporary directory");
    let path = directory.path().join("file.txt");
    std::fs::write(&path, "alpha").expect("source");
    let workspace = workspace(directory.path());
    let scanner = UnknownModifiedScanner(NativeScanner::default());
    let storage = MemoryStorage::default();
    let status = get_workspace_index_status(&workspace, &storage, &scanner, None, true)
        .await
        .expect("status");
    assert_eq!(status.files_added, 1);
    assert!(storage.identities.lock().expect("catalog").is_empty());
    let model = Arc::new(ConcurrentModel::new());
    let context = IndexingContext {
        workspace: &workspace,
        storage: &storage,
        commit_storage: None,
        scanner: &scanner,
        embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
        embedding_concurrency: None,
        on_progress: None,
        signal: None,
        changes: &[],
    };
    index_workspace(&context).await.expect("initial index");
    assert_eq!(model.prepare_calls.load(Ordering::Acquire), 1);
    let id = storage.list_files().expect("files")[0].id();
    assert_eq!(storage.resolved_paths.lock().expect("calls").len(), 1);
    index_workspace(&context).await.expect("unchanged index");
    assert_eq!(
        model.prepare_calls.load(Ordering::Acquire),
        1,
        "an unchanged operation must not prepare the model"
    );
    assert_eq!(storage.resolved_paths.lock().expect("calls").len(), 1);

    assert_eq!(
        storage
            .identities
            .lock()
            .expect("catalog")
            .get(Path::new("file.txt")),
        Some(&id)
    );
    std::fs::write(&path, "changed content").expect("update");
    std::fs::write(directory.path().join("new.txt"), "new source").expect("new source");
    let status = get_workspace_index_status(&workspace, &storage, &scanner, None, true)
        .await
        .expect("updated status");
    assert_eq!(status.files_added, 1);
    assert_eq!(status.files_modified, 1);
    assert_eq!(status.files_deleted, 0);
    assert_eq!(storage.identities.lock().expect("catalog").len(), 1);
    let result = index_workspace(&context).await.expect("incremental index");
    assert_eq!(result.files_added, 1);
    assert_eq!(result.files_modified, 1);
    let files = storage.list_files().expect("files");
    assert_eq!(
        files
            .iter()
            .find(|file| file.relative_path().as_path() == Path::new("file.txt"))
            .expect("original file")
            .id(),
        id
    );
    assert_ne!(files[0].id(), files[1].id());
    assert_eq!(
        *storage.resolved_paths.lock().expect("calls"),
        [
            vec![PathBuf::from("file.txt")],
            vec![PathBuf::from("new.txt")],
        ]
    );
}

#[test]
fn bulk_commit_flushes_before_adding_a_file_that_would_cross_the_row_budget() {
    assert_eq!(bulk_commit_native_row_count(0, 0, Path::new("a/b.rs")), 2);
    assert_eq!(
        bulk_commit_native_row_count(10, 20, Path::new("root.rs")),
        31
    );
    let mut budget = Budget::default();
    assert!(!budget.commit_needs_flush_before(20_065, 0));
    budget.admit_commit(1_000, 0);
    assert!(!budget.commit_needs_flush_before(24, 0));
    assert!(budget.commit_needs_flush_before(25, 0));

    let mut full = Budget::default();
    for _ in 0..budget::QUEUED_COMMIT_FILES {
        full.admit_commit(1, 0);
    }
    assert!(full.commit_needs_flush_before(1, 0));
}

#[test]
fn queued_commit_bytes_flush_before_the_queue_grows_past_one_window() {
    let mut budget = Budget::default();
    budget.admit_commit(1, budget::QUEUED_COMMIT_BYTES);
    assert!(
        budget.commit_needs_flush_before(1, 1),
        "a queue already at the byte ceiling must flush before accepting more"
    );
}

#[test]
fn pipeline_window_drains_before_adding_another_candidate_past_budget() {
    let mut budget = Budget::default();
    assert!(!budget.window_needs_drain(SOURCE_FILE_BYTES));
    budget.admit_candidate(SOURCE_FILE_BYTES - 10);
    assert!(!budget.window_needs_drain(10));
    assert!(budget.window_needs_drain(11));

    assert!(budget.source_file_exceeds(SOURCE_FILE_BYTES + 1));
    assert!(!budget.source_file_exceeds(SOURCE_FILE_BYTES));
    assert!(!budget.prepared_file_exceeds(PREPARED_FILE_BYTES));
    assert!(budget.prepared_file_exceeds(PREPARED_FILE_BYTES + 1));
}

#[cfg(unix)]
#[tokio::test]
async fn classification_keeps_distinct_non_unicode_paths_and_existing_ids() {
    use std::os::unix::ffi::OsStrExt;
    let directory = tempdir().expect("temporary directory");
    let paths = [b"source-\xff.txt".as_slice(), b"source-\xfe.txt".as_slice()]
        .map(|bytes| PathBuf::from(std::ffi::OsStr::from_bytes(bytes)));
    assert_eq!(paths[0].to_string_lossy(), paths[1].to_string_lossy());
    let workspace = workspace(directory.path());
    let discovered = paths
        .iter()
        .map(|path| DiscoveredFile {
            root: workspace.source_root().to_path_buf(),
            relative_path: path.clone(),
            size_bytes: 4,
            modified_epoch_ms: None,
            source_fingerprint: String::new(),
        })
        .collect::<Vec<_>>();
    let control = TaskControl::default();
    let (first, _) = classify_files(&workspace, discovered.clone(), &[], &control)
        .await
        .expect("classify");
    assert!(first.iter().all(|scan| scan.id.is_none()));
    assert_ne!(first[0].relative_path, first[1].relative_path);
    assert!(first[0].to_record().is_err());
    let initial = compute_diff(first, &[]);
    assert_eq!(initial.added, 2);
    assert!(initial.deleted.is_empty());
    let stored = initial
        .candidates
        .into_iter()
        .enumerate()
        .map(|(index, candidate)| {
            let mut scan = candidate.scanned;
            scan.id = Some(FileId::new(u32::try_from(index + 1).expect("fixture ID")));
            scan.to_record().expect("registered source")
        })
        .collect::<Vec<_>>();
    let (second, _) = classify_files(&workspace, discovered, &stored, &control)
        .await
        .expect("reclassify");
    for (scan, stored) in second.iter().zip(&stored) {
        assert_eq!(scan.id, Some(stored.id()));
        assert_eq!(&scan.relative_path, stored.relative_path());
    }
    let diff = compute_diff(second, &stored);
    assert_eq!(diff.pending, 2);
    assert_eq!(diff.added, 0);
    assert!(diff.deleted.is_empty());
}

#[test]
fn preflight_plan_resolves_only_candidate_ids() {
    let storage = MemoryStorage::default();
    let relative = PathBuf::from("new.txt");
    let scanned = super::super::scan::ScannedFile {
        id: None,
        relative_path: crate::domain::SourcePath::new("new.txt").expect("source path"),
        formats: None,
        discovered: DiscoveredFile {
            root: PathBuf::from("/"),
            relative_path: relative.clone(),
            size_bytes: 1,
            modified_epoch_ms: Some(1),
            source_fingerprint: String::new(),
        },
        detection_error: None,
    };
    let mut diff = DiffPlan::default();
    diff.added = 1;
    diff.candidates.push(IndexCandidate {
        kind: super::super::planning::CandidateKind::Added,
        scanned,
        existing: None,
    });
    let mut planned = PlannedPass {
        diff,
        skipped: Vec::new(),
        skipped_counts: std::collections::BTreeMap::new(),
        scanned_len: 1,
        scan_elapsed: std::time::Duration::ZERO,
        diff_elapsed: std::time::Duration::ZERO,
        published_state_current: true,
        fresh_build: false,
        tree_digest: None,
    };

    planned
        .resolve_candidate_ids(&storage)
        .expect("resolve preflight candidate IDs");
    let id = planned.diff.candidates[0]
        .scanned
        .id
        .expect("candidate ID resolved");
    assert_eq!(
        crate::utils::lock_mutex(&storage.resolved_paths).clone(),
        vec![vec![relative]]
    );
    assert_eq!(
        crate::utils::lock_mutex(&storage.identities).get(&PathBuf::from("new.txt")),
        Some(&id)
    );
}

#[tokio::test]
async fn unknown_mtime_uses_content_hash_and_reports_indexed_snapshot_bytes() {
    let directory = tempdir().expect("temporary directory");
    let path = directory.path().join("file.txt");
    std::fs::write(&path, "alpha").expect("source");
    let workspace = workspace(directory.path());
    let scanner = UnknownModifiedScanner(NativeScanner::default());
    let storage = MemoryStorage::default();
    let model = Arc::new(ConcurrentModel::new());
    let context = IndexingContext {
        workspace: &workspace,
        storage: &storage,
        commit_storage: None,
        scanner: &scanner,
        embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
        embedding_concurrency: None,
        on_progress: None,
        signal: None,
        changes: &[],
    };
    index_workspace(&context).await.expect("initial index");
    let calls = model.calls.load(Ordering::Acquire);
    let unchanged = index_workspace(&context).await.expect("same bytes");
    assert_eq!(unchanged.files_unchanged, 1);
    assert_eq!(model.calls.load(Ordering::Acquire), calls);

    std::fs::write(&path, "bravo").expect("same size, different bytes");
    let status = get_workspace_index_status(&workspace, &storage, &scanner, None, true)
        .await
        .expect("status");
    assert_eq!(status.files_modified, 1);
    assert_eq!(status.indexed_size_bytes, 5);
    let changed = index_workspace(&context).await.expect("changed bytes");
    assert_eq!(changed.files_modified, 1);
    assert!(model.calls.load(Ordering::Acquire) > calls);
    let files = storage.list_files().expect("stored files");
    assert_eq!(files[0].snapshot().modified_epoch_ms, None);
    assert_eq!(files[0].snapshot().size_bytes, 5);
    assert_eq!(files[0].snapshot().content_hash, Some(sha256(b"bravo")));
    assert!(files[0].index_status().is_indexed());

    storage
        .mark_file_failed(&files[0], "test failure")
        .expect("failed state");
    let status = get_workspace_index_status(&workspace, &storage, &scanner, None, true)
        .await
        .expect("failed status");
    assert_eq!(status.files_failed, 1);
    assert_eq!(status.indexed_size_bytes, 0);
    assert_eq!(status.entities_indexed, 0);
}

#[tokio::test]
async fn fresh_build_bulk_commits_multiple_files_together() {
    let directory = tempdir().expect("temporary directory");
    for name in ["a.txt", "b.txt"] {
        std::fs::write(directory.path().join(name), format!("source {name}"))
            .expect("fixture file");
    }
    let workspace = workspace(directory.path());
    let scanner = NativeScanner::default();
    let storage = Arc::new(MemoryStorage {
        bulk_ingestion: AtomicBool::new(true),
        ..MemoryStorage::default()
    });
    let model = Arc::new(ConcurrentModel::new());
    let owned_storage = Arc::clone(&storage);
    let commit_storage: Arc<dyn IndexStorage> = owned_storage;
    let context = IndexingContext {
        workspace: &workspace,
        storage: storage.as_ref(),
        commit_storage: Some(commit_storage),
        scanner: &scanner,
        embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
        embedding_concurrency: Some(2),
        on_progress: None,
        signal: None,
        changes: &[],
    };

    let result = index_workspace(&context).await.expect("fresh build");

    assert_eq!(result.files_added, 2);
    assert_eq!(storage.list_files().expect("files").len(), 2);
    // Batch membership is the contract; intra-batch order follows
    // embedding completion order, which is intentionally concurrent.
    let mut batches = storage.bulk_batches.lock().expect("bulk batches").clone();
    for batch in &mut batches {
        batch.sort_by_key(|file_id| file_id.get());
    }
    assert_eq!(batches, [vec![FileId::new(0), FileId::new(1)]]);
}

#[tokio::test]
async fn indexes_incrementally_reuses_unchanged_files_and_honors_concurrency() {
    let directory = tempdir().expect("temporary directory");
    for index in 0..4 {
        std::fs::write(
            directory.path().join(format!("file-{index}.txt")),
            format!("content {index}"),
        )
        .expect("fixture file");
    }
    let workspace = workspace(directory.path());
    let scanner = NativeScanner::default();
    let storage = Arc::new(MemoryStorage::default());
    let model = Arc::new(ConcurrentModel::new());
    let progress = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&progress);
    let captured_storage = Arc::clone(&storage);
    let reporter = IndexProgressReporter::new(move |value| {
        crate::utils::lock_mutex(&captured)
            .push((value, captured_storage.finalized.load(Ordering::Acquire)));
    });
    let context = IndexingContext {
        workspace: &workspace,
        storage: storage.as_ref(),
        commit_storage: None,
        scanner: &scanner,
        embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
        embedding_concurrency: Some(2),
        on_progress: Some(reporter),
        signal: None,
        changes: &[],
    };

    let first = index_workspace(&context).await.expect("initial index");
    assert_eq!(first.files_added, 4);
    assert_eq!(first.entities_created, 4);
    assert_eq!(storage.list_files().expect("stored files").len(), 4);
    assert_eq!(model.maximum_active.load(Ordering::Acquire), 2);
    assert_eq!(
        crate::utils::lock_mutex(&progress)
            .iter()
            .filter(|(item, _)| matches!(
                item.phase,
                IndexProgressPhase::Finalizing | IndexProgressPhase::Done
            ))
            .map(|(item, finalized)| (item.phase, *finalized))
            .collect::<Vec<_>>(),
        [
            (IndexProgressPhase::Finalizing, 0),
            (IndexProgressPhase::Done, 1)
        ]
    );

    let calls = model.calls.load(Ordering::Acquire);
    let prepare_calls = model.prepare_calls.load(Ordering::Acquire);
    let second = index_workspace(&context).await.expect("unchanged index");
    assert_eq!(second.files_unchanged, 4);
    assert_eq!(second.entities_created, 0);
    assert_eq!(model.calls.load(Ordering::Acquire), calls);
    assert_eq!(model.prepare_calls.load(Ordering::Acquire), prepare_calls);

    std::fs::write(directory.path().join("file-0.txt"), "changed and longer")
        .expect("modified file");
    let third = index_workspace(&context).await.expect("modified index");
    assert_eq!(third.files_modified, 1);
    assert_eq!(third.files_unchanged, 3);

    std::fs::remove_file(directory.path().join("file-3.txt")).expect("deleted file");
    let fourth = index_workspace(&context).await.expect("deleted index");
    assert_eq!(fourth.files_deleted, 1);
    assert_eq!(storage.list_files().expect("stored files").len(), 3);
    assert_eq!(storage.finalized.load(Ordering::Acquire), 4);
}

#[tokio::test]
async fn changed_paths_limit_diff_and_storage_mutation_scope() {
    let directory = tempdir().expect("temporary directory");
    let root = directory.path().canonicalize().expect("source root");
    let first_path = root.join("first.txt");
    let second_path = root.join("second.txt");
    std::fs::write(&first_path, "first").expect("first fixture");
    std::fs::write(&second_path, "second").expect("second fixture");
    let workspace = workspace(directory.path());
    let scanner = RecordingScanner::new();
    let storage = MemoryStorage::default();
    let model = Arc::new(ConcurrentModel::new());
    index_workspace(&IndexingContext {
        workspace: &workspace,
        storage: &storage,
        commit_storage: None,
        scanner: &scanner,
        embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
        embedding_concurrency: Some(2),
        on_progress: None,
        signal: None,
        changes: &[],
    })
    .await
    .expect("initial index");

    std::fs::write(&first_path, "first changed").expect("first modified");
    std::fs::write(&second_path, "second changed").expect("second modified");
    let changes = [WorkspaceChange::Upsert(first_path.clone())];
    let result = index_workspace(&IndexingContext {
        workspace: &workspace,
        storage: &storage,
        commit_storage: None,
        scanner: &scanner,
        embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
        embedding_concurrency: Some(2),
        on_progress: None,
        signal: None,
        changes: &changes,
    })
    .await
    .expect("narrow index");

    let requests = crate::utils::lock_mutex(&scanner.requests);
    assert!(requests[0].scope_paths.is_empty());
    assert_eq!(
        requests[1].scope_paths.as_slice(),
        std::slice::from_ref(&first_path)
    );
    assert_eq!(result.files_scanned, 1);
    assert_eq!(result.files_modified, 1);
    let stored = storage.list_files().expect("stored files");
    let untouched = stored
        .iter()
        .find(|file| file.relative_path().as_path() == Path::new("second.txt"))
        .expect("second stored file");
    let changed_hash = sha256(b"second changed");
    assert_ne!(untouched.snapshot().content_hash, Some(changed_hash));
}

#[tokio::test]
async fn scoped_index_repairs_unfinished_files_and_completes_deletions() {
    let directory = tempdir().expect("temporary directory");
    let root = directory.path().canonicalize().expect("source root");
    for name in [
        "requested",
        "repair",
        "missing",
        "excluded",
        "deleting",
        "failed",
    ] {
        std::fs::write(root.join(format!("{name}.txt")), name).expect("fixture file");
    }
    let mut workspace = workspace(&root);
    let scanner = RecordingScanner::new();
    let storage = MemoryStorage::default();
    let model = Arc::new(ConcurrentModel::new());
    index_workspace(&IndexingContext {
        workspace: &workspace,
        storage: &storage,
        commit_storage: None,
        scanner: &scanner,
        embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
        embedding_concurrency: None,
        on_progress: None,
        signal: None,
        changes: &[],
    })
    .await
    .expect("initial index");

    let repair_id = {
        let mut files = storage.files.lock().expect("stored files");
        for file in files.iter_mut() {
            let status = match file
                .relative_path()
                .file_stem()
                .and_then(|name| name.to_str())
            {
                Some("repair" | "missing" | "excluded") => FileIndexStatus::NotIndexed,
                Some("deleting") => FileIndexStatus::Deleting,
                Some("failed") => FileIndexStatus::Failed {
                    error: "previous failure".to_owned(),
                },
                _ => file.index_status().clone(),
            };
            file.set_index_status(status).expect("file status");
        }
        files
            .iter()
            .find(|file| file.relative_path().as_path() == Path::new("repair.txt"))
            .expect("repair file")
            .id()
    };
    std::fs::remove_file(root.join("missing.txt")).expect("remove source");
    std::fs::write(root.join("requested.txt"), "requested changed").expect("change source");
    let mut globs = workspace.scan().globs().to_vec();
    globs.push("!excluded.txt".into());
    workspace = with_scan_rules(
        &workspace,
        &crate::api::index::options::ScanRulesUpdate {
            globs: Some(globs),
            ..Default::default()
        },
    );
    let changes = [WorkspaceChange::Upsert(PathBuf::from("requested.txt"))];
    let result = index_workspace(&IndexingContext {
        workspace: &workspace,
        storage: &storage,
        commit_storage: None,
        scanner: &scanner,
        embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
        embedding_concurrency: None,
        on_progress: None,
        signal: None,
        changes: &changes,
    })
    .await
    .expect("repair during scoped update");
    assert_eq!(result.files_deleted, 3);
    assert_eq!(result.files_pending, 1);
    assert_eq!(result.files_failed, 0);
    assert_eq!(result.files_modified, 1);
    let files = storage.list_files().expect("stored files");
    assert_eq!(files.len(), 3);
    let repaired = files
        .iter()
        .find(|file| file.id() == repair_id)
        .expect("identity retained");
    assert!(repaired.index_status().is_indexed());
    assert!(
        files
            .iter()
            .any(|file| matches!(file.index_status(), FileIndexStatus::Failed { .. }))
    );
    assert!(
        root.join("deleting.txt").exists(),
        "delete intent must win over source existence"
    );
    let requests = scanner.requests.lock().expect("scan requests");
    assert_eq!(requests.len(), 2);
    let scope = &requests[1].scope_paths;
    assert!(scope.contains(&root.join("repair.txt")));
    assert!(!scope.contains(&root.join("failed.txt")));
}

#[test]
fn changed_paths_share_the_workspace_base_and_reject_outside_paths() {
    let directory = tempdir().expect("temporary directory");
    let root = directory.path().join("workspace");
    let absolute = root.join("nested/source.rs");
    let scope = ChangeScope::from_changes(
        &root,
        &[
            WorkspaceChange::Upsert(PathBuf::from("nested/source.rs")),
            WorkspaceChange::Upsert(absolute.clone()),
        ],
    )
    .expect("workspace-relative change scope");
    assert_eq!(scope.scan_paths(), std::slice::from_ref(&absolute));
    assert!(scope.contains(&absolute));
    assert!(!scope.contains(&root.join("source.rs")));

    for path in [
        PathBuf::from("../outside.rs"),
        directory.path().join("outside.rs"),
        root.join("../outside.rs"),
    ] {
        assert!(ChangeScope::from_changes(&root, &[WorkspaceChange::Upsert(path)]).is_err());
    }
}

#[tokio::test]
async fn indexes_catalog_sources_and_shebang_scripts_only() {
    let directory = tempdir().expect("temporary directory");
    std::fs::write(directory.path().join("readable"), "ordinary text 中文 😀").expect("text");
    std::fs::write(directory.path().join("known.txt"), "ordinary text 中文 😀")
        .expect("catalog text");
    std::fs::write(directory.path().join("script"), "#!/bin/sh\necho hello\n")
        .expect("shebang script");
    let mut utf16 = vec![0xff, 0xfe];
    utf16.extend("UTF-16 文本 😀".encode_utf16().flat_map(u16::to_le_bytes));
    std::fs::write(directory.path().join("encoded"), utf16).expect("UTF-16");
    std::fs::write(
        directory.path().join("database"),
        b"SQLite format 3\0payload",
    )
    .expect("database");
    std::fs::write(directory.path().join("unrecognized"), [0, 1, 2, 3]).expect("binary");
    std::fs::write(
        directory.path().join("document.pdf"),
        b"%PDF-1.7\nASCII-only syntax",
    )
    .expect("PDF");
    let workspace = workspace(directory.path());
    let scanner = NativeScanner::default();
    let storage = MemoryStorage::default();
    let model = Arc::new(ConcurrentModel::new());
    let result = index_workspace(&IndexingContext {
        workspace: &workspace,
        storage: &storage,
        commit_storage: None,
        scanner: &scanner,
        embedding_models: Arc::from([Arc::clone(&model) as Arc<dyn IndexEmbeddingRuntime>]),
        embedding_concurrency: Some(1),
        on_progress: None,
        signal: None,
        changes: &[],
    })
    .await
    .expect("index supported sources");
    assert_eq!(result.files_added, 2);
    let files = storage.list_files().expect("files");
    assert_eq!(files.len(), 2);
    assert!(files.iter().all(|file| file.index_status().is_indexed()));
    assert_eq!(storage.identities.lock().expect("catalog").len(), 2);
    assert_eq!(result.skipped.len(), 5);
}

#[tokio::test]
async fn classification_errors_stay_with_files_and_missing_timestamps_are_not_cached() {
    let directory = tempdir().expect("temporary directory");
    let path = directory.path().join("fixture");
    std::fs::write(&path, "#!/bin/sh\necho hello\n").expect("fixture");
    let workspace = workspace(directory.path());
    let discovered = DiscoveredFile {
        root: workspace.source_root().to_path_buf(),
        relative_path: PathBuf::from("fixture"),
        size_bytes: 21,
        modified_epoch_ms: None,
        source_fingerprint: "metadata-v1:21:unknown".to_owned(),
    };
    let control = TaskControl::default();
    let (first, _) = classify_files(&workspace, vec![discovered.clone()], &[], &control)
        .await
        .expect("classify");
    let mut scan = first.into_iter().next().expect("scanned file");
    scan.id = Some(FileId::new(1));
    let mut stored = scan.to_record().expect("registered source");
    stored
        .set_snapshot(FileSnapshot {
            content_hash: Some(crate::utils::sha256(b"previous hash")),
            ..stored.snapshot().clone()
        })
        .expect("file snapshot");
    stored
        .set_index_status(FileIndexStatus::Indexed {
            indexed_epoch_ms: 1,
            entity_count: 1,
        })
        .expect("file status");
    let (second, _) = classify_files(
        &workspace,
        vec![discovered.clone()],
        &[stored.clone()],
        &control,
    )
    .await
    .expect("reclassify");
    assert_eq!(
        second[0].formats.as_deref(),
        Some([FileFormat::Shell].as_slice())
    );
    assert_eq!(compute_diff(second, &[stored]).modified, 1);
    std::fs::remove_file(path).expect("remove source during scan");
    let (missing, _) = classify_files(&workspace, vec![discovered], &[], &control)
        .await
        .expect("per-file failure");
    assert_eq!(missing.len(), 1);
    assert_eq!(
        missing[0].detection_error.as_ref().expect("error").code(),
        EngineError::NOT_FOUND
    );
    control.cancellation.cancel();
    assert!(
        classify_files(&workspace, Vec::new(), &[], &control)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn unchanged_files_skip_detection_but_pending_files_are_reclassified() {
    let directory = tempdir().expect("temporary directory");
    let workspace = workspace(directory.path());
    let discovered = DiscoveredFile {
        root: workspace.source_root().to_path_buf(),
        relative_path: PathBuf::from("no-extension"),
        size_bytes: 4,
        modified_epoch_ms: Some(1),
        source_fingerprint: String::new(),
    };
    let mut stored = FileRecord::new(
        FileId::new(1),
        SourcePath::new("no-extension").expect("path"),
        FileSnapshot {
            size_bytes: 4,
            modified_epoch_ms: Some(1),
            content_hash: Some(crate::utils::sha256(b"existing hash")),
        },
        FileIndexStatus::Indexed {
            indexed_epoch_ms: 1,
            entity_count: 1,
        },
    )
    .expect("file record");
    let control = TaskControl::default();
    // No source exists: a format probe would fail. Discovery and the saved
    // snapshot are sufficient to retain a successful unchanged index.
    let (scanned, skipped) = classify_files(
        &workspace,
        vec![discovered.clone()],
        std::slice::from_ref(&stored),
        &control,
    )
    .await
    .expect("unchanged classification");
    assert!(skipped.is_empty());
    assert!(scanned[0].detection_error.is_none());
    assert_eq!(
        compute_diff(scanned, std::slice::from_ref(&stored)).unchanged,
        1
    );

    for status in [
        FileIndexStatus::NotIndexed,
        FileIndexStatus::Failed {
            error: "previous failure".to_owned(),
        },
    ] {
        stored.set_index_status(status).expect("file status");
        let (pending, _) = classify_files(
            &workspace,
            vec![discovered.clone()],
            std::slice::from_ref(&stored),
            &control,
        )
        .await
        .expect("pending classification");
        assert_eq!(
            pending[0]
                .detection_error
                .as_ref()
                .expect("source must be read")
                .code(),
            EngineError::NOT_FOUND
        );
        assert_eq!(
            compute_diff(pending, std::slice::from_ref(&stored)).pending,
            1
        );
    }
}

#[tokio::test]
async fn tighter_size_limits_recheck_unchanged_files() {
    let directory = tempdir().expect("temporary directory");
    std::fs::write(directory.path().join("large.rs"), "fn main() {}\n")
        .expect("source for format validation");
    let mut workspace = workspace(directory.path());
    workspace = with_scan_rules(
        &workspace,
        &crate::api::index::options::ScanRulesUpdate {
            max_file_size_bytes: Some(Some(3 * MIN_DEFAULT_FILE_SIZE_BYTES)),
            ..Default::default()
        },
    );
    let discovered = DiscoveredFile {
        root: workspace.source_root().to_path_buf(),
        relative_path: PathBuf::from("large.rs"),
        size_bytes: 2 * MIN_DEFAULT_FILE_SIZE_BYTES,
        modified_epoch_ms: Some(1),
        source_fingerprint: String::new(),
    };
    let stored = FileRecord::new(
        FileId::new(1),
        SourcePath::new("large.rs").expect("path"),
        FileSnapshot {
            size_bytes: discovered.size_bytes,
            modified_epoch_ms: discovered.modified_epoch_ms,
            content_hash: Some(crate::utils::sha256(b"existing hash")),
        },
        FileIndexStatus::Indexed {
            indexed_epoch_ms: 1,
            entity_count: 1,
        },
    )
    .expect("file record");
    let control = TaskControl::default();
    let (scanned, _) = classify_files(
        &workspace,
        vec![discovered.clone()],
        std::slice::from_ref(&stored),
        &control,
    )
    .await
    .expect("explicit limit");
    assert_eq!(
        compute_diff(scanned, std::slice::from_ref(&stored)).unchanged,
        1
    );

    for maximum in [None, Some(0)] {
        workspace = with_scan_rules(
            &workspace,
            &crate::api::index::options::ScanRulesUpdate {
                max_file_size_bytes: Some(maximum),
                ..Default::default()
            },
        );
        let (scanned, skipped) = classify_files(
            &workspace,
            vec![discovered.clone()],
            std::slice::from_ref(&stored),
            &control,
        )
        .await
        .expect("tighter size limit");
        assert!(scanned.is_empty());
        assert_eq!(skipped[0].reason, SkippedFileReason::TooLarge);
        assert_eq!(
            skipped[0].limit_bytes,
            Some(maximum.unwrap_or(MIN_DEFAULT_FILE_SIZE_BYTES))
        );
        assert_eq!(
            compute_diff(scanned, std::slice::from_ref(&stored)).deleted,
            std::slice::from_ref(&stored)
        );
    }
}

#[tokio::test]
async fn large_unchanged_extensionless_text_is_skipped_after_classification() {
    let directory = tempdir().expect("temporary directory");
    let workspace = workspace(directory.path());
    let size = MIN_DEFAULT_FILE_SIZE_BYTES + 1;
    std::fs::write(
        directory.path().join("notes"),
        vec![b'x'; usize::try_from(size).expect("test size")],
    )
    .expect("extensionless text");
    let discovered = DiscoveredFile {
        root: workspace.source_root().to_path_buf(),
        relative_path: PathBuf::from("notes"),
        size_bytes: size,
        modified_epoch_ms: Some(1),
        source_fingerprint: String::new(),
    };
    let stored = FileRecord::new(
        FileId::new(1),
        SourcePath::new("notes").expect("path"),
        FileSnapshot {
            size_bytes: size,
            modified_epoch_ms: Some(1),
            content_hash: Some(crate::utils::sha256(b"existing hash")),
        },
        FileIndexStatus::Indexed {
            indexed_epoch_ms: 1,
            entity_count: 1,
        },
    )
    .expect("file record");
    let (scanned, skipped) = classify_files(
        &workspace,
        vec![discovered],
        std::slice::from_ref(&stored),
        &TaskControl::default(),
    )
    .await
    .expect("text classification");
    assert!(scanned.is_empty());
    assert_eq!(skipped[0].reason, SkippedFileReason::Unsupported);
    assert_eq!(compute_diff(scanned, &[stored]).deleted.len(), 1);
}

#[test]
fn keeps_host_errors_outside_the_engine_api_boundary() {
    let origin_line = line!() + 1;
    let error = map_host_error(HostError::cancelled("native host operation was cancelled"));
    assert_eq!(error.code(), EngineError::CANCELLED);
    assert!(
        error
            .origin()
            .file
            .ends_with("src/pipelines/indexing/pipeline/tests.rs")
    );
    assert_eq!(error.origin().line, origin_line);
    let invalid = map_host_error(HostError::invalid_argument("bad root"));
    assert_eq!(invalid.code(), EngineError::INVALID_ARGUMENT);
}
