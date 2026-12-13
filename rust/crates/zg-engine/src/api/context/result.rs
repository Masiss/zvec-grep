//! Context API result (extracted from api/context.rs inline module).

    pub use crate::domain::{CodeMetadata, EntityMetadata, Language, MarkdownMetadata};

    use std::path::PathBuf;

    use serde::{Deserialize, Serialize};

    #[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum MatchedBy {
        Fts,
        Vector,
        #[serde(rename = "fts+vector")]
        FtsAndVector,
        Lexical,
    }

    #[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
    pub struct SearchHitTrace {
        pub recall: Vec<SearchRecallTrace>,
        pub fusion: SearchFusionTrace,
        /// Rule scores are not calibrated relevance probabilities.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub ranking: Option<SearchRankingTrace>,
        pub final_selection: SearchFinalTrace,
    }

    /// Explains rule scoring and the state when an entity was selected.
    #[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
    pub struct SearchRankingTrace {
        pub policy: String,
        pub query_features: Vec<String>,
        pub normalized_base: f64,
        pub symbol_match: String,
        pub symbol_bonus: f64,
        pub definition_bonus: f64,
        #[serde(default)]
        pub path_bonus: f64,
        #[serde(default)]
        pub file_support_bonus: f64,
        #[serde(default)]
        pub file_support_count: u32,
        pub path_roles: Vec<String>,
        pub path_overrides: Vec<String>,
        pub path_factor: f64,
        pub static_score: f64,
        pub file_count_at_selection: u32,
        pub diversity_factor: f64,
        pub score: f64,
        pub rank: usize,
    }

    #[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
    pub struct SearchRecallTrace {
        pub path: super::options::ContextRouteMode,
        pub route_id: String,
        pub query: String,
        pub found: bool,
        pub rank: Option<usize>,
        pub score: Option<f64>,
        pub forced: bool,
        pub reason: Option<String>,
    }

    #[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
    pub struct SearchFusionTrace {
        pub rank: usize,
        pub score: f64,
        pub forced: bool,
    }

    #[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
    pub struct SearchFinalTrace {
        pub returned_by_limit: bool,
        pub cutoff_rank: usize,
    }

    #[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
    pub struct TimingEntry {
        pub name: String,
        pub duration_micros: u64,
        pub count: Option<u64>,
    }

    #[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
    pub struct StructureEnrichmentDiagnostics {
        pub source: StructureEnrichmentSource,
        pub file_limit: usize,
        pub matched_files: usize,
        pub parsed_files: usize,
        pub enriched_files: usize,
        pub enriched_items: usize,
        pub skipped_files: usize,
        pub truncated: bool,
    }

    #[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum StructureEnrichmentSource {
        StructuralExtraction,
    }

    #[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
    pub struct ContextResult {
        pub query: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub freshness: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub background_refresh: Option<String>,
        /// Observed indexing activity for CLI status, independent of file-change freshness.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub indexing: Option<ContextIndexingStatus>,
        pub root: PathBuf,
        pub source: ContextSource,
        pub coverage: ContextCoverage,
        pub workspace_index: Option<ContextWorkspaceIndex>,
        pub items: Vec<ContextItem>,
        pub group_results: Vec<ContextGroupResult>,
        pub diagnostics: ContextDiagnostics,
    }

    impl ContextResult {
        /// Returns whether any retrieved item is marked as possibly stale.
        #[must_use]
        pub fn has_stale_items(&self) -> bool {
            self.items
                .iter()
                .any(|item| item.status == ContextItemStatus::PossiblyStale)
        }
    }

    #[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
    pub struct ContextIndexingStatus {
        pub state: String,
        pub completed: Option<usize>,
        pub total: Option<usize>,
    }

    impl ContextIndexingStatus {
        /// Returns a status only when an inspection found unfinished or changed files.
        #[must_use]
        pub fn from_stats(stats: &crate::api::info::result::IndexStats) -> Option<Self> {
            (stats.files_added > 0
                || stats.files_modified > 0
                || stats.files_deleted > 0
                || stats.files_pending > 0
                || stats.files_failed > 0)
                .then(|| Self {
                    state: "idle".to_owned(),
                    completed: Some(stats.files_unchanged),
                    total: Some(stats.files_scanned),
                })
        }
    }

    #[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
    pub struct ContextGroupResult {
        pub id: String,
        pub query: String,
        pub role: ContextQueryGroupRole,
        pub items: Vec<ContextItem>,
    }

    #[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ContextSource {
        Index,
        Rg,
    }

    #[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ContextCoverage {
        RankedSample,
        RgExhaustive,
        RgTruncated,
    }

    #[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
    pub struct ContextWorkspaceIndex {
        pub root: PathBuf,
        pub path: PathBuf,
    }

    #[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
    pub struct ContextItem {
        pub kind: ContextItemKind,
        pub rank: usize,
        pub absolute_path: PathBuf,
        pub relative_path: PathBuf,
        pub range: ContentRange,
        pub excerpt_range: Option<ContentRange>,
        /// Exact source coordinates of `content`, independent of the entity and matched ranges.
        pub content_range: ContentRange,
        /// Individual lexical matches in decoded source coordinates, independent of context lines.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub match_ranges: Vec<ContentRange>,
        pub content: String,
        /// Optional structural context supplied with the retrieved source.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub outline: Option<String>,
        pub content_role: Option<ContextContentRole>,
        pub status: ContextItemStatus,
        pub score: Option<f64>,
        pub matched_by: MatchedBy,
        pub metadata: Option<EntityMetadata>,
        pub entity_id: Option<String>,
        /// Stable retrieval fragment identity, preserved for evidence lineage.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub fragment_id: Option<String>,
        /// Whole-file SHA-256 at discovery time, used by Verified Evidence Pack.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub file_sha256: Option<String>,
        pub container: Option<ContextContainer>,
        pub trace: Option<SearchHitTrace>,
        pub query_groups: Vec<ContextQueryGroupMatch>,
        pub selection_reason: Option<ContextSelectionReason>,
        pub coverage_group: Option<String>,
    }

    #[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ContextContentRole {
        Source,
    }

    #[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
    pub struct ContextContainer {
        /// Present when the container is associated with a stored entity.
        pub entity_id: Option<String>,
        pub range: ContentRange,
        pub metadata: Option<EntityMetadata>,
    }

    #[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
    pub struct ContextQueryGroupMatch {
        pub id: String,
        pub query: String,
        pub role: ContextQueryGroupRole,
        pub rank: usize,
        pub matched_by: MatchedBy,
    }

    #[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ContextQueryGroupRole {
        Primary,
        Supplemental,
    }

    #[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ContextSelectionReason {
        Coverage,
        GlobalFill,
    }

    #[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ContextItemKind {
        IndexedEntity,
        LexicalMatch,
    }

    #[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ContextItemStatus {
        Fresh,
        PossiblyStale,
    }

    #[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
    pub struct ContextDiagnostics {
        pub empty_reason: Option<EmptyReason>,
        pub index: Option<IndexDiagnostics>,
        pub rg: Option<RgDiagnostics>,
        pub structure: Option<StructureEnrichmentDiagnostics>,
        pub timings: Vec<TimingEntry>,
    }

    #[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
    pub struct IndexDiagnostics {
        pub hits_returned: usize,
        pub query_groups: Vec<IndexQueryGroupDiagnostics>,
        pub routes: Vec<IndexRouteDiagnostics>,
    }

    #[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
    pub struct IndexQueryGroupDiagnostics {
        pub id: String,
        pub query: String,
        pub role: ContextQueryGroupRole,
    }

    #[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
    pub struct IndexRouteDiagnostics {
        pub id: String,
        pub mode: super::options::ContextRouteMode,
        pub query: String,
    }

    #[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum EmptyReason {
        NoMatches,
        NoSearchableFiles,
    }

    #[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
    pub struct RgDiagnostics {
        pub backend: String,
        pub command: PathBuf,
        pub args: Vec<String>,
        pub ignored_directories: Vec<PathBuf>,
        pub missing_paths: Vec<PathBuf>,
        pub searched_paths: Vec<PathBuf>,
        pub limit: Option<usize>,
        pub truncated: bool,
    }

    #[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
    #[serde(rename_all = "snake_case", tag = "kind")]
    pub enum ContentRange {
        File,
        /// Half-open UTF-8 byte offsets and columns; endpoint lines are one-based.
        Text {
            start_line: usize,
            end_line: usize,
            start_byte_offset: usize,
            end_byte_offset: usize,
            start_byte_column: usize,
            end_byte_column: usize,
        },
        Byte {
            start_offset: u64,
            end_offset: u64,
        },
    }

    impl ContentRange {
        /// Returns the one-based starting line when source line coordinates are available.
        #[must_use]
        pub fn start_line(&self) -> Option<usize> {
            match self {
                Self::Text { start_line, .. } => Some(*start_line),
                Self::File | Self::Byte { .. } => None,
            }
        }

        /// Returns the exclusive endpoint line of a half-open text range.
        #[must_use]
        pub fn end_line(&self) -> Option<usize> {
            match self {
                Self::Text { end_line, .. } => Some(*end_line),
                Self::File | Self::Byte { .. } => None,
            }
        }

        /// Returns the last covered line of a half-open text range.
        /// Empty ranges retain their source position, including positions at EOF.
        #[must_use]
        pub fn last_line(&self) -> Option<usize> {
            match self {
                Self::Text {
                    end_line,
                    start_byte_offset,
                    end_byte_offset,
                    end_byte_column,
                    ..
                } => Some(end_line.saturating_sub(usize::from(
                    *end_byte_column == 0 && start_byte_offset < end_byte_offset,
                ))),
                Self::File | Self::Byte { .. } => None,
            }
        }

        /// Returns the number of covered source lines, or one for an empty text position.
        #[must_use]
        pub fn line_count(&self) -> Option<usize> {
            Some(
                self.last_line()?
                    .saturating_sub(self.start_line()?)
                    .saturating_add(1),
            )
        }
    }
