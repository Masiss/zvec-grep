//! Typed requests and source-grounded results for intelligent retrieval.

use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{
    context::{
        options::{ContextRouteMode, QueryFilter, RefreshPolicy},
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

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RetrievalRequest {
    pub root: PathBuf,
    #[serde(default)]
    pub scope: RetrievalScope,
    pub action: RetrievalAction,
    #[serde(default)]
    pub limits: RetrievalLimits,
    #[serde(default = "default_retrieval_routes")]
    pub routes: Vec<ContextRouteMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh: Option<RefreshPolicy>,
    /// Exact checked references whose content the caller still has available.
    #[serde(default)]
    pub caller_held: Vec<RetrievalReference>,
    /// Request-scoped permission passed by the engine host; never encoded in a reference.
    #[serde(skip)]
    #[schemars(skip)]
    pub allow_remote: bool,
    /// Destinations approved by the current host interaction; never serialized.
    #[serde(skip)]
    #[schemars(skip)]
    pub authorized_remote: Vec<crate::authorization::IndexAuthorization>,
    /// Model disclosed during the current host authorization interaction.
    #[serde(skip)]
    #[schemars(skip)]
    pub authorization_model: Option<String>,
    /// Runtime-only cancellation propagated by the host; never serialized.
    #[serde(skip)]
    #[schemars(skip)]
    pub signal: Option<tokio_util::sync::CancellationToken>,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct RetrievalScope {
    /// Relative path prefixes. An empty list means the whole authorized workspace.
    pub paths: Vec<PathBuf>,
    /// Indexed file/entity filters from the existing context API.
    #[serde(default)]
    pub filter: QueryFilter,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(
    tag = "action",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum RetrievalAction {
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
        #[serde(default)]
        asserted_material: Vec<String>,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RetrievalNeed {
    pub original: String,
    #[serde(default)]
    pub anchors: Vec<String>,
    #[serde(default)]
    pub emphasis: Vec<NeedRole>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NeedRole {
    Focal,
    Qualification,
    Effect,
    Definition,
    RelatedSupport,
    Alternative,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RetrievalExtent {
    Exact,
    EnclosingUnit,
    NeighboringSource,
}

/// Self-contained source locator. Every field is untrusted when read back.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RetrievalReference {
    pub version: u16,
    pub workspace: PathBuf,
    pub scope: RetrievalScope,
    pub relative_path: PathBuf,
    pub source_sha256: String,
    pub start_byte: usize,
    pub end_byte: usize,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RetrievalLimits {
    pub actions: usize,
    pub hits_per_action: usize,
    pub evidence_requests: usize,
    pub source_files: usize,
    pub source_bytes: usize,
    pub intermediate_bytes: usize,
    pub passages: usize,
    pub retained_bytes: usize,
    pub output_bytes: usize,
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

fn default_retrieval_routes() -> Vec<ContextRouteMode> {
    vec![ContextRouteMode::Fts, ContextRouteMode::Vector]
}

impl RetrievalRequest {
    /// Creates a bounded retrieval request with the normal local Core routes.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>, action: RetrievalAction) -> Self {
        Self {
            root: root.into(),
            scope: RetrievalScope::default(),
            action,
            limits: RetrievalLimits::default(),
            routes: default_retrieval_routes(),
            refresh: None,
            caller_held: Vec::new(),
            allow_remote: false,
            authorized_remote: Vec::new(),
            authorization_model: None,
            signal: None,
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
    /// Validates a retrieval request before a host performs consent or other side effects.
    ///
    /// Engine operations validate the request again before executing it.
    ///
    /// # Errors
    ///
    /// Returns an engine error when a field, limit, reference, route or action is invalid.
    pub fn validate(&self) -> crate::EngineResult<()> {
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
            RetrievalAction::Discover { need }
            | RetrievalAction::Follow {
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
        if !self.paths.is_empty() && !self.filter.globs.is_empty() {
            return Err(crate::EngineError::invalid_argument(
                "retrieval path prefixes cannot be combined with ordered QueryFilter globs",
            ));
        }
        let name_filter_is_bounded = |values: &[String]| {
            values.len() <= MAX_SCOPE_PATHS
                && values
                    .iter()
                    .all(|value| !value.trim().is_empty() && value.len() <= MAX_ANCHOR_BYTES)
        };
        let glob_is_invalid = self.filter.globs.iter().any(|rule| {
            rule.pattern.is_empty()
                || rule.pattern.len() > MAX_PATH_BYTES
                || globset::GlobBuilder::new(&rule.pattern)
                    .case_insensitive(rule.case_insensitive)
                    .build()
                    .is_err()
        });
        if self.filter.globs.len() > MAX_SCOPE_PATHS
            || glob_is_invalid
            || !name_filter_is_bounded(&self.filter.file_types)
            || !name_filter_is_bounded(&self.filter.excluded_file_types)
            || self.filter.included_formats.len() > MAX_SCOPE_PATHS
            || self.filter.excluded_formats.len() > MAX_SCOPE_PATHS
            || self.filter.categories.len() > MAX_SCOPE_PATHS
            || self.filter.excluded_categories.len() > MAX_SCOPE_PATHS
            || self.filter.symbol_types.len() > MAX_SCOPE_PATHS
        {
            return Err(crate::EngineError::invalid_argument(
                "retrieval query filters exceed their bounded input limits",
            ));
        }
        Ok(())
    }
}

fn scope_bytes(scope: &RetrievalScope) -> usize {
    let paths = scope.paths.iter().fold(0usize, |total, path| {
        total.saturating_add(path.as_os_str().as_encoded_bytes().len())
    });
    let strings = scope
        .filter
        .file_types
        .iter()
        .chain(&scope.filter.excluded_file_types)
        .fold(paths, |total, value| total.saturating_add(value.len()));
    let globs = scope.filter.globs.iter().fold(strings, |total, rule| {
        total.saturating_add(rule.pattern.len())
    });
    globs
        .saturating_add(scope.filter.included_formats.len().saturating_mul(8))
        .saturating_add(scope.filter.excluded_formats.len().saturating_mul(8))
        .saturating_add(scope.filter.categories.len().saturating_mul(8))
        .saturating_add(scope.filter.excluded_categories.len().saturating_mul(8))
        .saturating_add(scope.filter.symbol_types.len().saturating_mul(8))
        .saturating_add(usize::from(scope.filter.modified_after_epoch_ms.is_some()) * 8)
        .saturating_add(usize::from(scope.filter.modified_before_epoch_ms.is_some()) * 8)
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

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RetrievalStatus {
    Complete,
    Partial,
    Empty,
    Failed,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RetrievalStopReason {
    NoUsefulAction,
    CallerChoice,
    ActionLimit,
    EvidenceLimit,
    CapabilityUnavailable,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RetrievalPassage {
    pub id: String,
    pub role: NeedRole,
    pub form: RetrievalForm,
    pub held: bool,
    pub evidence: EvidenceItem,
    pub reference: RetrievalReference,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RetrievalForm {
    Compact,
    Expanded,
}

/// Describes why a source relationship was retained; it does not certify behavior.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RetrievalLinkKind {
    DefinitionCandidate,
    QualificationContext,
    RelatedSupportCandidate,
    PotentialEffect,
    AlternativeCandidate,
}

/// Records what supports the relationship without upgrading a cue to a binding.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RetrievalLinkAuthority {
    /// A checked source interval supplied a name or explicit document reference.
    CheckedSourceCue,
    /// Both intervals came from the same verified revision and one structurally contains the other.
    SameRevisionContext,
}

/// Says whether the related target is present in this result or was omitted.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RetrievalLinkDisposition {
    Included,
    CallerHeld,
    Omitted,
}

/// Directed, scoped evidence relationship between an origin passage and a target locator.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RetrievalLink {
    /// Selected origin passage ID.
    pub from: String,
    /// Selected target passage ID, or `None` when the checked target was omitted.
    pub to: Option<String>,
    /// Independently recheckable target locator, including for omitted targets.
    pub target: RetrievalReference,
    pub kind: RetrievalLinkKind,
    pub authority: RetrievalLinkAuthority,
    pub scope: RetrievalScope,
    pub disposition: RetrievalLinkDisposition,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RetrievalGroup {
    pub id: String,
    pub focal: Vec<String>,
    pub supporting: Vec<String>,
    pub required: Vec<String>,
    pub alternatives: Vec<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RetrievalGapReason {
    OutOfScope,
    UnavailableRoute,
    MissingEvidence,
    StaleSource,
    UnsupportedCoordinates,
    AmbiguousTarget,
    ResourceLimit,
    OmittedSupport,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RetrievalGap {
    pub subject: Option<String>,
    pub reason: RetrievalGapReason,
    pub detail: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RetrievalObservationSummary {
    pub query: String,
    /// Routes whose Core call completed for this observation.
    pub routes: Vec<ContextRouteMode>,
    pub freshness: Option<String>,
    pub read_view: Option<ContextReadView>,
    pub generation: Option<String>,
    pub refresh_disposition: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RetrievalRefreshDisposition {
    Off,
    CurrentView,
    Scheduled,
    Idle,
    Failed,
    WaitSatisfied,
}

impl RetrievalRefreshDisposition {
    pub(crate) fn from_policy(policy: Option<RefreshPolicy>) -> Self {
        match policy.unwrap_or(RefreshPolicy::Off) {
            RefreshPolicy::Background => Self::CurrentView,
            RefreshPolicy::Wait => Self::WaitSatisfied,
            RefreshPolicy::Off => Self::Off,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct RetrievalUsage {
    pub actions: usize,
    pub queries: usize,
    /// Reference validation attempts, including rejected references.
    pub reference_checks: usize,
    pub candidates: usize,
    pub intermediate_bytes: usize,
    pub retained_bytes: usize,
    pub output_bytes: usize,
    pub elapsed_micros: u64,
    pub evidence: EvidenceUsage,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RetrievalVerificationStatus {
    Verified,
    Stale,
    Unavailable,
    OutOfScope,
    Invalid,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RetrievalVerification {
    pub reference: RetrievalReference,
    pub status: RetrievalVerificationStatus,
    pub failure: Option<RetrievalGapReason>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RetrievalResult {
    pub workspace_root: PathBuf,
    pub scope: RetrievalScope,
    pub refresh: RetrievalRefreshDisposition,
    pub status: RetrievalStatus,
    pub stop: RetrievalStopReason,
    pub observations: Vec<RetrievalObservationSummary>,
    pub groups: Vec<RetrievalGroup>,
    pub links: Vec<RetrievalLink>,
    pub passages: Vec<RetrievalPassage>,
    pub verifications: Vec<RetrievalVerification>,
    pub gaps: Vec<RetrievalGap>,
    pub usage: RetrievalUsage,
}

impl RetrievalResult {
    /// Renders the canonical caller-visible text for this result.
    #[must_use]
    pub fn render_text(&self) -> String {
        crate::presentation::retrieval::render(self)
    }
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
            authorized_remote: Vec::new(),
            authorization_model: None,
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

    #[test]
    fn serialized_request_never_carries_remote_permission_or_cancellation() {
        let mut request = request(RetrievalAction::Discover {
            need: need("find a source-backed behavior"),
        });
        request.allow_remote = true;
        request.signal = Some(tokio_util::sync::CancellationToken::new());
        let encoded = serde_json::to_value(&request).expect("serialize typed request");
        assert!(encoded.get("allowRemote").is_none());
        assert!(encoded.get("signal").is_none());

        let decoded: RetrievalRequest =
            serde_json::from_value(encoded).expect("deserialize untrusted wire request");
        assert!(!decoded.allow_remote);
        assert!(decoded.signal.is_none());
        decoded.validate().expect("validate decoded request");
    }

    #[test]
    fn public_request_schema_omits_runtime_authority_fields() {
        let schema = schemars::schema_for!(RetrievalRequest);
        let value = serde_json::to_value(schema).expect("serialize request schema");
        let properties = value
            .pointer("/properties")
            .and_then(serde_json::Value::as_object)
            .expect("request schema properties");
        assert!(properties.contains_key("root"));
        assert!(properties.contains_key("action"));
        assert!(properties.contains_key("scope"));
        assert!(!properties.contains_key("allowRemote"));
        assert!(!properties.contains_key("signal"));
    }
}
