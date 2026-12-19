//! Embedding batch planning and execution for indexing: dedup planning,
//! shared-batch embedding with per-file fallback, and error text.
//! Split from `prepare.rs`; preparation itself stays there.

use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use futures_util::{StreamExt, stream::FuturesUnordered};
use tokio_util::sync::CancellationToken;

use crate::{
    api::index::progress::IndexProgressReporter,
    domain::{Content, model::EmbeddingResult},
    models::ModelError,
};

use super::super::embedding_control::report_embedding_progress;
use super::super::embedding_control::{EmbeddingScheduler, embed_with_retry};
use super::super::execution::IndexEmbeddingRuntime;
use super::describe_files;
use super::{EMBEDDING_FINGERPRINT_VERSION, PreparedFile, PreparedFragment};

pub(in crate::pipelines::indexing) fn embedding_dedup_enabled() -> bool {
    !std::env::var("ZVEC_GREP_DISABLE_EMBEDDING_DEDUP").is_ok_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes"
        )
    })
}

pub(in crate::pipelines::indexing) struct EmbeddingBatchOutcome {
    pub(in super::super) outcomes: Vec<EmbeddedFileOutcome>,
    pub(in super::super) duration: Duration,
    pub(in super::super) requests: usize,
    pub(in super::super) unique_inputs: usize,
    pub(in super::super) cross_file_duplicates: usize,
}

#[derive(Default)]
pub(in crate::pipelines::indexing) struct EmbeddingDedup {
    /// Unique effective embedding inputs in first-seen order.
    pub(in super::super) contents: Vec<Vec<crate::domain::Content>>,
    /// For each pending fragment in input order, the index into `contents`.
    pub(in super::super) positions: Vec<usize>,
    pub(in super::super) requested: usize,
    pub(in super::super) cross_file_duplicates: usize,
}

#[derive(Clone, Hash, Eq, PartialEq)]
pub(in crate::pipelines::indexing) enum EmbeddingInputKey {
    /// Complete persisted embedding-function identity + effective input.
    Verified(Arc<str>, String),
    /// Backend cannot prove a cross-run identity, but identical effective
    /// inputs within this pass may still share one inference result. This key
    /// is never written to a sidecar.
    SamePass(Arc<str>, String),
    Unverified(usize),
}

/// Plans one embedding batch for both fresh and incremental runs: pending
/// fragments' inputs are materialized from their owning entities (the only
/// copies made), deduplicated by model+fingerprint/content identity. No
/// fragment-owned text exists to move or restore, so error fallback simply
/// re-materializes per file.
pub(in crate::pipelines::indexing) fn plan_embedding_batch(
    files: &[PreparedFile],
) -> Result<EmbeddingDedup, ModelError> {
    let mut plan = EmbeddingDedup::default();
    // key -> (unique-content index, first file that requested it)
    let mut indices: HashMap<EmbeddingInputKey, (usize, usize)> = HashMap::new();
    let mut unverified = 0_usize;
    let dedup_enabled = embedding_dedup_enabled();
    for (file_index, file) in files.iter().enumerate() {
        for fragment in file.fragments.iter() {
            if fragment.reusable_vector.is_some() {
                continue;
            }
            plan.requested += 1;
            let contents = file
                .fragment_embedding_contents(fragment)
                .map_err(|error| {
                    ModelError::internal(format!(
                        "materialize embedding input for {}: {error}",
                        fragment.model
                    ))
                    .shared()
                })?;
            let key = embedding_input_key(fragment, &contents, dedup_enabled, &mut unverified);
            let index = if let Some(&(index, first_file)) = indices.get(&key) {
                if first_file != file_index {
                    plan.cross_file_duplicates += 1;
                }
                index
            } else {
                let index = plan.contents.len();
                plan.contents.push(contents);
                indices.insert(key, (index, file_index));
                index
            };
            plan.positions.push(index);
        }
    }
    Ok(plan)
}

pub(in crate::pipelines::indexing) fn embedding_input_key(
    fragment: &PreparedFragment,
    contents: &[Content],
    dedup_enabled: bool,
    unverified: &mut usize,
) -> EmbeddingInputKey {
    if !dedup_enabled {
        *unverified += 1;
        return EmbeddingInputKey::Unverified(*unverified);
    }
    if !fragment.embedding_fingerprint.is_empty() {
        return EmbeddingInputKey::Verified(
            Arc::clone(&fragment.model),
            fragment.embedding_fingerprint.clone(),
        );
    }
    // Same-pass dedup does not authorize persisted reuse. Hashing each part's
    // own fingerprint avoids serializing the content.
    let fingerprints: Vec<[u8; 32]> = contents.iter().map(|part| part.fingerprint()).collect();
    let version = EMBEDDING_FINGERPRINT_VERSION.to_le_bytes();
    let count = (fingerprints.len() as u64).to_le_bytes();
    let mut parts: Vec<&[u8]> = Vec::with_capacity(2 + fingerprints.len());
    parts.push(&version);
    parts.push(&count);
    parts.extend(
        fingerprints
            .iter()
            .map(|fingerprint| fingerprint.as_slice()),
    );
    EmbeddingInputKey::SamePass(
        Arc::clone(&fragment.model),
        hex::encode(crate::utils::sha256_parts(parts)),
    )
}

pub(in crate::pipelines::indexing) enum EmbeddedFileOutcome {
    Success {
        file: PreparedFile,
        vectors: Vec<Vec<f32>>,
    },
    Failed {
        file: PreparedFile,
        reason: String,
    },
}

pub(in crate::pipelines::indexing) async fn embed_single_prepared_file(
    file: PreparedFile,
    model: &Arc<dyn IndexEmbeddingRuntime>,
    signal: Option<CancellationToken>,
    progress: Option<IndexProgressReporter>,
    scheduler: &EmbeddingScheduler,
    started: Instant,
) -> Result<EmbeddingBatchOutcome, ModelError> {
    let (outcome, requests, unique_inputs) =
        match embed_file(&file, model, scheduler, signal.as_ref(), progress.clone()).await {
            Ok(result) => (
                EmbeddedFileOutcome::Success {
                    file,
                    vectors: result.embedding.vectors,
                },
                result.requests,
                result.unique_inputs,
            ),
            Err(error) if error.should_fail_fast() => return Err(error),
            Err(error) => (
                EmbeddedFileOutcome::Failed {
                    file,
                    reason: model_error_text(&error),
                },
                0,
                0,
            ),
        };
    Ok(EmbeddingBatchOutcome {
        outcomes: vec![outcome],
        duration: started.elapsed(),
        requests,
        unique_inputs,
        cross_file_duplicates: 0,
    })
}

pub(in crate::pipelines::indexing) async fn embed_prepared_files_owned(
    files: Vec<PreparedFile>,
    model: Arc<dyn IndexEmbeddingRuntime>,
    signal: Option<CancellationToken>,
    progress: Option<IndexProgressReporter>,
    scheduler: Arc<EmbeddingScheduler>,
    fresh_build: bool,
) -> Result<EmbeddingBatchOutcome, ModelError> {
    embed_prepared_files(files, model, signal, progress, scheduler, fresh_build).await
}

pub(in crate::pipelines::indexing) async fn embed_prepared_files(
    files: Vec<PreparedFile>,
    model: Arc<dyn IndexEmbeddingRuntime>,
    signal: Option<CancellationToken>,
    progress: Option<IndexProgressReporter>,
    scheduler: Arc<EmbeddingScheduler>,
    fresh_build: bool,
) -> Result<EmbeddingBatchOutcome, ModelError> {
    let started = Instant::now();
    if files.len() == 1
        && files[0].pending_embedding_count() > model.info().model().max_batch_size()
    {
        let file = files.into_iter().next().expect("one prepared file");
        return embed_single_prepared_file(file, &model, signal, progress, &scheduler, started)
            .await;
    }
    let plan = plan_embedding_batch(&files)?;
    let EmbeddingDedup {
        contents,
        positions,
        requested,
        cross_file_duplicates,
    } = plan;
    let unique_inputs = contents.len();
    report_embedding_progress(progress.as_ref(), &scheduler, describe_files(&files));
    let result = embed_with_retry(
        &*model,
        &contents,
        &scheduler,
        signal.as_ref(),
        progress.clone(),
    )
    .await;
    let outcomes = match result {
        Ok(embedding) => split_embedding(
            files,
            &positions,
            unique_inputs,
            requested,
            embedding,
            fresh_build,
        ),
        Err(error) if error.should_fail_fast() => return Err(error),
        Err(_) => {
            // Inputs were materialized into the plan only; fragments still
            // hold no text copies, so per-file fallback re-materializes
            // from entities with nothing to restore.
            drop(contents);
            let mut outcomes = Vec::with_capacity(files.len());
            let mut fallback_requests = 0;
            let mut fallback_unique = 0;
            for file in files {
                match embed_file(
                    &file,
                    &*model,
                    &scheduler,
                    signal.as_ref(),
                    progress.clone(),
                )
                .await
                {
                    Ok(result) => {
                        fallback_requests += result.requests;
                        fallback_unique += result.unique_inputs;
                        outcomes.push(EmbeddedFileOutcome::Success {
                            file,
                            vectors: result.embedding.vectors,
                        });
                    }
                    Err(error) if error.should_fail_fast() => return Err(error),
                    Err(error) => outcomes.push(EmbeddedFileOutcome::Failed {
                        file,
                        reason: model_error_text(&error),
                    }),
                }
            }
            return Ok(EmbeddingBatchOutcome {
                outcomes,
                duration: started.elapsed(),
                requests: fallback_requests,
                unique_inputs: fallback_unique,
                cross_file_duplicates: 0,
            });
        }
    };
    Ok(EmbeddingBatchOutcome {
        outcomes,
        duration: started.elapsed(),
        requests: requested,
        unique_inputs,
        cross_file_duplicates,
    })
}

pub(in crate::pipelines::indexing) fn split_embedding(
    files: Vec<PreparedFile>,
    positions: &[usize],
    unique_inputs: usize,
    requested: usize,
    embedding: EmbeddingResult,
    fresh_build: bool,
) -> Vec<EmbeddedFileOutcome> {
    if embedding.vectors.len() != unique_inputs {
        let reason = format!(
            "embedding returned {} vectors for {} unique inputs ({} pending fragments)",
            embedding.vectors.len(),
            unique_inputs,
            requested,
        );
        return files
            .into_iter()
            .map(|file| EmbeddedFileOutcome::Failed {
                file,
                reason: reason.clone(),
            })
            .collect();
    }

    // Every position must address a returned vector and the position list
    // must cover every pending fragment; anything else is a dedup defect and
    // fails the batch instead of panicking the driver (or silently
    // substituting vector 0).
    let total_pending: usize = files.iter().map(|f| f.pending_embedding_count()).sum();
    if positions.len() != total_pending
        || positions
            .iter()
            .any(|&position| position >= embedding.vectors.len())
    {
        let reason = format!(
            "invalid embedding positions: {} positions for {} pending fragments, {} vectors",
            positions.len(),
            total_pending,
            embedding.vectors.len(),
        );
        return files
            .into_iter()
            .map(|file| EmbeddedFileOutcome::Failed {
                file,
                reason: reason.clone(),
            })
            .collect();
    }

    // Fresh builds move each vector into its sole output, or into the last
    // output that references a deduplicated input. Replacing builds preserve
    // the prior per-fragment clone behavior.
    let mut remaining_uses = if fresh_build {
        let mut remaining_uses = vec![0_usize; unique_inputs];
        for &position in positions {
            remaining_uses[position] += 1;
        }
        remaining_uses
    } else {
        Vec::new()
    };
    let mut vectors = embedding.vectors;
    let mut positions = positions.iter();
    files
        .into_iter()
        .map(|file| {
            let mut file_vectors = Vec::with_capacity(file.pending_embedding_count());
            for _ in 0..file.pending_embedding_count() {
                let position = positions
                    .next()
                    .copied()
                    .expect("validated positions cover every pending fragment");
                let vector = if fresh_build {
                    remaining_uses[position] -= 1;
                    if remaining_uses[position] == 0 {
                        std::mem::take(&mut vectors[position])
                    } else {
                        vectors[position].clone()
                    }
                } else {
                    vectors[position].clone()
                };
                file_vectors.push(vector);
            }
            EmbeddedFileOutcome::Success {
                file,
                vectors: file_vectors,
            }
        })
        .collect()
}

#[derive(Debug)]
pub(in crate::pipelines::indexing) struct EmbedFileResult {
    pub(super) embedding: EmbeddingResult,
    pub(super) requests: usize,
    pub(super) unique_inputs: usize,
}

pub(in crate::pipelines::indexing) async fn embed_file(
    file: &PreparedFile,
    model: &dyn IndexEmbeddingRuntime,
    scheduler: &EmbeddingScheduler,
    signal: Option<&CancellationToken>,
    progress: Option<IndexProgressReporter>,
) -> Result<EmbedFileResult, ModelError> {
    let maximum = model.info().model().max_batch_size();
    let batch_signal = signal.map_or_else(CancellationToken::new, CancellationToken::child_token);
    let dedup = plan_embedding_batch(std::slice::from_ref(file))?;
    let unique_contents = dedup.contents;
    let mut running = FuturesUnordered::new();
    for (batch_index, fragments) in unique_contents.chunks(maximum).enumerate() {
        running.push(embed_fragment_batch(
            batch_index * maximum,
            fragments,
            model,
            scheduler,
            Some(&batch_signal),
            progress.clone(),
        ));
    }

    let mut batches = Vec::new();
    let mut first_error = None;
    while let Some(result) = running.next().await {
        match result {
            Ok(batch) => batches.push(batch),
            Err(error) => {
                if error.should_fail_fast() {
                    batch_signal.cancel();
                }
                if first_error.as_ref().is_none_or(|first: &ModelError| {
                    !first.should_fail_fast() && error.should_fail_fast()
                }) {
                    first_error = Some(error);
                }
            }
        }
    }
    if let Some(error) = first_error {
        return Err(error);
    }
    batches.sort_by_key(|batch| batch.start);
    let mut unique_vectors = Vec::with_capacity(unique_contents.len());
    let mut unique_truncated = Vec::new();
    for batch in batches {
        unique_vectors.extend(batch.embedding.vectors);
        unique_truncated.extend(
            batch
                .embedding
                .truncated
                .into_iter()
                .map(|index| batch.start + index),
        );
    }
    if unique_vectors.len() != unique_contents.len() {
        return Err(ModelError::internal(format!(
            "embedding returned {} vectors for {} unique inputs",
            unique_vectors.len(),
            unique_contents.len(),
        ))
        .shared());
    }
    let vectors = dedup
        .positions
        .iter()
        .map(|position| unique_vectors[*position].clone())
        .collect::<Vec<_>>();
    let truncated = dedup
        .positions
        .iter()
        .enumerate()
        .filter_map(|(pending_index, position)| {
            unique_truncated.contains(position).then_some(pending_index)
        })
        .collect::<Vec<_>>();
    Ok(EmbedFileResult {
        embedding: EmbeddingResult { vectors, truncated },
        requests: dedup.requested,
        unique_inputs: unique_contents.len(),
    })
}

pub(in crate::pipelines::indexing) struct FragmentBatchResult {
    pub(super) start: usize,
    pub(super) embedding: EmbeddingResult,
}

pub(in crate::pipelines::indexing) async fn embed_fragment_batch(
    start: usize,
    contents: &[Vec<crate::domain::Content>],
    model: &dyn IndexEmbeddingRuntime,
    scheduler: &EmbeddingScheduler,
    signal: Option<&CancellationToken>,
    progress: Option<IndexProgressReporter>,
) -> Result<FragmentBatchResult, ModelError> {
    match embed_with_retry(model, contents, scheduler, signal, progress.clone()).await {
        Ok(embedding) => Ok(FragmentBatchResult { start, embedding }),
        Err(error) if contents.len() == 1 || error.should_fail_fast() => Err(error),
        Err(_) => {
            let mut vectors = Vec::with_capacity(contents.len());
            let mut truncated = Vec::new();
            for (index, content) in contents.iter().enumerate() {
                let embedding = embed_with_retry(
                    model,
                    std::slice::from_ref(content),
                    scheduler,
                    signal,
                    progress.clone(),
                )
                .await
                .map_err(|error| {
                    error.wrap(
                        "Embedding fragment failed after one-by-one fallback",
                        Some(format!("fragmentOrdinal={}", start + index)),
                    )
                })?;
                let Some(vector) = embedding.vectors.into_iter().next() else {
                    return Err(ModelError::internal(
                        "embedding returned no vector for a fragment",
                    )
                    .shared());
                };
                vectors.push(vector);
                if !embedding.truncated.is_empty() {
                    truncated.push(index);
                }
            }
            Ok(FragmentBatchResult {
                start,
                embedding: EmbeddingResult { vectors, truncated },
            })
        }
    }
}

pub(in crate::pipelines::indexing) fn model_error_text(error: &ModelError) -> String {
    let mut parts = vec![error.code().to_owned()];
    parts.push(error.to_string());
    if let Some(context) = error.context() {
        parts.push(context.to_owned());
    }
    if let Some(cause) = error.cause() {
        parts.push(cause.to_owned());
    }
    parts.join(": ")
}
