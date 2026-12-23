//! Shared retrieval expectations and resolved search hit contracts for indexed search.

use crate::{
    api::context::{
        options::ContextRouteMode as SearchRouteMode,
        result::{MatchedBy, SearchHitTrace, TimingEntry},
    },
    domain::{Entity, EntityFragment, EntityId, EntityMetadata, FileId, FileRecord, Range},
};
use std::path::PathBuf;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ResolvedSearchRoute {
    pub id: String,
    pub mode: SearchRouteMode,
    pub query: String,
}

#[derive(Clone, Debug)]
pub(crate) struct SearchEvidence {
    pub fragment: EntityFragment,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FragmentSignals {
    pub fts: f64,
    pub vector: f64,
}

#[derive(Clone, Debug)]
pub(crate) struct SearchHit {
    pub entity: Entity,
    pub file: FileRecord,
    pub evidence: Vec<SearchEvidence>,
    pub rank: usize,
    pub score: f64,
    pub matched_by: MatchedBy,
    /// Runtime route signals for fragment ranking; independent of observability.
    pub signals: Option<FragmentSignals>,
    pub trace: Option<SearchHitTrace>,
}

/// Compact, validated fields needed by entity-flow ranking. `source_index` links
/// the view back to its fused candidate so full entity payloads can be hydrated
/// only after ranking chooses the bounded result set.
#[derive(Clone, Debug)]
pub(crate) struct RankCandidate {
    pub source_index: usize,
    pub entity_id: EntityId,
    pub file_id: FileId,
    pub relative_path: PathBuf,
    pub metadata: Option<EntityMetadata>,
    pub source_range: Range,
    pub rank: usize,
    pub score: f64,
    pub trace: Option<SearchHitTrace>,
}

#[derive(Clone, Debug)]
pub(crate) struct SearchPlanResult {
    pub routes: Vec<ResolvedSearchRoute>,
    pub hits: Vec<SearchHit>,
    pub timings: Vec<TimingEntry>,
}
