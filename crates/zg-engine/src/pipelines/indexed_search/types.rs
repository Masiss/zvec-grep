//! Shared retrieval expectations and resolved search hit contracts for indexed search.

use crate::{
    api::context::{
        options::ContextRouteMode as SearchRouteMode,
        result::{MatchedBy, SearchHitTrace, TimingEntry},
    },
    domain::{Entity, EntityFragment, FileRecord},
};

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

#[derive(Clone, Debug)]
pub(crate) struct SearchPlanResult {
    pub routes: Vec<ResolvedSearchRoute>,
    pub hits: Vec<SearchHit>,
    pub timings: Vec<TimingEntry>,
}
