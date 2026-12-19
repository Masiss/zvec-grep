//! The four freshness observations and the single decision they feed.
//!
//! Each observation answers a different question and must keep its own
//! fail-closed answer. What was duplicated was the *decision*: four call sites in
//! `WorkspaceIndexService` each re-derived "skip", "try the no-op pass", "rebuild
//! first" or "just index" from overlapping conditions.
//!
//! Keeping the observations here and the decision pure means the rules can be
//! tested without native storage, a filesystem or a model.

/// Whether a compatible generation is published.
///
/// There is no "incompatible" variant: an unusable manifest fails closed in
/// workspace selection, before any freshness decision is taken, so it cannot
/// reach [`FreshnessEvidence::next_action`].
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) enum ManifestEvidence {
    /// No manifest, or indexing is not enabled: nothing is published yet.
    #[default]
    Missing,
    /// A compatible generation is published.
    Current,
}

/// What the clean-scan check established about the source tree.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum SourceEvidence {
    /// The clean-scan fast path made no usable comparison this run: not
    /// eligible, or no snapshot exists to compare against (including trees
    /// too large ever to seal, whose entries exceed the seal limits). The
    /// metadata plan pass is then the authoritative unchanged proof.
    #[default]
    NotArmed,
    /// The tree and storage hashes match the last published pass.
    Unchanged,
    /// A pre-pass fingerprint exists and the pass must run.
    Changed,
}

/// Whether the native index storage verified.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) enum StorageEvidence {
    /// Not opened, or the result was inconclusive: use the normal path.
    #[default]
    Even,
    /// Every collection opened and verified.
    Verified,
    /// A recognized corruption: the generation must be rebuilt.
    Unusable(String),
}

/// Whether durable work is owed before a pass could be skipped.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum PendingWork {
    /// Optimize debt or an interrupted build is on disk.
    #[default]
    Owed,
    /// Nothing durable is owed.
    Settled,
}

/// One run's four independent observations: manifest, source, storage and
/// pending work. Each field answers its own question (see the per-evidence
/// docs above); the struct only carries them side by side so the single
/// decision in [`FreshnessEvidence::next_action`] can consult each one.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct FreshnessEvidence {
    pub manifest: ManifestEvidence,
    pub source: SourceEvidence,
    pub storage: StorageEvidence,
    pub pending: PendingWork,
}

/// What the caller should do next.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Action {
    /// Nothing changed and nothing is owed: publish nothing.
    Skip,
    /// Try the read-only no-op pass, which falls through to `Pass` on its own
    /// when it cannot prove that storage and manifest agree.
    TryNoopPass,
    /// Rebuild the generation before indexing.
    RebuildThenPass,
    /// Index normally.
    Pass,
}

/// What the request itself asks for.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Request {
    pub rebuild: bool,
}

impl FreshnessEvidence {
    /// The single decision. Order matters and is the contract:
    ///
    /// 1. A recognised corruption overrides everything except an explicit
    ///    rebuild request.
    /// 2. A clean-scan hit means the last published pass already accounted for
    ///    this tree; there is nothing to publish.
    /// 3. An explicit rebuild, owed durable work or a missing manifest preclude
    ///    skipping, so the no-op pass cannot be trusted.
    /// 4. A compatible manifest with nothing owed may attempt the no-op pass,
    ///    but only when the clean-scan path is not armed: when it is, the pass
    ///    it planned (or refused) is authoritative and the no-op cannot
    ///    second-guess it. The attempt then proves the point itself.
    pub(super) fn next_action(&self, request: Request) -> Action {
        if matches!(self.storage, StorageEvidence::Unusable(_)) && !request.rebuild {
            return Action::RebuildThenPass;
        }
        if request.rebuild {
            return Action::RebuildThenPass;
        }
        let compatible = self.manifest == ManifestEvidence::Current;
        if compatible && self.source == SourceEvidence::Unchanged {
            return Action::Skip;
        }
        if compatible
            && self.pending == PendingWork::Settled
            && self.source == SourceEvidence::NotArmed
        {
            return Action::TryNoopPass;
        }
        Action::Pass
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn current() -> FreshnessEvidence {
        FreshnessEvidence {
            manifest: ManifestEvidence::Current,
            source: SourceEvidence::NotArmed,
            storage: StorageEvidence::Verified,
            pending: PendingWork::Settled,
        }
    }

    #[test]
    fn corrupt_storage_rebuilds_unless_the_request_asked_for_a_rebuild() {
        let mut freshness = current();
        freshness.storage = StorageEvidence::Unusable("bad header".to_owned());
        assert_eq!(
            freshness.next_action(Request { rebuild: false }),
            Action::RebuildThenPass
        );
        assert_eq!(
            freshness.next_action(Request { rebuild: true }),
            Action::RebuildThenPass
        );
    }

    #[test]
    fn a_clean_scan_hit_skips_only_with_a_current_manifest() {
        let mut freshness = current();
        freshness.source = SourceEvidence::Unchanged;
        assert_eq!(
            freshness.next_action(Request { rebuild: false }),
            Action::Skip
        );

        freshness.manifest = ManifestEvidence::Missing;
        assert_eq!(
            freshness.next_action(Request { rebuild: false }),
            Action::Pass
        );
    }

    #[test]
    fn owed_work_precludes_the_no_op_pass() {
        let mut freshness = current();
        freshness.pending = PendingWork::Owed;
        assert_eq!(
            freshness.next_action(Request { rebuild: false }),
            Action::Pass
        );
    }

    #[test]
    fn a_compared_and_changed_clean_scan_keeps_the_no_op_pass_out_of_it() {
        let mut freshness = current();
        freshness.source = SourceEvidence::Changed;
        assert_eq!(
            freshness.next_action(Request { rebuild: false }),
            Action::Pass,
            "a compared-and-changed clean scan owns the decision"
        );
    }

    #[test]
    fn a_settled_current_manifest_may_attempt_the_no_op_pass() {
        assert_eq!(
            current().next_action(Request { rebuild: false }),
            Action::TryNoopPass
        );
    }

    #[test]
    fn a_rebuild_request_never_takes_the_cheap_paths() {
        assert_eq!(
            current().next_action(Request { rebuild: true }),
            Action::RebuildThenPass
        );
    }

    /// The whole decision as a table over the four evidences. Each row pins
    /// one evidence answering only its own question: a verified storage
    /// never substitutes for a manifest, a clean-scan hit never substitutes
    /// for verified storage, and settled pending work never substitutes for
    /// an unchanged source.
    #[test]
    fn decision_table() {
        use ManifestEvidence::{Current, Missing};
        use PendingWork::{Owed, Settled};
        use SourceEvidence::{Changed, NotArmed, Unchanged};
        use StorageEvidence::{Even, Unusable, Verified};

        let cases: [(&str, FreshnessEvidence, bool, Action); 12] = [
            (
                "verified storage does not prove a manifest exists",
                FreshnessEvidence {
                    manifest: Missing,
                    source: NotArmed,
                    storage: Verified,
                    pending: Settled,
                },
                false,
                Action::Pass,
            ),
            (
                "a clean-scan hit does not prove the manifest is current",
                FreshnessEvidence {
                    manifest: Missing,
                    source: Unchanged,
                    storage: Verified,
                    pending: Settled,
                },
                false,
                Action::Pass,
            ),
            (
                "a clean-scan hit skips even with work owed and storage unverified",
                FreshnessEvidence {
                    manifest: Current,
                    source: Unchanged,
                    storage: Even,
                    pending: Owed,
                },
                false,
                Action::Skip,
            ),
            (
                "recognized corruption overrides a clean-scan hit",
                FreshnessEvidence {
                    manifest: Current,
                    source: Unchanged,
                    storage: Unusable("bad header".to_owned()),
                    pending: Settled,
                },
                false,
                Action::RebuildThenPass,
            ),
            (
                "a changed source never attempts the no-op pass",
                FreshnessEvidence {
                    manifest: Current,
                    source: Changed,
                    storage: Verified,
                    pending: Settled,
                },
                false,
                Action::Pass,
            ),
            (
                "current, settled and not armed may attempt the no-op pass",
                FreshnessEvidence {
                    manifest: Current,
                    source: NotArmed,
                    storage: Verified,
                    pending: Settled,
                },
                false,
                Action::TryNoopPass,
            ),
            (
                "unverified storage does not block the no-op attempt itself",
                FreshnessEvidence {
                    manifest: Current,
                    source: NotArmed,
                    storage: Even,
                    pending: Settled,
                },
                false,
                Action::TryNoopPass,
            ),
            (
                "owed work blocks the no-op pass, not the decision to rebuild",
                FreshnessEvidence {
                    manifest: Current,
                    source: NotArmed,
                    storage: Verified,
                    pending: Owed,
                },
                false,
                Action::Pass,
            ),
            (
                "corruption rebuilds even when work is owed",
                FreshnessEvidence {
                    manifest: Current,
                    source: NotArmed,
                    storage: Unusable("bad header".to_owned()),
                    pending: Owed,
                },
                false,
                Action::RebuildThenPass,
            ),
            (
                "an explicit rebuild overrides a clean-scan hit",
                FreshnessEvidence {
                    manifest: Current,
                    source: Unchanged,
                    storage: Verified,
                    pending: Settled,
                },
                true,
                Action::RebuildThenPass,
            ),
            (
                "nothing current, nothing proven: plain pass",
                FreshnessEvidence {
                    manifest: Missing,
                    source: Changed,
                    storage: Even,
                    pending: Owed,
                },
                false,
                Action::Pass,
            ),
            (
                "corruption rebuilds even when the source changed",
                FreshnessEvidence {
                    manifest: Current,
                    source: Changed,
                    storage: Unusable("bad header".to_owned()),
                    pending: Settled,
                },
                false,
                Action::RebuildThenPass,
            ),
        ];
        for (name, evidence, rebuild, expected) in cases {
            assert_eq!(
                evidence.next_action(Request { rebuild }),
                expected,
                "{name} (rebuild={rebuild})"
            );
        }
    }

    #[test]
    fn a_missing_manifest_never_attempts_the_no_op_pass() {
        let mut freshness = current();
        freshness.manifest = ManifestEvidence::Missing;
        assert_eq!(
            freshness.next_action(Request { rebuild: false }),
            Action::Pass
        );
    }
}
