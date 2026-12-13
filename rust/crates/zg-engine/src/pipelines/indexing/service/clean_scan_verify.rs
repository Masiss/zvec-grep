use std::path::Path;

use tokio_util::sync::CancellationToken;

use crate::{
    EngineError,
    api::index::IndexOptions,
    domain::{Workspace, WorkspaceLayout},
    pipelines::indexing::clean_scan,
    pipelines::indexing::freshness::SourceEvidence,
};

/// What the clean-scan check contributes to one indexing run.
///
/// The three values were an anonymous tuple before, which made the call sites
/// read as `let Some((a, b, c)) = ...` with no way to tell which flag was which.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct CleanScanPlan {
    /// Whether the clean-scan fast path may be trusted for this run.
    pub(super) eligible: bool,
    /// Source fingerprint taken before the pass, when one could be taken.
    pub(super) source_before_index: Option<String>,
    /// Whether a pre-pass fingerprint was attempted at all.
    pub(super) source_checked: bool,
    /// The check proved the tree and storage are unchanged.
    pub(super) hit: bool,
}

impl CleanScanPlan {
    /// The state used when stored storage was unusable: no clean-scan trust.
    pub(super) const fn unusable_storage() -> Self {
        Self {
            eligible: false,
            source_before_index: None,
            source_checked: false,
            hit: false,
        }
    }

    /// The observation this plan contributes to the freshness decision.
    pub(super) fn source_evidence(&self) -> SourceEvidence {
        if self.hit {
            SourceEvidence::Unchanged
        } else if !self.eligible || !self.source_checked {
            // No snapshot was compared: either the fast path is not armed, or
            // no seal exists to compare against. Trees larger than the seal
            // limits can never produce a snapshot, so treating them as
            // "armed but uncompared" would permanently disable the read-only
            // no-op pass and force a full read-write pass on every refresh of
            // an unchanged tree. The no-op plan pass proves the same statement
            // from stored snapshots instead.
            SourceEvidence::NotArmed
        } else {
            SourceEvidence::Changed
        }
    }
}

pub(super) fn verify_clean_scan_before_index(
    source_root: &Path,
    layout: &WorkspaceLayout,
    existing: Option<&Workspace>,
    options: &IndexOptions,
) -> Result<Option<CleanScanPlan>, EngineError> {
    let result = begin_clean_scan(source_root, layout, existing, options)?;
    let Some(result) = result else {
        if options
            .signal
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(EngineError::cancelled(
                "indexing was cancelled during clean-scan verification",
            ));
        }
        return Ok(None);
    };
    if options
        .signal
        .as_ref()
        .is_some_and(CancellationToken::is_cancelled)
    {
        clean_scan::invalidate(layout.storage_dir());
        return Err(EngineError::cancelled(
            "indexing was cancelled during clean-scan verification",
        ));
    }
    Ok(Some(result))
}

pub(super) fn clean_scan_source_before_pipeline(
    source_root: &Path,
    layout: &WorkspaceLayout,
    eligible: bool,
    rebuilding: bool,
    source_checked: bool,
    source_before_index: Option<&str>,
    options: &IndexOptions,
) -> Result<Option<String>, EngineError> {
    if !eligible || rebuilding || source_checked && source_before_index.is_none() {
        return Ok(None);
    }
    match clean_scan::source_fingerprint(
        source_root,
        layout.storage_dir(),
        options.signal.as_ref(),
    )? {
        Some(current) if source_before_index.is_none_or(|before| before == current) => {
            Ok(Some(current))
        }
        _ => Ok(None),
    }
}

pub(super) fn begin_clean_scan(
    source_root: &Path,
    layout: &WorkspaceLayout,
    existing: Option<&Workspace>,
    options: &IndexOptions,
) -> Result<Option<CleanScanPlan>, EngineError> {
    let home = layout.storage_dir();
    if options
        .signal
        .as_ref()
        .is_some_and(CancellationToken::is_cancelled)
    {
        clean_scan::invalidate(home);
        return Err(EngineError::cancelled(
            "indexing was cancelled before clean-scan verification",
        ));
    }
    let eligibility = clean_scan::eligible(options);
    if !eligibility.eligible {
        tracing::debug!(
            reason = ?eligibility.reason,
            "clean-scan fast path not eligible for this run"
        );
    }
    let eligible = eligibility.eligible
        && existing.is_none_or(|workspace| !workspace.scan().follow_symlinks());
    let mut source_before = None;
    let mut source_checked = false;
    // A previous writer can leave a build journal without invalidating this optional hint.
    if eligible
        && let Some(workspace) = existing.filter(|workspace| workspace.index_enabled())
        && matches!(layout.has_build_record(), Ok(false))
    {
        match clean_scan::check(
            home,
            source_root,
            workspace.layout().index_dir(),
            workspace,
            options,
            options.signal.as_ref(),
        ) {
            Ok(clean_scan::CheckResult::Hit) => {
                // A hit leaves the cache in place: the caller skips the pass, and
                // the next run must be able to hit again.
                return Ok(Some(CleanScanPlan {
                    eligible,
                    source_before_index: None,
                    source_checked: false,
                    hit: true,
                }));
            }
            Ok(clean_scan::CheckResult::MissBeforeSource) => {}
            Ok(clean_scan::CheckResult::MissAfterSource(source)) => {
                source_checked = true;
                source_before = source;
            }
            Err(error) => {
                clean_scan::invalidate(home);
                return Err(error);
            }
        }
    }
    // Invalidate before recovery or any possible in-place write.
    clean_scan::invalidate(home);
    Ok(Some(CleanScanPlan {
        eligible,
        source_before_index: source_before,
        source_checked,
        hit: false,
    }))
}
