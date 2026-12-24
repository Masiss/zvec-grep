//! Data exchanged with index storage operations.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::domain::{
    CodeMetadata, Content, Entity, EntityFragment, EntityId, EntityMetadata, FileGraphResult,
    FileId, FileRecord, FragmentId, Range, SourcePath, SymbolType, model::EmbeddingModelInfo,
};

/// Maximum number of native document `Doc`s materialized for one fresh-build write slice.
pub(crate) const BULK_INGEST_NATIVE_ROW_LIMIT: usize = 1_024;

/// Estimated encoded-size cap for one cross-file native write window in
/// bulk ingest (P1). Windows flush on whichever limit hits first: this
/// byte cap or [`BULK_INGEST_NATIVE_ROW_LIMIT`] rows. The estimate is
/// deliberately rough — it only bounds resident `Doc`s between flushes.
pub(crate) const BULK_INGEST_NATIVE_BYTE_LIMIT: usize = 32 * 1024 * 1024;

fn metadata_string_bytes(metadata: &EntityMetadata) -> usize {
    let strings = match metadata {
        EntityMetadata::Code(metadata) => [
            metadata.symbol_name.as_ref(),
            metadata.scope.as_ref(),
            metadata.signature.as_ref(),
            metadata.documentation.as_ref(),
        ],
        EntityMetadata::Markdown(metadata) => [
            metadata.heading.as_ref(),
            metadata.scope.as_ref(),
            None,
            None,
        ],
    };
    strings.into_iter().flatten().map(String::capacity).sum()
}

/// Approximate encoded size of one entity row, for bulk write windows.
pub(crate) fn estimated_entity_bytes(entity: &Entity) -> usize {
    let content = match entity.content() {
        Content::Text(text) | Content::Code(text) => text.capacity(),
        Content::Image(image) => image.data().len(),
    };
    content
        .saturating_add(entity.metadata().map_or(0, metadata_string_bytes))
        .saturating_add(512)
}

/// Approximate encoded size of one fragment row, for bulk write windows.
/// The lexical (FTS) text is no longer carried on the entry: it is derived
/// at encode time from the owning entity's content slice + metadata, whose
/// bytes the entity windows already account for. What stays resident per
/// row is the entry overhead plus the transient lexical text materialized
/// into the `Doc`, approximated here by its exact length
/// ([`crate::extraction::lexical_fragment_text_len`]) so the byte window still
/// bounds encoded `Doc`s between flushes.
pub(crate) fn estimated_fragment_bytes(
    entry: &IndexedFragment,
    owner: &Entity,
    fragment: &EntityFragment,
) -> crate::EngineResult<usize> {
    let lexical_len = crate::extraction::lexical_fragment_text_len(owner, fragment)?;
    Ok(lexical_len
        .saturating_add(
            entry
                .vector
                .len()
                .saturating_mul(std::mem::size_of::<f32>()),
        )
        .saturating_add(entry.input_fingerprint.len())
        .saturating_add(entry.model.len())
        .saturating_add(512))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum WorkspaceIndexStorageOptions {
    ReadOnly {
        storage_path: PathBuf,
    },
    ReadWrite {
        storage_path: PathBuf,
        embeddings: Vec<EmbeddingModelInfo>,
    },
}

impl WorkspaceIndexStorageOptions {
    pub(crate) fn storage_path(&self) -> &Path {
        match self {
            Self::ReadOnly { storage_path, .. } | Self::ReadWrite { storage_path, .. } => {
                storage_path
            }
        }
    }

    pub(crate) const fn is_read_only(&self) -> bool {
        matches!(self, Self::ReadOnly { .. })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct StoredEntity {
    pub entity: Entity,
    // Shared across every hit entity of the same file (F11): one
    // `Arc::new` per distinct file in `load_search_hits` instead of a
    // full `FileRecord` clone per entity.
    pub file: Arc<FileRecord>,
}

/// Canonical definition metadata for resolution, without source bodies or fragments.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ResolutionCandidate {
    pub entity_id: EntityId,
    pub file: FileRecord,
    pub metadata: crate::domain::CodeMetadata,
}

/// File attributes needed by query filters, without content hashes or index status.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct StoredFileAttributes {
    pub id: FileId,
    pub relative_path: PathBuf,
    pub modified_epoch_ms: Option<u64>,
}

impl From<&FileRecord> for StoredFileAttributes {
    fn from(file: &FileRecord) -> Self {
        Self {
            id: file.id(),
            relative_path: file.relative_path().to_path_buf(),
            modified_epoch_ms: file.snapshot().modified_epoch_ms,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ReusableVector {
    pub vector: Vec<f32>,
    pub input_fingerprint: Vec<u8>,
    pub canonical_fingerprint: Vec<u8>,
    pub fingerprint_version: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct IndexedFragment {
    pub entity_id: EntityId,
    pub fragment_id: FragmentId,
    /// Unique configured embedding model reference (provider/name).
    pub model: String,
    /// Versioned SHA-256 of the model input, represented as lowercase hex.
    /// Empty only in tests/legacy write fixtures; such rows are never reusable.
    pub input_fingerprint: String,
    pub vector: Vec<f32>,
    /// True only when the pipeline verified this exact fragment/model vector
    /// against the completed file row and native canonical fingerprint.
    pub vector_reused: bool,
}

/// One new file's prepared rows for a fresh, unpublished index generation.
/// Borrowed views let a build batch documents across files without cloning payloads.
pub(crate) struct BulkIngestFile<'a> {
    pub file: &'a FileRecord,
    pub entities: &'a [Entity],
    pub entries: &'a [IndexedFragment],
    pub graph: &'a FileGraphResult,
}

/// One exact-name declaration with its source location, without content.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SymbolDeclaration {
    pub entity_id: EntityId,
    pub file: FileRecord,
    pub metadata: CodeMetadata,
    pub source_range: Range,
}

/// Metadata-only ordering key for exact-symbol continuation.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Deserialize, serde::Serialize)]
pub(crate) struct SymbolCursorKey {
    pub relative_path: String,
    pub scope: Option<String>,
    pub symbol_type: Option<String>,
    pub signature: Option<String>,
    pub entity_id: String,
}

impl SymbolDeclaration {
    pub(crate) fn cursor_key(&self) -> SymbolCursorKey {
        SymbolCursorKey {
            relative_path: normalized_relative_path(&self.file),
            scope: self.metadata.scope.clone(),
            symbol_type: self
                .metadata
                .symbol_type
                .map(|kind| kind.as_str().to_owned()),
            signature: self.metadata.signature.clone(),
            entity_id: self.entity_id.as_str().to_owned(),
        }
    }
}

pub(crate) fn normalized_relative_path(file: &FileRecord) -> String {
    file.relative_path()
        .as_path()
        .to_string_lossy()
        .replace('\\', "/")
}

/// Workspace-level completeness of the index the page was read from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct SymbolFileCoverage {
    pub indexed: u64,
    pub unfinished: u64,
    pub failed: u64,
}

/// Bounded exact-symbol page plus the total number of matching declarations.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SymbolDeclarationPage {
    pub total: usize,
    pub items: Vec<SymbolDeclaration>,
    pub has_more: bool,
    pub coverage: SymbolFileCoverage,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct StorageSearchFilter {
    pub path: Option<StoragePathFilter>,
    pub file_ids: Option<Vec<FileId>>,
    pub entity_ids: Option<Vec<EntityId>>,
    pub symbol_names: Option<Vec<String>>,
    pub symbol_types: Option<Vec<SymbolType>>,
}

/// Boolean predicates over metadata projected into each model collection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum StoragePathFilter {
    All,
    None,
    Directory(SourcePath),
    FileNameExact(String),
    FileNamePrefix(String),
    FileNameSuffix(String),
    And(Vec<Self>),
    Or(Vec<Self>),
    Not(Box<Self>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StorageSearchPath {
    Fts,
    Vector,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StorageSearchHit {
    pub document_id: String,
    pub entity_id: EntityId,
    pub file_id: FileId,
    pub path: StorageSearchPath,
    pub score: f64,
}

#[derive(Default)]
pub(crate) struct StoredSearchData {
    pub entities: HashMap<EntityId, StoredEntity>,
    /// Fragment id -> (owning entity id, index within that entity's
    /// fragments). Index-based (F11 residual): fragments themselves stay
    /// owned by their entities, so loading hits clones no fragment payload.
    pub fragment_index: HashMap<String, (EntityId, usize)>,
}

impl StoredSearchData {
    pub(crate) fn fragment(&self, fragment_id: &str) -> Option<&EntityFragment> {
        let (entity_id, index) = self.fragment_index.get(fragment_id)?;
        self.entities.get(entity_id)?.entity.fragments().get(*index)
    }
}

/// Entity fields needed for ranking after full payload decoding and validation.
#[derive(Clone, Debug)]
pub(crate) struct StoredSearchRankEntity {
    pub file: Arc<FileRecord>,
    pub source_range: Range,
    pub metadata: Option<EntityMetadata>,
}

/// Compact search data retained between candidate validation and top-K hydration.
#[derive(Default)]
pub(crate) struct StoredSearchRankData {
    pub entities: HashMap<EntityId, StoredSearchRankEntity>,
    pub fragment_owners: HashMap<String, EntityId>,
    /// Canonical JSON payload bytes fetched and validated for rank candidates.
    pub rank_payload_bytes: u64,
}

impl StoredSearchRankData {
    /// Test-adapter conversion. The production store builds this in bounded
    /// batches instead of materializing `StoredSearchData` for the full pool.
    #[cfg(test)]
    pub(crate) fn from_search_data(data: StoredSearchData) -> Self {
        let entities = data
            .entities
            .into_iter()
            .map(|(id, stored)| {
                (
                    id,
                    StoredSearchRankEntity {
                        file: stored.file,
                        source_range: stored.entity.source_range(),
                        metadata: stored.entity.metadata().cloned(),
                    },
                )
            })
            .collect();
        let fragment_owners = data
            .fragment_index
            .into_iter()
            .map(|(fragment_id, (entity_id, _))| (fragment_id, entity_id))
            .collect();
        Self {
            entities,
            fragment_owners,
            rank_payload_bytes: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::WorkspaceIndexStorageOptions;

    #[test]
    fn storage_options_keep_mode_and_path_together() {
        let path = PathBuf::from("workspace-index");
        let options = WorkspaceIndexStorageOptions::ReadOnly {
            storage_path: path.clone(),
        };

        assert!(options.is_read_only());
        assert_eq!(options.storage_path(), path);
    }
}
