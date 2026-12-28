//! Private request/result contracts shared by the RAG pipeline and adapters.
//!
//! This module is crate-private until interface compatibility and reference
//! trust requirements are reviewed.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{
    context::{
        options::{ContextRouteMode, RefreshPolicy},
        result::ContextReadView,
    },
    evidence::{EvidenceItem, EvidenceUsage},
};

const MAX_NEED_BYTES: usize = 4 * 1024;
const MAX_PATH_BYTES: usize = 4 * 1024;
const MAX_REQUEST_BYTES: usize = 32 * 1024;
const MAX_ANCHORS: usize = 8;
const MAX_ANCHOR_BYTES: usize = 256;
const MAX_REFERENCES: usize = 8;
const MAX_SCOPE_PATHS: usize = 64;
const MAX_ACTIONS: usize = 64;
const MAX_HITS_PER_ACTION: usize = 64;
const MAX_OUTPUT_ITEMS: usize = 32;
const MAX_OUTPUT_BYTES: usize = 128 * 1024;
const MAX_INTERMEDIATE_BYTES: usize = 256 * 1024;

#[derive(Clone, Debug)]
pub(crate) struct RetrievalRequest {
    pub(crate) root: PathBuf,
    pub(crate) scope: RetrievalScope,
    pub(crate) action: RetrievalAction,
    pub(crate) limits: RetrievalLimits,
    pub(crate) routes: Vec<ContextRouteMode>,
    pub(crate) refresh: Option<RefreshPolicy>,
    /// Exact checked references whose content the caller still has available.
    pub(crate) caller_held: Vec<RetrievalReference>,
    /// Request-scoped permission passed by the engine host; never encoded in a reference.
    pub(crate) allow_remote: bool,
    /// Runtime-only cancellation propagated by the host; never serialized.
    pub(crate) signal: Option<tokio_util::sync::CancellationToken>,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RetrievalScope {
    /// Relative path prefixes. An empty list means the whole authorized workspace.
    pub(crate) paths: Vec<PathBuf>,
}

#[derive(Clone, Debug)]
pub(crate) enum RetrievalAction {
    Discover {
        need: RetrievalNeed,
    },
    Inspect {
        reference: RetrievalReference,
        extent: RetrievalExtent,
    },
    Follow {
        reference: RetrievalReference,
        need: Option<RetrievalNeed>,
    },
    Verify {
        references: Vec<RetrievalReference>,
        asserted_material: Vec<String>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RetrievalNeed {
    pub(crate) original: String,
    pub(crate) anchors: Vec<String>,
    pub(crate) emphasis: Vec<NeedRole>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum NeedRole {
    Focal,
    Qualification,
    Effect,
    Definition,
    RelatedSupport,
    Alternative,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RetrievalExtent {
    Exact,
    EnclosingUnit,
    NeighboringSource,
}

/// Self-contained source locator. Every field is untrusted when read back.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RetrievalReference {
    pub(crate) version: u16,
    pub(crate) workspace: PathBuf,
    pub(crate) scope: RetrievalScope,
    pub(crate) relative_path: PathBuf,
    pub(crate) source_sha256: String,
    pub(crate) start_byte: usize,
    pub(crate) end_byte: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RetrievalLimits {
    pub(crate) actions: usize,
    pub(crate) hits_per_action: usize,
    pub(crate) evidence_requests: usize,
    pub(crate) source_files: usize,
    pub(crate) source_bytes: usize,
    pub(crate) intermediate_bytes: usize,
    pub(crate) passages: usize,
    pub(crate) retained_bytes: usize,
    pub(crate) output_bytes: usize,
}

impl Default for RetrievalLimits {
    fn default() -> Self {
        Self {
            actions: 12,
            hits_per_action: 8,
            evidence_requests: 16,
            source_files: 8,
            source_bytes: 16 * 1024 * 1024,
            intermediate_bytes: 64 * 1024,
            passages: 8,
            retained_bytes: 12 * 1024,
            output_bytes: 32 * 1024,
        }
    }
}

impl RetrievalAction {
    pub(crate) fn need_text(&self) -> Option<&str> {
        match self {
            Self::Discover { need } => Some(&need.original),
            Self::Follow { need, .. } => need.as_ref().map(|need| need.original.as_str()),
            Self::Inspect { .. } | Self::Verify { .. } => None,
        }
    }
}

impl RetrievalRequest {
    pub(crate) fn validate(&self) -> crate::EngineResult<()> {
        if self.root.as_os_str().is_empty()
            || self.root.as_os_str().as_encoded_bytes().len() > MAX_PATH_BYTES
        {
            return Err(crate::EngineError::invalid_argument(
                "retrieval workspace root is empty or too long",
            ));
        }
        self.scope.validate()?;
        self.limits.validate()?;
        if self.caller_held.len() > MAX_REFERENCES {
            return Err(crate::EngineError::invalid_argument(format!(
                "at most {MAX_REFERENCES} caller-held references are accepted"
            )));
        }
        for reference in &self.caller_held {
            reference.validate()?;
            validate_reference_extent(reference, self.limits.intermediate_bytes)?;
        }
        if self.routes.is_empty()
            || self.routes.len() > 2
            || self
                .routes
                .iter()
                .enumerate()
                .any(|(index, route)| self.routes[..index].contains(route))
        {
            return Err(crate::EngineError::invalid_argument(
                "retrieval must select one or more distinct supported routes",
            ));
        }
        if self.input_bytes() > MAX_REQUEST_BYTES {
            return Err(crate::EngineError::invalid_argument(format!(
                "retrieval request exceeds the {MAX_REQUEST_BYTES}-byte input limit"
            )));
        }
        match &self.action {
            RetrievalAction::Discover { need } => need.validate()?,
            RetrievalAction::Follow {
                need: Some(need), ..
            } => need.validate()?,
            RetrievalAction::Follow { need: None, .. } => {}
            RetrievalAction::Inspect { reference, .. } => {
                reference.validate()?;
                validate_reference_extent(reference, self.limits.intermediate_bytes)?;
            }
            RetrievalAction::Verify {
                references,
                asserted_material,
            } => {
                if references.is_empty() || references.len() > MAX_REFERENCES {
                    return Err(crate::EngineError::invalid_argument(format!(
                        "verification requires between 1 and {MAX_REFERENCES} references"
                    )));
                }
                if !asserted_material.is_empty() && asserted_material.len() != references.len() {
                    return Err(crate::EngineError::invalid_argument(
                        "asserted material must have one value per reference",
                    ));
                }
                for material in asserted_material {
                    if material.len() > MAX_NEED_BYTES {
                        return Err(crate::EngineError::invalid_argument(
                            "asserted evidence material is too large",
                        ));
                    }
                }
                for reference in references {
                    reference.validate()?;
                    validate_reference_extent(reference, self.limits.intermediate_bytes)?;
                }
            }
        }
        if let RetrievalAction::Follow { reference, .. } = &self.action {
            reference.validate()?;
            validate_reference_extent(reference, self.limits.intermediate_bytes)?;
        }
        Ok(())
    }
}

impl RetrievalRequest {
    fn input_bytes(&self) -> usize {
        let mut bytes = self.root.as_os_str().as_encoded_bytes().len();
        bytes = bytes.saturating_add(scope_bytes(&self.scope));
        bytes = bytes.saturating_add(self.routes.len());
        bytes = bytes.saturating_add(self.caller_held.iter().map(reference_bytes).sum::<usize>());
        match &self.action {
            RetrievalAction::Discover { need } => bytes.saturating_add(need_bytes(need)),
            RetrievalAction::Inspect { reference, .. } => {
                bytes.saturating_add(reference_bytes(reference))
            }
            RetrievalAction::Follow { reference, need } => bytes
                .saturating_add(reference_bytes(reference))
                .saturating_add(need.as_ref().map_or(0, need_bytes)),
            RetrievalAction::Verify {
                references,
                asserted_material,
            } => references
                .iter()
                .fold(bytes, |total, reference| {
                    total.saturating_add(reference_bytes(reference))
                })
                .saturating_add(asserted_material.iter().map(String::len).sum::<usize>()),
        }
    }
}

impl RetrievalScope {
    fn validate(&self) -> crate::EngineResult<()> {
        if self.paths.len() > MAX_SCOPE_PATHS
            || self.paths.iter().any(|path| {
                path.as_os_str().is_empty()
                    || path.as_os_str().as_encoded_bytes().len() > MAX_PATH_BYTES
                    || path.is_absolute()
                    || path
                        .components()
                        .any(|part| !matches!(part, std::path::Component::Normal(_)))
            })
        {
            return Err(crate::EngineError::invalid_argument(
                "retrieval scope paths must be bounded, normal and workspace-relative",
            ));
        }
        Ok(())
    }
}

fn scope_bytes(scope: &RetrievalScope) -> usize {
    scope.paths.iter().fold(0usize, |total, path| {
        total.saturating_add(path.as_os_str().as_encoded_bytes().len())
    })
}

fn need_bytes(need: &RetrievalNeed) -> usize {
    need.anchors
        .iter()
        .fold(need.original.len(), |total, anchor| {
            total.saturating_add(anchor.len())
        })
}

fn reference_bytes(reference: &RetrievalReference) -> usize {
    reference
        .workspace
        .as_os_str()
        .as_encoded_bytes()
        .len()
        .saturating_add(reference.relative_path.as_os_str().as_encoded_bytes().len())
        .saturating_add(reference.source_sha256.len())
        .saturating_add(scope_bytes(&reference.scope))
}

fn validate_reference_extent(
    reference: &RetrievalReference,
    max_bytes: usize,
) -> crate::EngineResult<()> {
    if reference.end_byte.saturating_sub(reference.start_byte) > max_bytes {
        return Err(crate::EngineError::invalid_argument(
            "retrieval reference interval exceeds the intermediate evidence limit",
        ));
    }
    Ok(())
}

impl RetrievalNeed {
    fn validate(&self) -> crate::EngineResult<()> {
        if self.original.trim().is_empty() || self.original.len() > MAX_NEED_BYTES {
            return Err(crate::EngineError::invalid_argument(format!(
                "retrieval need must contain between 1 and {MAX_NEED_BYTES} bytes"
            )));
        }
        if self.anchors.len() > MAX_ANCHORS
            || self
                .anchors
                .iter()
                .any(|anchor| anchor.trim().is_empty() || anchor.len() > MAX_ANCHOR_BYTES)
        {
            return Err(crate::EngineError::invalid_argument(format!(
                "retrieval anchors must be non-empty and no longer than {MAX_ANCHOR_BYTES} bytes; at most {MAX_ANCHORS} are allowed"
            )));
        }
        Ok(())
    }
}

impl RetrievalReference {
    fn validate(&self) -> crate::EngineResult<()> {
        if self.version != 1 {
            return Err(crate::EngineError::invalid_argument(
                "unsupported retrieval reference version",
            ));
        }
        if self.workspace.as_os_str().is_empty()
            || self.workspace.as_os_str().as_encoded_bytes().len() > MAX_PATH_BYTES
            || self.relative_path.as_os_str().is_empty()
            || self.relative_path.as_os_str().as_encoded_bytes().len() > MAX_PATH_BYTES
            || self.relative_path.is_absolute()
            || self
                .relative_path
                .components()
                .any(|part| !matches!(part, std::path::Component::Normal(_)))
            || self.scope.validate().is_err()
        {
            return Err(crate::EngineError::invalid_argument(
                "retrieval reference path is invalid",
            ));
        }
        if self.source_sha256.len() != 64
            || !self
                .source_sha256
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
            || self.start_byte > self.end_byte
        {
            return Err(crate::EngineError::invalid_argument(
                "retrieval reference identity or interval is invalid",
            ));
        }
        Ok(())
    }
}

impl RetrievalLimits {
    fn validate(self) -> crate::EngineResult<()> {
        if self.actions == 0
            || self.actions > MAX_ACTIONS
            || self.hits_per_action == 0
            || self.hits_per_action > MAX_HITS_PER_ACTION
            || self.evidence_requests == 0
            || self.evidence_requests > 256
            || self.source_files == 0
            || self.source_files > 64
            || self.source_bytes == 0
            || self.source_bytes > 64 * 1024 * 1024
            || self.intermediate_bytes == 0
            || self.intermediate_bytes > MAX_INTERMEDIATE_BYTES
            || self.passages == 0
            || self.passages > MAX_OUTPUT_ITEMS
            || self.retained_bytes == 0
            || self.retained_bytes > MAX_OUTPUT_BYTES
            || self.output_bytes < 256
            || self.output_bytes > MAX_OUTPUT_BYTES
        {
            return Err(crate::EngineError::invalid_argument(
                "retrieval limits are zero, below the minimum result envelope, or exceed the engine's hard ceiling",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RetrievalStatus {
    Complete,
    Partial,
    Empty,
    Failed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RetrievalStopReason {
    NoUsefulAction,
    CallerChoice,
    ActionLimit,
    EvidenceLimit,
    CapabilityUnavailable,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RetrievalPassage {
    pub(crate) id: String,
    pub(crate) role: NeedRole,
    pub(crate) form: RetrievalForm,
    pub(crate) held: bool,
    pub(crate) evidence: EvidenceItem,
    pub(crate) reference: RetrievalReference,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RetrievalForm {
    Compact,
    Expanded,
}

/// Describes why a source relationship was retained; it does not certify behavior.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RetrievalLinkKind {
    DefinitionCandidate,
    QualificationContext,
    RelatedSupportCandidate,
    PotentialEffect,
    AlternativeCandidate,
}

/// Records what supports the relationship without upgrading a cue to a binding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RetrievalLinkAuthority {
    /// A checked source interval supplied a name or explicit document reference.
    CheckedSourceCue,
    /// Both intervals came from the same verified revision and one structurally contains the other.
    SameRevisionContext,
}

/// Says whether the related target is present in this result or was omitted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RetrievalLinkDisposition {
    Included,
    CallerHeld,
    Omitted,
}

/// Directed, scoped evidence relationship between an origin passage and a target locator.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RetrievalLink {
    /// Selected origin passage ID.
    pub(crate) from: String,
    /// Selected target passage ID, or `None` when the checked target was omitted.
    pub(crate) to: Option<String>,
    /// Independently recheckable target locator, including for omitted targets.
    pub(crate) target: RetrievalReference,
    pub(crate) kind: RetrievalLinkKind,
    pub(crate) authority: RetrievalLinkAuthority,
    pub(crate) scope: RetrievalScope,
    pub(crate) disposition: RetrievalLinkDisposition,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RetrievalGroup {
    pub(crate) id: String,
    pub(crate) focal: Vec<String>,
    pub(crate) supporting: Vec<String>,
    pub(crate) required: Vec<String>,
    pub(crate) alternatives: Vec<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RetrievalGapReason {
    OutOfScope,
    UnavailableRoute,
    MissingEvidence,
    StaleSource,
    UnsupportedCoordinates,
    AmbiguousTarget,
    ResourceLimit,
    OmittedSupport,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RetrievalGap {
    pub(crate) subject: Option<String>,
    pub(crate) reason: RetrievalGapReason,
    pub(crate) detail: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RetrievalObservationSummary {
    pub(crate) query: String,
    pub(crate) freshness: Option<String>,
    pub(crate) read_view: Option<ContextReadView>,
    pub(crate) generation: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct RetrievalUsage {
    pub(crate) actions: usize,
    pub(crate) queries: usize,
    pub(crate) candidates: usize,
    pub(crate) intermediate_bytes: usize,
    pub(crate) retained_bytes: usize,
    pub(crate) output_bytes: usize,
    pub(crate) elapsed_micros: u64,
    pub(crate) evidence: EvidenceUsage,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RetrievalVerificationStatus {
    Verified,
    Stale,
    Unavailable,
    OutOfScope,
    Invalid,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RetrievalVerification {
    pub(crate) reference: RetrievalReference,
    pub(crate) status: RetrievalVerificationStatus,
    pub(crate) failure: Option<RetrievalGapReason>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RetrievalResult {
    pub(crate) scope: RetrievalScope,
    pub(crate) status: RetrievalStatus,
    pub(crate) stop: RetrievalStopReason,
    pub(crate) observations: Vec<RetrievalObservationSummary>,
    pub(crate) groups: Vec<RetrievalGroup>,
    pub(crate) links: Vec<RetrievalLink>,
    pub(crate) passages: Vec<RetrievalPassage>,
    pub(crate) verifications: Vec<RetrievalVerification>,
    pub(crate) gaps: Vec<RetrievalGap>,
    pub(crate) usage: RetrievalUsage,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(action: RetrievalAction) -> RetrievalRequest {
        RetrievalRequest {
            root: PathBuf::from("/workspace"),
            scope: RetrievalScope::default(),
            action,
            limits: RetrievalLimits::default(),
            routes: vec![ContextRouteMode::Fts],
            refresh: Some(RefreshPolicy::Off),
            caller_held: Vec::new(),
            allow_remote: false,
            signal: None,
        }
    }

    fn need(text: &str) -> RetrievalNeed {
        RetrievalNeed {
            original: text.to_owned(),
            anchors: Vec::new(),
            emphasis: Vec::new(),
        }
    }

    fn reference() -> RetrievalReference {
        RetrievalReference {
            version: 1,
            workspace: PathBuf::from("/workspace"),
            scope: RetrievalScope::default(),
            relative_path: PathBuf::from("src/File.cs"),
            source_sha256: "a".repeat(64),
            start_byte: 4,
            end_byte: 9,
        }
    }

    #[test]
    fn request_validation_rejects_empty_needs_and_escaping_scopes() {
        assert!(
            request(RetrievalAction::Discover { need: need(" ") })
                .validate()
                .is_err()
        );

        let mut scoped = request(RetrievalAction::Discover {
            need: need("find the policy"),
        });
        scoped.scope.paths.push(PathBuf::from("src/../outside"));
        assert!(scoped.validate().is_err());
    }

    #[test]
    fn caller_held_references_are_validated_and_bounded() {
        let mut held = request(RetrievalAction::Discover {
            need: need("continue from checked evidence"),
        });
        held.caller_held.push(reference());
        assert!(held.validate().is_ok());

        held.caller_held = vec![reference(); MAX_REFERENCES + 1];
        assert!(held.validate().is_err());
    }

    #[test]
    fn request_validation_rejects_empty_scope_paths_and_tiny_output_envelopes() {
        let mut scoped = request(RetrievalAction::Discover {
            need: need("find source"),
        });
        scoped.scope.paths.push(PathBuf::new());
        assert!(scoped.validate().is_err());

        let mut bounded = request(RetrievalAction::Discover {
            need: need("find source"),
        });
        bounded.limits.output_bytes = 255;
        assert!(bounded.validate().is_err());
    }

    #[test]
    fn reference_validation_rejects_unknown_versions_and_invalid_hashes() {
        let mut invalid = reference();
        invalid.version = 2;
        assert!(invalid.validate().is_err());

        let mut invalid = reference();
        invalid.source_sha256 = "not-a-hash".into();
        assert!(invalid.validate().is_err());
    }

    #[test]
    fn verification_content_must_match_reference_count() {
        let request = request(RetrievalAction::Verify {
            references: vec![reference(), reference()],
            asserted_material: vec!["one assertion".into()],
        });
        assert!(request.validate().is_err());
    }
}
