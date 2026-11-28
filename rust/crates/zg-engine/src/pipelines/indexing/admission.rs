//! Scan-time admission evidence for paths the workspace selection policy refuses.
//!
//! The native scanner reports only files it read (and bounded samples of files it
//! skipped), so ignored and rule-filtered paths would otherwise vanish without a
//! trace. This wrapper observes the selection decisions the scanner already makes
//! and records the refused paths; it never changes them.

use std::{
    fmt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use zg_host_native::{HostError, PathPolicy};

use crate::domain::{AdmissionReason, FileFormat, ScanRules};

/// Records refusals made by one scan pass's selection policy.
#[derive(Debug)]
pub(super) struct AdmissionProbe {
    root: PathBuf,
    scan: ScanRules,
    rejected: Mutex<Vec<(PathBuf, AdmissionReason)>>,
}

impl AdmissionProbe {
    pub(super) fn new(root: &Path, scan: &ScanRules) -> Arc<Self> {
        Arc::new(Self {
            root: root.to_path_buf(),
            scan: scan.clone(),
            rejected: Mutex::new(Vec::new()),
        })
    }

    /// Replaces a scan root's policy with one that records refusals.
    pub(super) fn wrap(self: &Arc<Self>, policy: Arc<dyn PathPolicy>) -> Arc<dyn PathPolicy> {
        Arc::new(RecordingPolicy {
            probe: Arc::clone(self),
            policy,
        })
    }

    /// Workspace-relative refused paths, sorted and deduplicated.
    pub(super) fn take(&self) -> Vec<(PathBuf, AdmissionReason)> {
        let mut rejected = std::mem::take(
            &mut *self
                .rejected
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        rejected.sort_unstable();
        rejected.dedup();
        rejected
    }

    fn record(&self, path: &Path, directory: bool) {
        let relative = path.strip_prefix(&self.root).unwrap_or(path);
        let reason = if directory || !self.format_excluded(relative) {
            AdmissionReason::DefaultIgnored
        } else {
            AdmissionReason::Unsupported
        };
        self.rejected
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((relative.to_path_buf(), reason));
    }

    /// Mirrors the format half of the selection rules; every other refusal is a
    /// rule exclusion that selection does not attribute to a single rule.
    fn format_excluded(&self, relative: &Path) -> bool {
        let included = self.scan.included_formats();
        let excluded = self.scan.excluded_formats();
        if included.is_empty() && excluded.is_empty() {
            return false;
        }
        let formats = FileFormat::from_file_name(relative.file_name().unwrap_or_default());
        formats.iter().any(|format| excluded.contains(format))
            || (!included.is_empty() && !formats.iter().any(|format| included.contains(format)))
    }
}

struct RecordingPolicy {
    probe: Arc<AdmissionProbe>,
    policy: Arc<dyn PathPolicy>,
}

impl fmt::Debug for RecordingPolicy {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RecordingPolicy")
            .field("policy", &self.policy)
            .finish_non_exhaustive()
    }
}

impl PathPolicy for RecordingPolicy {
    fn includes_file(&self, absolute_path: &Path) -> Result<bool, HostError> {
        let included = self.policy.includes_file(absolute_path)?;
        if !included {
            self.probe.record(absolute_path, false);
        }
        Ok(included)
    }

    fn can_descend(&self, absolute_path: &Path) -> Result<bool, HostError> {
        let allowed = self.policy.can_descend(absolute_path)?;
        if !allowed {
            self.probe.record(absolute_path, true);
        }
        Ok(allowed)
    }

    fn control_file_changed(&self, absolute_path: &Path) -> Result<Option<PathBuf>, HostError> {
        self.policy.control_file_changed(absolute_path)
    }

    fn control_paths(&self) -> Vec<PathBuf> {
        self.policy.control_paths()
    }

    fn invalidate(&self) -> Result<(), HostError> {
        self.policy.invalidate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zg_host_native::{AllowAllPaths, RootSpec, ScanRequest, TaskControl, WorkspaceScannerPort};

    use crate::domain::GlobRule;

    async fn scan_admissions(root: &Path, scan: &ScanRules, relative: &str) -> (bool, Vec<(PathBuf, AdmissionReason)>) {
        let probe = AdmissionProbe::new(root, scan);
        let policy = Arc::new(crate::file_selection::ScanPolicy::new(root, scan).expect("policy"));
        let mut spec = RootSpec::new(root.to_path_buf(), probe.wrap(policy));
        spec.follow = scan.follow_symlinks();
        spec.max_depth = scan.max_depth();
        spec.max_file_size_bytes = scan.max_file_size_bytes();
        let snapshot = zg_host_native::NativeScanner::default()
            .discover(
                &ScanRequest {
                    roots: vec![spec],
                    scope_paths: Vec::new(),
                },
                &TaskControl::default(),
            )
            .await
            .expect("scan");
        let admitted = snapshot
            .files
            .iter()
            .any(|file| file.relative_path == Path::new(relative));
        (admitted, probe.take())
    }

    #[tokio::test]
    async fn ignored_and_format_filtered_paths_are_recorded_with_their_reason() {
        let directory = tempfile::tempdir().expect("workspace");
        let root = directory.path();
        std::fs::create_dir_all(root.join("src")).expect("source directory");
        std::fs::create_dir_all(root.join("target")).expect("ignored directory");
        std::fs::write(root.join("src/main.rs"), "fn main() {}\n").expect("source");
        std::fs::write(root.join("src/notes.md"), "# notes\n").expect("document");
        std::fs::write(root.join("target/generated.rs"), "fn generated() {}\n").expect("ignored");
        std::fs::write(root.join(".hidden.rs"), "fn hidden() {}\n").expect("hidden");

        let scan = ScanRules::new(
            vec![GlobRule::from("!src/notes.md")],
            Vec::new(),
            Vec::new(),
            false,
            false,
            None,
            None,
            true,
            Vec::new(),
            true,
        )
        .expect("scan rules");
        let (is_admitted, rejected) = scan_admissions(root, &scan, "src/main.rs").await;
        assert!(is_admitted);
        assert_eq!(
            rejected,
            vec![
                (PathBuf::from(".hidden.rs"), AdmissionReason::DefaultIgnored),
                (
                    PathBuf::from("src/notes.md"),
                    AdmissionReason::DefaultIgnored
                ),
                (
                    PathBuf::from("target"),
                    AdmissionReason::DefaultIgnored
                ),
            ]
        );

        let scan = ScanRules::new(
            Vec::new(),
            Vec::new(),
            vec![FileFormat::Rust],
            false,
            false,
            None,
            None,
            true,
            Vec::new(),
            true,
        )
        .expect("scan rules");
        let (is_admitted, rejected) = scan_admissions(root, &scan, "src/notes.md").await;
        assert!(is_admitted);
        assert_eq!(
            rejected,
            vec![
                (
                    PathBuf::from(".hidden.rs"),
                    AdmissionReason::Unsupported
                ),
                (PathBuf::from("src/main.rs"), AdmissionReason::Unsupported),
                (
                    PathBuf::from("target"),
                    AdmissionReason::DefaultIgnored
                ),
            ]
        );
    }

    #[test]
    fn allow_all_paths_probe_records_nothing() {
        let probe = AdmissionProbe::new(Path::new("/workspace"), &ScanRules::default());
        let policy = probe.wrap(Arc::new(AllowAllPaths));
        assert!(
            policy
                .includes_file(Path::new("/workspace/a.rs"))
                .expect("allow files")
        );
        assert!(
            policy
                .can_descend(Path::new("/workspace/src"))
                .expect("allow directories")
        );
        assert!(probe.take().is_empty());
    }
}
