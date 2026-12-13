//! Index API progress (extracted from api/index.rs inline module).

    use std::{
        fmt,
        sync::{Arc, Mutex},
    };

    use serde::{Deserialize, Serialize};

    // These detail values identify lifecycle steps across producers and renderers.
    // Keep their wire values stable; renderers choose the user-facing labels.
    /// Detail identifying index storage optimization.
    pub const DETAIL_FINALIZING_INDEX: &str = "finalizing index";
    /// Detail identifying storage cleanup and manifest publication.
    pub const DETAIL_SAVING_INDEX: &str = "saving index";
    /// Detail identifying successful index completion.
    pub const DETAIL_INDEXING_COMPLETE: &str = "indexing complete";

    /// Thread-safe callback used by the in-process indexing API.
    #[derive(Clone)]
    pub struct IndexProgressReporter(Arc<dyn Fn(IndexProgress) + Send + Sync + 'static>);

    impl IndexProgressReporter {
        #[must_use]
        pub fn new(reporter: impl Fn(IndexProgress) + Send + Sync + 'static) -> Self {
            Self(Arc::new(reporter))
        }

        /// Keeps model preparation visible until ready, then restores indexing progress.
        /// Apply before transport snapshot coalescing so a missed ready event cannot
        /// leave a remote display stuck in the downloading phase.
        #[must_use]
        pub fn prioritize_model_progress(self) -> Self {
            let state = Mutex::new((false, None::<IndexProgress>));
            Self::new(move |progress| {
                // Serialize delivery with state changes across concurrent producers.
                let mut state = crate::utils::lock_mutex(&state);
                let model_stage = progress.embedding.as_ref().and_then(|value| value.stage);
                match model_stage {
                    Some(IndexEmbeddingStage::Preparing | IndexEmbeddingStage::Downloading) => {
                        state.0 = true;
                    }
                    Some(IndexEmbeddingStage::Ready) => {
                        state.0 = false;
                        self.report(state.1.take().unwrap_or(progress));
                        return;
                    }
                    _ if matches!(
                        progress.phase,
                        IndexProgressPhase::Finalizing | IndexProgressPhase::Done
                    ) =>
                    {
                        state.0 = false;
                        state.1 = None;
                    }
                    None if progress.phase == IndexProgressPhase::Indexing => {
                        state.1 = Some(progress.clone());
                        if state.0 {
                            return;
                        }
                    }
                    _ => {}
                }
                self.report(progress);
            })
        }

        /// Publishes one progress snapshot to the configured observer.
        pub fn report(&self, progress: IndexProgress) {
            (self.0)(progress);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn model_progress_suppresses_interleaved_indexing_and_restores_latest_counts() {
            let events = Arc::new(Mutex::new(Vec::new()));
            let captured = events.clone();
            let reporter = IndexProgressReporter::new(move |event| {
                captured.lock().expect("progress events lock").push(event);
            })
            .prioritize_model_progress();
            let indexing = IndexProgress {
                phase: IndexProgressPhase::Indexing,
                files_total: Some(10),
                files_indexed: Some(0),
                files_failed: Some(0),
                detail: None,
                embedding: None,
            };
            let model = |stage| IndexProgress {
                embedding: Some(IndexEmbeddingProgress {
                    stage: Some(stage),
                    ..Default::default()
                }),
                ..indexing.clone()
            };
            let preparing = model(IndexEmbeddingStage::Preparing);
            let downloading = model(IndexEmbeddingStage::Downloading);
            let latest = IndexProgress {
                files_indexed: Some(3),
                ..indexing.clone()
            };
            reporter.report(indexing.clone());
            reporter.report(preparing.clone());
            reporter.report(downloading.clone());
            reporter.report(latest.clone());
            assert_eq!(
                *events.lock().expect("progress events lock"),
                [indexing.clone(), preparing.clone(), downloading.clone()]
            );
            reporter.report(model(IndexEmbeddingStage::Ready));
            let next = IndexProgress {
                files_indexed: Some(4),
                ..indexing.clone()
            };
            reporter.report(next.clone());
            assert_eq!(
                *events.lock().expect("progress events lock"),
                [
                    indexing.clone(),
                    preparing.clone(),
                    downloading,
                    latest.clone(),
                    next
                ]
            );
            // Finalization must escape model-priority mode even if no Ready event arrived.
            reporter.report(preparing);
            reporter.report(latest);
            let finalizing = IndexProgress {
                phase: IndexProgressPhase::Finalizing,
                files_indexed: Some(10),
                ..indexing
            };
            let done = IndexProgress {
                phase: IndexProgressPhase::Done,
                ..finalizing.clone()
            };
            reporter.report(finalizing.clone());
            reporter.report(done.clone());
            let events = events.lock().expect("progress events lock");
            assert_eq!(events[events.len() - 2..], [finalizing, done]);
            assert_eq!(
                serde_json::to_value(IndexProgressPhase::Finalizing).expect("phase serializes"),
                "finalizing"
            );
        }
    }

    impl fmt::Debug for IndexProgressReporter {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("IndexProgressReporter(..)")
        }
    }

    impl PartialEq for IndexProgressReporter {
        fn eq(&self, other: &Self) -> bool {
            Arc::ptr_eq(&self.0, &other.0)
        }
    }

    impl Eq for IndexProgressReporter {}

    #[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum IndexProgressPhase {
        Scanning,
        Indexing,
        Finalizing,
        Done,
    }

    #[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum IndexEmbeddingStage {
        Preparing,
        Downloading,
        Ready,
        Warning,
    }

    #[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
    pub struct IndexEmbeddingProgress {
        pub concurrency: Option<usize>,
        pub max_concurrency: Option<usize>,
        pub retryable_failures: Option<usize>,
        pub stage: Option<IndexEmbeddingStage>,
        pub model: Option<String>,
        pub downloaded_bytes: Option<u64>,
        pub total_bytes: Option<u64>,
        pub message: Option<String>,
    }

    #[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
    pub struct IndexProgress {
        pub phase: IndexProgressPhase,
        pub files_total: Option<usize>,
        pub files_indexed: Option<usize>,
        pub files_failed: Option<usize>,
        pub detail: Option<String>,
        pub embedding: Option<IndexEmbeddingProgress>,
    }

    impl IndexProgress {
        /// Starts a report for `phase`. Every other field is absent until set, so
        /// a producer never has to spell out the fields it has nothing to say
        /// about, and a consumer can tell "unknown" from "zero".
        #[must_use]
        pub fn phase(phase: IndexProgressPhase) -> Self {
            Self {
                phase,
                files_total: None,
                files_indexed: None,
                files_failed: None,
                detail: None,
                embedding: None,
            }
        }

        #[must_use]
        pub fn files(mut self, total: usize, indexed: usize, failed: usize) -> Self {
            self.files_total = Some(total);
            self.files_indexed = Some(indexed);
            self.files_failed = Some(failed);
            self
        }

        #[must_use]
        pub fn detail(mut self, detail: impl Into<String>) -> Self {
            self.detail = Some(detail.into());
            self
        }

        #[must_use]
        pub fn embedding(mut self, embedding: IndexEmbeddingProgress) -> Self {
            self.embedding = Some(embedding);
            self
        }
    }
