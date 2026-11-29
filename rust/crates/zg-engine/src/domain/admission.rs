//! Admission ledger: why a scanned path stays out of the index.
//!
//! The ledger is a diagnostic side file written next to the workspace
//! manifest. Absent results need it to distinguish "no such path" from "path
//! exists and was refused", which neither the stored file rows nor the bounded
//! scan samples can answer after the fact.
//!
//! Each indexing pass rewrites the file: one header line carrying the exact
//! per-reason totals, then one line per refused path. Entries are sorted before
//! writing, so the same corpus and scan policy always produce the same content.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{EngineError, EngineResult, utils::atomic_write};

/// Ledger file name, in the workspace storage directory next to `manifest.json`.
pub(crate) const ADMISSION_LEDGER_FILE_NAME: &str = "admission-ledger.jsonl";

/// Entries kept per ledger. A pass with more distinct refusals keeps the
/// lexicographically first paths after sorting and reports `truncated`.
pub(crate) const MAX_ADMISSION_ENTRIES: usize = 5_000;

const LEDGER_VERSION: u32 = 1;

/// Why a discovered path is not part of the index.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AdmissionReason {
    /// The workspace selection policy refused the path before classification:
    /// default ignores, ignore files, glob rules, hidden paths, or a nested
    /// repository root. Selection reports the decision, not the rule, so these
    /// causes share one reason.
    DefaultIgnored,
    /// The file is empty.
    Empty,
    /// The file exceeds the scan size limit for its format.
    TooLarge,
    /// The detected format is not indexable text.
    Unsupported,
    /// The detected format carries binary content.
    Binary,
    /// Reading the source failed after admission.
    ReadError,
}

impl AdmissionReason {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::DefaultIgnored => "default_ignored",
            Self::Empty => "empty",
            Self::TooLarge => "too_large",
            Self::Unsupported => "unsupported",
            Self::Binary => "binary",
            Self::ReadError => "read_error",
        }
    }

    /// Reasons the source scanner reports, in the order of its count fields.
    pub(crate) const SCANNER_REASONS: [Self; 4] =
        [Self::Empty, Self::TooLarge, Self::Unsupported, Self::Binary];
}

/// One persisted ledger line: a workspace-relative path, its reason, and the
/// index generation that refused it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct AdmissionEntry {
    path: String,
    reason: AdmissionReason,
    generation: String,
}

/// Persisted ledger header, also published as the manifest `admission` block.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct AdmissionSummary {
    version: u32,
    generation: String,
    cap: usize,
    /// Distinct refused paths recorded for the pass, before truncation.
    entries: usize,
    truncated: bool,
    /// Exact per-reason totals; entries beyond the cap still count here.
    counts: BTreeMap<AdmissionReason, usize>,
}

/// Per-pass admissions, collected while scanning and classifying.
pub(crate) struct AdmissionReport {
    generation: String,
    entries: Vec<(PathBuf, AdmissionReason)>,
    counts: BTreeMap<AdmissionReason, usize>,
}

impl Default for AdmissionReport {
    fn default() -> Self {
        Self::new("")
    }
}

impl AdmissionReport {
    pub(crate) fn new(generation: &str) -> Self {
        Self {
            generation: generation.to_owned(),
            entries: Vec::new(),
            counts: AdmissionReason::SCANNER_REASONS
                .into_iter()
                .map(|reason| (reason, 0))
                .collect(),
        }
    }

    /// Records a refusal that this pass enumerated, counting it.
    pub(crate) fn record(&mut self, path: &Path, reason: AdmissionReason) {
        self.account(reason, 1);
        self.record_entry(path, reason);
    }

    /// Adds refusals that were counted but not enumerated, such as scanner
    /// skips beyond its bounded sample window.
    pub(crate) fn account(&mut self, reason: AdmissionReason, count: usize) {
        *self.counts.entry(reason).or_default() += count;
    }

    /// Records one enumerated refusal without counting it again.
    pub(crate) fn record_entry(&mut self, path: &Path, reason: AdmissionReason) {
        self.entries.push((path.to_path_buf(), reason));
    }

    /// Drops read failures that a retry resolved: a file the index now holds was
    /// refused by the first pass but is not absent from the index.
    pub(crate) fn retain_unresolved_read_failures(&mut self, failed_paths: &[PathBuf]) {
        self.entries.retain(|(path, reason)| {
            *reason != AdmissionReason::ReadError || failed_paths.contains(path)
        });
        let unresolved = self
            .entries
            .iter()
            .filter(|(_, reason)| *reason == AdmissionReason::ReadError)
            .count();
        if unresolved == 0 {
            self.counts.remove(&AdmissionReason::ReadError);
        } else {
            self.counts.insert(AdmissionReason::ReadError, unresolved);
        }
    }

    /// Reason counts keyed by persisted reason names, for results that predate
    /// the ledger. The scanner's four reason keys are always present.
    pub(crate) fn skipped_counts(&self) -> BTreeMap<String, usize> {
        let mut counts = self
            .counts
            .iter()
            .map(|(reason, count)| (reason.as_str().to_owned(), *count))
            .collect::<BTreeMap<_, _>>();
        for reason in AdmissionReason::SCANNER_REASONS {
            counts.entry(reason.as_str().to_owned()).or_default();
        }
        counts
    }

    /// Writes the sorted, deduplicated, bounded ledger and returns its header.
    pub(crate) fn write(&self, path: &Path) -> EngineResult<AdmissionSummary> {
        let mut entries = self.entries.iter().collect::<Vec<_>>();
        entries.sort_unstable_by(|left, right| (&left.0, left.1).cmp(&(&right.0, right.1)));
        entries.dedup_by(|left, right| left.0 == right.0 && left.1 == right.1);
        let distinct = entries.len();
        let truncated = distinct > MAX_ADMISSION_ENTRIES;
        entries.truncate(MAX_ADMISSION_ENTRIES);
        let summary = AdmissionSummary {
            version: LEDGER_VERSION,
            generation: self.generation.clone(),
            cap: MAX_ADMISSION_ENTRIES,
            entries: distinct,
            truncated,
            counts: self.counts.clone(),
        };
        let mut bytes = serde_json::to_vec(&summary).map_err(|error| {
            EngineError::storage_failure(format!("failed to encode admission ledger: {error}"))
        })?;
        bytes.push(b'\n');
        for (entry_path, reason) in entries {
            let entry = AdmissionEntry {
                path: entry_path.to_string_lossy().into_owned(),
                reason: *reason,
                generation: self.generation.clone(),
            };
            serde_json::to_writer(&mut bytes, &entry).map_err(|error| {
                EngineError::storage_failure(format!(
                    "failed to encode admission ledger entry: {error}"
                ))
            })?;
            bytes.push(b'\n');
        }
        atomic_write(path, &bytes)?;
        Ok(summary)
    }
}

/// Reads the ledger header. A missing, truncated, or foreign ledger has no
/// summary, which leaves the manifest block absent rather than misleading.
pub(crate) fn read_admission_summary(path: &Path) -> Option<AdmissionSummary> {
    let bytes = fs::read(path).ok()?;
    let header = bytes.split(|byte| *byte == b'\n').next()?;
    let summary: AdmissionSummary = serde_json::from_slice(header).ok()?;
    (summary.version == LEDGER_VERSION).then_some(summary)
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    fn entry() -> AdmissionEntry {
        AdmissionEntry {
            path: "src/main.rs".to_owned(),
            reason: AdmissionReason::TooLarge,
            generation: "generation".to_owned(),
        }
    }

    #[test]
    fn reasons_and_entries_use_the_persisted_names() {
        assert_eq!(
            serde_json::to_string(&AdmissionReason::DefaultIgnored).expect("reason"),
            "\"default_ignored\""
        );
        assert_eq!(
            serde_json::to_value(entry()).expect("entry"),
            serde_json::json!({
                "path": "src/main.rs",
                "reason": "too_large",
                "generation": "generation",
            })
        );
        assert_eq!(
            serde_json::from_value::<AdmissionEntry>(serde_json::json!({
                "path": "src/main.rs",
                "reason": "too_large",
                "generation": "generation",
            }))
            .expect("decode entry"),
            entry()
        );
    }

    #[test]
    fn overlapping_reasons_keep_exact_counts_and_one_entry_each() {
        let mut report = AdmissionReport::new("generation");
        report.record(Path::new("b.bin"), AdmissionReason::Binary);
        report.record(Path::new("a.rs"), AdmissionReason::TooLarge);
        report.record(Path::new("a.rs"), AdmissionReason::TooLarge);
        report.record(Path::new("c.rs"), AdmissionReason::ReadError);

        assert_eq!(report.skipped_counts()["too_large"], 2);
        assert_eq!(
            report.skipped_counts(),
            BTreeMap::from([
                ("binary".to_owned(), 1),
                ("empty".to_owned(), 0),
                ("read_error".to_owned(), 1),
                ("too_large".to_owned(), 2),
                ("unsupported".to_owned(), 0),
            ])
        );

        let directory = tempdir().expect("ledger directory");
        let path = directory.path().join(ADMISSION_LEDGER_FILE_NAME);
        let summary = report.write(&path).expect("write ledger");
        assert_eq!(summary.entries, 3);
        assert!(!summary.truncated);
        assert_eq!(summary.generation, "generation");

        let lines = fs::read_to_string(&path).expect("ledger text");
        let lines = lines.lines().collect::<Vec<_>>();
        assert_eq!(lines.len(), 4);
        assert_eq!(
            serde_json::from_str::<AdmissionEntry>(lines[1]).expect("first entry"),
            AdmissionEntry {
                path: "a.rs".to_owned(),
                reason: AdmissionReason::TooLarge,
                generation: "generation".to_owned(),
            }
        );
        assert_eq!(
            serde_json::from_str::<AdmissionEntry>(lines[2])
                .expect("second entry")
                .path,
            "b.bin"
        );
        assert_eq!(
            serde_json::from_str::<AdmissionEntry>(lines[3])
                .expect("third entry")
                .path,
            "c.rs"
        );
        let summary = read_admission_summary(&path).expect("ledger summary");
        assert_eq!(summary.counts[&AdmissionReason::ReadError], 1);
    }

    #[test]
    fn ledger_keeps_the_sorted_prefix_when_truncated() {
        let mut report = AdmissionReport::new("generation");
        for ordinal in (0..=MAX_ADMISSION_ENTRIES).rev() {
            report.record(
                Path::new(&format!("file-{ordinal:05}.rs")),
                AdmissionReason::DefaultIgnored,
            );
        }
        let directory = tempdir().expect("ledger directory");
        let path = directory.path().join(ADMISSION_LEDGER_FILE_NAME);
        let summary = report.write(&path).expect("write ledger");
        assert_eq!(summary.entries, MAX_ADMISSION_ENTRIES + 1);
        assert!(summary.truncated);
        assert_eq!(
            summary.counts[&AdmissionReason::DefaultIgnored],
            MAX_ADMISSION_ENTRIES + 1
        );

        let lines = fs::read_to_string(&path).expect("ledger text");
        let lines = lines.lines().collect::<Vec<_>>();
        assert_eq!(lines.len(), MAX_ADMISSION_ENTRIES + 1);
        assert!(
            serde_json::from_str::<AdmissionEntry>(lines[1])
                .expect("first entry")
                .path
                .ends_with("file-00000.rs")
        );
        assert!(
            serde_json::from_str::<AdmissionEntry>(lines[MAX_ADMISSION_ENTRIES])
                .expect("last entry")
                .path
                .ends_with("file-04999.rs")
        );
    }

    #[test]
    fn missing_and_foreign_ledgers_have_no_summary() {
        let directory = tempdir().expect("ledger directory");
        let path = directory.path().join(ADMISSION_LEDGER_FILE_NAME);
        assert!(read_admission_summary(&path).is_none());

        let mut summary = AdmissionReport::new("generation")
            .write(&path)
            .expect("write ledger");
        summary.version = LEDGER_VERSION + 1;
        fs::write(&path, serde_json::to_string(&summary).expect("summary")).expect("rewrite");
        assert!(read_admission_summary(&path).is_none());
    }
}
