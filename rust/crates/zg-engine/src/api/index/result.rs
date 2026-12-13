//! Index API result (extracted from api/index.rs inline module).

    use std::path::PathBuf;

    use serde::{Deserialize, Serialize};

    #[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
    pub struct IndexResult {
        pub files_scanned: usize,
        pub files_added: usize,
        pub files_modified: usize,
        pub files_pending: usize,
        pub files_deleted: usize,
        pub files_unchanged: usize,
        pub files_failed: usize,
        /// Files that could not be indexed; successful files remain published.
        #[serde(default)]
        pub failed_files: Vec<crate::api::info::result::FailedFile>,
        pub entities_created: usize,
        pub duration_micros: u64,
        pub timings: Vec<TimingEntry>,
        /// Value gauges from the same run; see [`CounterEntry`].
        #[serde(default)]
        pub counters: Vec<CounterEntry>,
        pub skipped: Vec<SkippedFile>,
        /// Full skip counts, independent of the bounded diagnostic samples.
        #[serde(default)]
        pub skipped_counts: std::collections::BTreeMap<String, usize>,
    }

    #[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
    pub struct SkippedFile {
        pub path: PathBuf,
        pub reason: SkippedFileReason,
        pub size_bytes: Option<u64>,
        pub limit_bytes: Option<u64>,
    }

    #[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SkippedFileReason {
        Empty,
        TooLarge,
        Unsupported,
        Binary,
    }

    #[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
    pub struct TimingEntry {
        pub name: String,
        pub duration_micros: u64,
        /// Aggregated sample/item count for the timed stage.
        pub count: Option<u64>,
    }

    /// A measured value rather than a duration: bytes, entities, capacities,
    /// or an outcome encoded as a number. Kept in its own array so consumers do
    /// not have to infer the unit from the entry name.
    #[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
    pub struct CounterEntry {
        pub name: String,
        pub value: u64,
    }
